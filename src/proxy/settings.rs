use std::path::PathBuf;

use anyhow::{Context, Result, anyhow, bail, ensure};
use serde::{Deserialize, Serialize};

use crate::fsx::{now_ms, read_json, write_json};
use crate::pkce;

pub const DEFAULT_PORT: u16 = 8317;
const KEY_PREFIX: &str = "rmd-";

fn default_port() -> u16 {
    DEFAULT_PORT
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Https {
    pub certificate: PathBuf,
    pub key: PathBuf,
}

pub struct Certificate {
    pub fingerprint: String,
    pub self_issued: bool,
    starts: i64,
    pub expires: i64,
}

impl Certificate {
    pub fn validate(&self, now: i64) -> Result<()> {
        ensure!(self.starts <= now, "the proxy certificate is not valid yet");
        ensure!(now < self.expires, "the proxy certificate expired");
        Ok(())
    }
}

impl Https {
    pub fn files(&self) -> remuda_proxy::tls::Files {
        remuda_proxy::tls::Files {
            certificate: self.certificate.clone(),
            key: self.key.clone(),
        }
    }

    pub fn expires(&self, now: i64) -> Result<i64> {
        Ok(self.inspect(now)?.expires)
    }

    pub fn inspect(&self, now: i64) -> Result<Certificate> {
        let cert = self.metadata()?;
        cert.validate(now)?;
        Ok(cert)
    }

    pub fn metadata(&self) -> Result<Certificate> {
        use x509_cert::der::Decode;
        let (_, leaf) = self.files().load()?;
        let cert = x509_cert::Certificate::from_der(&leaf)?.tbs_certificate;
        let validity = cert.validity;
        Ok(Certificate {
            fingerprint: inferfolio::credentials::digest(&leaf),
            self_issued: cert.issuer == cert.subject,
            starts: i64::try_from(validity.not_before.to_unix_duration().as_millis())?,
            expires: i64::try_from(validity.not_after.to_unix_duration().as_millis())?,
        })
    }
}

pub fn public_origin(input: &str) -> Result<String> {
    let url = reqwest::Url::parse(input)?;
    if url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.path() != "/"
        || url.query().is_some()
        || url.fragment().is_some()
    {
        bail!("use an HTTPS origin such as https://server.example:8317");
    }
    let origin = url.origin().ascii_serialization();
    if !origin
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b":/.-[]_".contains(&b))
    {
        bail!("invalid proxy host");
    }
    Ok(origin)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_port")]
    pub port: u16,
    /// Listens on every interface rather than on loopback alone.
    #[serde(default)]
    pub lan: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub https: Option<Https>,
    #[serde(default, rename = "publicUrl", skip_serializing_if = "Option::is_none")]
    pub public_url: Option<String>,
    #[serde(default)]
    pub keys: Vec<Key>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            enabled: false,
            port: DEFAULT_PORT,
            lan: false,
            https: None,
            public_url: None,
            keys: Vec::new(),
        }
    }
}

/// An access key a client sends the proxy. Kept in clear, like the
/// credentials beside it, so the page can show and copy it again.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Key {
    pub id: String,
    pub name: String,
    pub key: String,
    pub created: i64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub relogin: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<Scope>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "StoredScope", into = "StoredScope")]
pub struct Scope {
    pub policy: String,
    pub aliases: Vec<String>,
    pub fallback: Option<String>,
}

// A single alias keeps the 0.49 spelling, which that version still reads.
// Any other shape makes it refuse the file rather than widen the key.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredScope {
    policy: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    alias: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    aliases: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    fallback: Option<String>,
}

impl Scope {
    /// Whether the rules still hold its policy and every alias it names.
    pub fn fits(&self, rules: &crate::routing::Routing) -> bool {
        rules.policies.iter().any(|p| p.name == self.policy)
            && self
                .aliases
                .iter()
                .all(|name| rules.aliases.iter().any(|a| &a.name == name))
    }
}

impl TryFrom<StoredScope> for Scope {
    type Error = String;

    fn try_from(s: StoredScope) -> Result<Self, String> {
        let aliases = match (s.alias, s.aliases) {
            (Some(alias), aliases) if aliases.is_empty() => vec![alias],
            (None, aliases) if !aliases.is_empty() => aliases,
            _ => return Err("a scope names its aliases once".into()),
        };
        let mut seen = std::collections::BTreeSet::new();
        if !aliases.iter().all(|a| !a.is_empty() && seen.insert(a)) {
            return Err("a scope's aliases are distinct names".into());
        }
        if s.fallback.as_ref().is_some_and(|f| !aliases.contains(f)) {
            return Err("a scope's fallback is one of its aliases".into());
        }
        Ok(Scope {
            policy: s.policy,
            aliases,
            fallback: s.fallback,
        })
    }
}

impl From<Scope> for StoredScope {
    fn from(s: Scope) -> Self {
        match <[String; 1]>::try_from(s.aliases) {
            Ok([alias]) => StoredScope {
                policy: s.policy,
                alias: Some(alias),
                aliases: Vec::new(),
                fallback: s.fallback,
            },
            Err(aliases) => StoredScope {
                policy: s.policy,
                alias: None,
                aliases,
                fallback: s.fallback,
            },
        }
    }
}

// Older versions read only "keys" and ignore unknown fields. They must
// never see a scoped secret as an unrestricted bearer credential.
#[derive(Serialize, Deserialize)]
struct Stored {
    #[serde(flatten)]
    settings: Settings,
    #[serde(default, rename = "scopedKeys", skip_serializing_if = "Vec::is_empty")]
    scoped: Vec<Key>,
    #[serde(default, rename = "httpsLan", skip_serializing_if = "Option::is_none")]
    https_lan: Option<bool>,
}

#[derive(Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Local {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    https: Option<Https>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    https_lan: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    public_url: Option<String>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    renewals: std::collections::BTreeSet<String>,
}

pub(crate) fn registration(key: &Key) -> String {
    inferfolio::credentials::digest(
        serde_json::json!([key.id, key.created, key.key, key.scope])
            .to_string()
            .as_bytes(),
    )
}

/// The settings file, read again on every use so the page, the listener and
/// an editor never disagree.
pub struct File {
    path: PathBuf,
}

impl File {
    pub fn at(path: PathBuf) -> Self {
        File { path }
    }

    fn local_path(&self) -> PathBuf {
        self.path.with_extension("local.json")
    }

    pub fn read(&self) -> Result<Settings> {
        match read_json(&self.path)? {
            // serde's message quotes the value, which can be a key.
            Some(v) => {
                let invalid = || anyhow!("{} is not proxy settings", self.path.display());
                let mut disk: Stored = serde_json::from_value(v).map_err(|_| invalid())?;
                if disk.scoped.iter().any(|k| k.scope.is_none())
                    || disk.settings.keys.iter().any(|k| k.scope.is_some())
                {
                    return Err(invalid());
                }
                disk.settings.keys.extend(disk.scoped);
                if let Some(value) = read_json(&self.local_path())? {
                    let local: Local = serde_json::from_value(value).map_err(|_| invalid())?;
                    disk.settings.https = local.https;
                    disk.https_lan = local.https_lan;
                    disk.settings.public_url = local.public_url;
                    for key in &mut disk.settings.keys {
                        key.relogin = !local.renewals.is_empty()
                            && local.renewals.contains(&registration(key));
                    }
                }
                if let Some(url) = &disk.settings.public_url {
                    disk.settings.public_url = Some(public_origin(url).map_err(|_| invalid())?);
                }
                if disk.settings.https.is_some() {
                    disk.settings.lan = disk.https_lan.unwrap_or(false);
                } else if disk.https_lan.is_some() {
                    return Err(invalid());
                }
                Ok(disk.settings)
            }
            None => Ok(Settings::default()),
        }
    }

    pub(crate) fn write(&self, settings: &Settings) -> Result<()> {
        self.persist(settings, None)
    }

    fn persist(&self, settings: &Settings, pending: Option<&str>) -> Result<()> {
        let mut settings = settings.clone();
        let mut local = Local {
            https: settings.https.take(),
            public_url: settings.public_url.take(),
            ..Default::default()
        };
        if local.https.is_some() {
            local.https_lan = Some(std::mem::take(&mut settings.lan));
        }
        for key in &mut settings.keys {
            if std::mem::take(&mut key.relogin) {
                local.renewals.insert(registration(key));
            }
        }
        let (scoped, unrestricted) = settings.keys.into_iter().partition(|k| k.scope.is_some());
        settings.keys = unrestricted;
        // An older writer can change keys without knowing about TLS or renewal.
        let primary = serde_json::to_value(Stored {
            settings,
            scoped,
            https_lan: None,
        })?;
        let path = self.local_path();
        let previous = read_json(&path)?;
        let current = read_json(&self.path)?;
        if let Some(origin) = pending {
            let mut staging = primary.clone();
            staging["pendingHttpsLan"] = serde_json::json!(origin);
            if current.as_ref() != Some(&staging) {
                write_json(&self.path, &staging)?;
            }
        } else if current.as_ref() != Some(&primary) {
            write_json(&self.path, &primary)?;
        }
        if previous.is_some() || local != Local::default() {
            let value = serde_json::to_value(local)?;
            if previous.as_ref() != Some(&value) {
                write_json(&path, &value)?;
            }
        }
        if pending.is_some() {
            write_json(&self.path, &primary)
                .context("HTTPS saved, but could not clear the setup marker")?;
        }
        Ok(())
    }

    pub fn edit(&self, change: impl FnOnce(&mut Settings) -> Result<()>) -> Result<Settings> {
        let mut settings = self.read()?;
        change(&mut settings)?;
        self.write(&settings)?;
        Ok(settings)
    }

    pub fn pending_lan(&self, settings: &Settings) -> Result<Option<String>> {
        if settings.https.is_some() || settings.lan {
            return Ok(None);
        }
        let primary = read_json(&self.path)?;
        primary
            .as_ref()
            .and_then(|v| v["pendingHttpsLan"].as_str())
            .map(public_origin)
            .transpose()
    }

    pub fn self_signed(&self, url: Option<&str>, replace: bool) -> Result<Settings> {
        use std::time::{Duration, SystemTime};
        let mut s = self.read()?;
        ensure!(
            replace || s.https.is_none(),
            "HTTPS is already configured. Use --replace to rotate the certificate and pair clients again"
        );
        let interrupted = self.pending_lan(&s)?;
        let origin = match url.or(interrupted.as_deref()).or(s.public_url.as_deref()) {
            Some(url) => public_origin(url)?,
            None => {
                let ip = super::lan_address()
                    .context("supply --public-url with the HTTPS address clients use")?;
                format!("https://{}", std::net::SocketAddr::new(ip, s.port))
            }
        };
        s.lan |= interrupted.as_deref() == Some(origin.as_str());
        let transitioning = s.lan && s.https.is_none();
        let parsed = reqwest::Url::parse(&origin)?;
        let host = parsed
            .host_str()
            .context("missing proxy host")?
            .trim_matches(['[', ']']);
        rustls::pki_types::ServerName::try_from(host).context("invalid certificate host")?;
        let mut params = rcgen::CertificateParams::new(vec![host.to_owned()])?;
        let now = SystemTime::now();
        params.not_before = (now - Duration::from_secs(300)).into();
        params.not_after = (now + Duration::from_secs(365 * 86400)).into();
        let key = rcgen::KeyPair::generate()?;
        let cert = params.self_signed(&key)?;
        let dir = self.path.with_file_name(".proxy-tls").join(pkce::uuid()?);
        let https = Https {
            certificate: dir.join("cert.pem"),
            key: dir.join("key.pem"),
        };
        crate::fsx::write_private(&https.key, &key.serialize_pem())?;
        crate::fsx::write_private(&https.certificate, &cert.pem())?;
        https.expires(now_ms())?;
        s.https = Some(https);
        s.public_url = Some(origin.clone());
        self.persist(&s, transitioning.then_some(origin.as_str()))?;
        Ok(s)
    }

    pub fn disable_https(&self) -> Result<Settings> {
        self.edit(|s| {
            s.lan = false;
            s.https = None;
            s.public_url = None;
            Ok(())
        })
    }

    pub fn add_key(&self, name: &str, scope: Option<Scope>) -> Result<Key> {
        let name = name.trim();
        if name.is_empty() {
            bail!("a key needs a name");
        }
        let key = Key {
            id: pkce::uuid()?,
            name: name.to_owned(),
            key: format!(
                "{KEY_PREFIX}{}{}",
                if scope.is_some() { "scoped-" } else { "" },
                pkce::random()?
            ),
            scope,
            relogin: false,
            created: now_ms(),
        };
        let added = key.clone();
        self.edit(|s| {
            if s.keys.iter().any(|k| k.name == added.name) {
                bail!("a key named {} exists already", added.name);
            }
            s.keys.push(added);
            Ok(())
        })?;
        Ok(key)
    }

    pub fn remove_key(&self, id: &str) -> Result<()> {
        self.edit(|s| {
            let before = s.keys.len();
            s.keys.retain(|k| k.id != id);
            if s.keys.len() == before {
                bail!("no such key");
            }
            Ok(())
        })
        .map(|_| ())
    }
}

impl Settings {
    pub fn bind(&self) -> Option<remuda_proxy::Bind> {
        self.enabled.then_some(remuda_proxy::Bind {
            port: self.port,
            lan: self.lan,
        })
    }

    /// The key `presented` is. Compares every key in full, so the time taken
    /// says nothing about how much of a guess was right, or which key it was.
    pub fn matching(&self, presented: &str) -> Option<&Key> {
        self.keys.iter().fold(None, |found, k| {
            if same(k.key.as_bytes(), presented.as_bytes())
                && (k.scope.is_some() || !k.key.starts_with("rmd-scoped-"))
            {
                Some(k)
            } else {
                found
            }
        })
    }
}

fn same(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file() -> (tempfile::TempDir, File) {
        let tmp = tempfile::tempdir().unwrap();
        let f = File::at(tmp.path().join("remuda/proxy.json"));
        (tmp, f)
    }

    #[test]
    fn a_missing_file_is_off_on_the_default_port() {
        let (_tmp, f) = file();
        assert_eq!(f.read().unwrap(), Settings::default());
        assert_eq!(f.read().unwrap().port, 8317);
    }

    #[test]
    fn keys_are_added_named_and_removed() {
        let (_tmp, f) = file();
        let key = f.add_key(" laptop ", None).unwrap();
        assert!(key.key.starts_with("rmd-"));
        assert_eq!(key.name, "laptop");
        assert!(f.add_key("laptop", None).is_err());
        assert!(f.add_key("  ", None).is_err());
        assert_eq!(f.read().unwrap().keys, vec![key.clone()]);
        let s = f.read().unwrap();
        assert_eq!(s.matching(&key.key).map(|k| &k.id), Some(&key.id));
        assert!(s.matching("rmd-nope").is_none());
        assert!(s.matching("").is_none());
        f.remove_key(&key.id).unwrap();
        assert!(f.read().unwrap().keys.is_empty());
        assert!(f.remove_key(&key.id).is_err());
    }

    #[test]
    fn older_readers_cannot_spend_scoped_keys_and_missing_scopes_fail_closed() {
        let (_tmp, f) = file();
        let plain = f.add_key("local", None).unwrap();
        let restricted = f
            .add_key(
                "ci",
                Some(Scope {
                    policy: "work".into(),
                    aliases: vec!["ocr".into()],
                    fallback: None,
                }),
            )
            .unwrap();
        let mut disk = read_json(&f.path).unwrap().unwrap();
        let legacy: Settings = serde_json::from_value(disk.clone()).unwrap();
        assert_eq!(legacy.keys, [plain]);
        assert_eq!(
            f.read().unwrap().matching(&restricted.key),
            Some(&restricted)
        );
        disk["scopedKeys"][0]
            .as_object_mut()
            .unwrap()
            .remove("scope");
        write_json(&f.path, &disk).unwrap();
        assert!(f.read().is_err());
    }

    #[test]
    fn a_single_alias_keeps_the_old_spelling_and_a_wider_scope_is_checked() {
        let scope = |v: serde_json::Value| serde_json::from_value::<Scope>(v);
        let one = scope(serde_json::json!({"policy":"work","alias":"ocr"})).unwrap();
        assert_eq!(one.aliases, ["ocr"]);
        assert_eq!(one.fallback, None);
        assert_eq!(
            serde_json::to_value(&one).unwrap(),
            serde_json::json!({"policy":"work","alias":"ocr"})
        );

        let wide =
            serde_json::json!({"policy":"work","aliases":["opus","quick"],"fallback":"opus"});
        let both = scope(wide.clone()).unwrap();
        assert_eq!(both.aliases, ["opus", "quick"]);
        assert_eq!(both.fallback.as_deref(), Some("opus"));
        assert_eq!(serde_json::to_value(&both).unwrap(), wide);
        assert_eq!(
            scope(serde_json::json!({"policy":"work","aliases":["ocr"]})).unwrap(),
            one
        );

        for refused in [
            serde_json::json!({"policy":"work"}),
            serde_json::json!({"policy":"work","aliases":[]}),
            serde_json::json!({"policy":"work","alias":"ocr","aliases":["opus"]}),
            serde_json::json!({"policy":"work","aliases":["opus","opus"]}),
            serde_json::json!({"policy":"work","aliases":["opus"],"fallback":"quick"}),
            serde_json::json!({"policy":"work","alias":"ocr","models":["claude/x"]}),
        ] {
            assert!(scope(refused.clone()).is_err(), "{refused}");
        }
    }

    #[test]
    fn the_file_is_private() {
        use std::os::unix::fs::PermissionsExt;
        let (_tmp, f) = file();
        f.add_key("a", None).unwrap();
        let mode = std::fs::metadata(&f.path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn interrupted_https_setup_recovers_lan_only_for_the_same_origin() {
        let origin = "https://desk.example:9393";
        for (retry, clear, expected) in [
            (None, false, true),
            (Some(origin), false, true),
            (Some("https://other.example"), false, false),
            (Some(origin), true, false),
        ] {
            let (_tmp, file) = file();
            let key = file.add_key("desktop", None).unwrap();
            file.edit(|s| {
                s.lan = true;
                s.keys[0].relogin = true;
                Ok(())
            })
            .unwrap();
            let blocked = file
                .path
                .with_file_name(format!(".proxy.local.json.remuda-{}", std::process::id()));
            std::fs::create_dir(&blocked).unwrap();
            assert!(file.self_signed(Some(origin), false).is_err());
            let stopped = file.read().unwrap();
            assert!(!stopped.lan);
            assert!(stopped.https.is_none());
            assert_eq!(file.pending_lan(&stopped).unwrap().as_deref(), Some(origin));
            std::fs::remove_dir(blocked).unwrap();
            if clear {
                file.disable_https().unwrap();
            }
            file.self_signed(retry, false).unwrap();
            let saved = file.read().unwrap();
            assert_eq!(saved.lan, expected);
            assert_eq!(saved.public_url.as_deref(), retry.or(Some(origin)));
            assert!(saved.https.is_some());
            assert!(saved.matching(&key.key).unwrap().relogin);
            let primary = read_json(&file.path).unwrap().unwrap();
            assert!(primary.get("pendingHttpsLan").is_none());
            assert_eq!(primary["lan"], false);
        }
    }

    #[test]
    fn older_proxy_edits_keep_tls_without_restoring_revoked_or_rotated_keys() {
        use std::os::unix::fs::PermissionsExt;
        let (_tmp, file) = file();
        let laptop = file.add_key("laptop", None).unwrap();
        let revoked = file.add_key("old", None).unwrap();
        let rotated = file.add_key("desktop", None).unwrap();
        let before = file
            .edit(|s| {
                s.enabled = true;
                s.https = Some(Https {
                    certificate: "chain.pem".into(),
                    key: "server.key".into(),
                });
                s.lan = true;
                s.public_url = Some("https://proxy.example".into());
                for key in &mut s.keys {
                    key.relogin = true;
                }
                Ok(())
            })
            .unwrap();
        let local = file.local_path();
        assert_eq!(
            std::fs::metadata(&local).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert!(!std::fs::read_to_string(&local).unwrap().contains("rmd-"));
        let mut disk = read_json(&file.path).unwrap().unwrap();
        assert_eq!(disk["lan"], false);
        assert!(disk.get("https").is_none());
        let keys = disk["keys"].as_array_mut().unwrap();
        keys.remove(1);
        keys[1]["key"] = serde_json::json!("rmd-replaced");
        for key in &mut *keys {
            key.as_object_mut().unwrap().remove("relogin");
        }
        let old = serde_json::json!({"enabled":true, "lan":false, "port":8765, "keys":keys});
        write_json(&file.path, &old).unwrap();
        let after = file.read().unwrap();
        assert_eq!(after.port, 8765);
        assert!(after.lan);
        assert_eq!(after.https, before.https);
        assert_eq!(after.public_url, before.public_url);
        assert!(after.matching(&laptop.key).unwrap().relogin);
        assert!(after.matching(&revoked.key).is_none());
        assert!(after.matching(&rotated.key).is_none());
        assert!(!after.matching("rmd-replaced").unwrap().relogin);
        file.edit(|s| {
            s.keys[0].relogin = false;
            Ok(())
        })
        .unwrap();
        assert!(!file.read().unwrap().matching(&laptop.key).unwrap().relogin);
    }

    #[test]
    fn settings_written_by_hand_keep_their_defaults() {
        let (_tmp, f) = file();
        std::fs::create_dir_all(f.path.parent().unwrap()).unwrap();
        std::fs::write(&f.path, r#"{"enabled": true}"#).unwrap();
        let s = f.read().unwrap();
        assert!(s.enabled);
        assert_eq!(s.port, 8317);
        assert!(s.keys.is_empty());
    }
}
