use std::path::{Path, PathBuf};
use std::time::SystemTime;

use anyhow::{Context, Result};
use serde_json::{Map, Value, json};

use crate::device::DeviceFlow;
use crate::fsx::{Changed, lock_file, now_ms, read_json, rfc3339, update_json};
use crate::oauth::{self, claims};
use crate::paths;
use crate::provider::{Identity, Login, PendingLogin, Provider, RunSpec};
use crate::store::Entry;

// Mirrors xai-org/grok-build's `xai-grok-login`.
const ISSUER: &str = "https://auth.x.ai";
const INFERENCE: &str = "https://cli-chat-proxy.grok.com/v1";
const CLIENT_ID: &str = "b1a00492-073a-47ea-816f-4c329264a828";
const OIDC_SCOPE: &str = "https://auth.x.ai::";
const LOGIN_SCOPE: &str = "openid profile email offline_access grok-cli:access api:access conversations:read conversations:write workspaces:read workspaces:write";

#[derive(Clone)]
pub struct Api {
    client: reqwest::blocking::Client,
    issuer: String,
    inference: String,
}

impl Api {
    pub fn xai() -> Result<Self> {
        #[cfg(debug_assertions)]
        if let Some(base) = std::env::var_os("REMUDA_TEST_XAI_API") {
            let base = base.to_string_lossy();
            return Self::at(&base, &base);
        }
        Self::at(ISSUER, INFERENCE)
    }

    fn at(issuer: &str, inference: &str) -> Result<Self> {
        Ok(Api {
            client: oauth::client()?,
            issuer: issuer.to_owned(),
            inference: inference.to_owned(),
        })
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn local(base: &str) -> Self {
        Self::at(base, base).unwrap()
    }

    fn token_url(&self) -> String {
        format!("{}/oauth2/token", self.issuer)
    }

    fn device_url(&self) -> String {
        format!("{}/oauth2/device/code", self.issuer)
    }
}

fn text<'a>(entry: &'a Value, key: &str) -> Option<&'a str> {
    entry.get(key)?.as_str().filter(|t| !t.is_empty())
}

/// The scope key of the SuperGrok sign-in. `auth.json` can also hold an API
/// key or a session under other scopes, which are not a login to switch.
fn oidc_scope(file: &Value) -> Option<&str> {
    file.as_object()?
        .iter()
        .find(|(scope, entry)| scope.starts_with(OIDC_SCOPE) && text(entry, "key").is_some())
        .map(|(scope, _)| scope.as_str())
}

fn oidc(file: &Value) -> Option<&Value> {
    file.get(oidc_scope(file)?)
}

fn oidc_entries(file: &Value) -> Vec<(&String, &Value)> {
    file.as_object()
        .into_iter()
        .flatten()
        .filter(|(scope, _)| scope.starts_with(OIDC_SCOPE))
        .collect()
}

fn oidc_mut(file: &mut Value) -> Option<&mut Map<String, Value>> {
    let scope = oidc_scope(file)?.to_owned();
    file.get_mut(&scope)?.as_object_mut()
}

/// The person the access token was issued to: its own `sub`, which no file
/// beside it can contradict.
fn account_of(access_token: &str) -> Option<String> {
    claims(access_token)?
        .get("sub")?
        .as_str()
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

fn identity_of(creds: &Value) -> Option<Identity> {
    let entry = oidc(creds)?;
    Some(Identity {
        account_id: account_of(text(entry, "key")?)?,
        email: text(entry, "email").unwrap_or_default().to_owned(),
        oauth_account: None,
    })
}

/// The `auth.json` the grok CLI writes for a fresh sign-in, built from the
/// token endpoint's answer. Who it is comes from the id token, which the CLI
/// validates and remuda only reads.
fn auth_json(answer: &Value, now: &str) -> Result<Value> {
    let access = oauth::text(answer, "access_token").context("no access token was issued")?;
    let id = oauth::text(answer, "id_token")
        .as_deref()
        .and_then(claims)
        .unwrap_or(Value::Null);
    let claim = |k: &str| id.get(k).and_then(Value::as_str).unwrap_or_default();
    let user = account_of(&access).unwrap_or_else(|| claim("sub").to_owned());
    let mut entry = json!({
        "key": access,
        "auth_mode": "oidc",
        "create_time": now,
        "user_id": user,
        "email": claim("email"),
        "oidc_issuer": ISSUER,
        "oidc_client_id": CLIENT_ID,
    });
    if let Some(refresh) = oauth::text(answer, "refresh_token") {
        entry["refresh_token"] = json!(refresh);
    }
    if let Some(secs) = answer.get("expires_in").and_then(Value::as_i64) {
        entry["expires_at"] = json!(rfc3339(now_ms() + secs * 1000));
    }
    Ok(json!({ format!("{OIDC_SCOPE}{CLIENT_ID}"): entry }))
}

/// The sessions a grok process has run: the ones the CLI's registry has open
/// for it, and those whose summary says they were started in `home`. Only a
/// terminal is in the registry, and only a session `home` started, a
/// subagent's included, is named by its summary.
fn sessions_of(home: &Path, pid: u32, start: u64, since: SystemTime) -> Vec<String> {
    let mut found = Vec::new();
    if crate::pidstart::start_time(pid) == Some(start) {
        found.extend(open_in(home, pid));
    }
    let real = home.canonicalize();
    let entries = |dir: &Path| std::fs::read_dir(dir).into_iter().flatten().flatten();
    for item in entries(&home.join("sessions")).flat_map(|folder| entries(&folder.path())) {
        let path = item.path().join("summary.json");
        let news = path
            .metadata()
            .and_then(|m| m.modified())
            .is_ok_and(|at| at >= since);
        if !news {
            continue;
        }
        let Ok(Some(summary)) = read_json(&path) else {
            continue;
        };
        let here = text(&summary, "grok_home").is_some_and(|h| {
            let h = Path::new(h);
            h == home || matches!((h.canonicalize(), &real), (Ok(h), Ok(real)) if &h == real)
        });
        if here && let Some(id) = summary.pointer("/info/id").and_then(Value::as_str) {
            found.push(id.to_owned());
        }
    }
    found.retain(|id| !id.is_empty());
    found
}

fn open_in(home: &Path, pid: u32) -> Vec<String> {
    #[derive(serde::Deserialize)]
    struct Open {
        session_id: String,
        pid: u32,
    }
    std::fs::read(home.join("active_sessions.json"))
        .ok()
        .and_then(|file| serde_json::from_slice::<Vec<Open>>(&file).ok())
        .into_iter()
        .flatten()
        .filter(|open| open.pid == pid)
        .map(|open| open.session_id)
        .collect()
}

/// Grok: the whole of `auth.json` belongs to the login.
pub struct Grok {
    auth_path: PathBuf,
    dir: PathBuf,
    api: Api,
}

impl Grok {
    pub fn api_base(&self) -> &str {
        &self.api.inference
    }

    pub fn from_env() -> Result<Self> {
        Ok(Grok {
            auth_path: paths::grok_auth(),
            dir: paths::grok_home(),
            api: Api::xai()?,
        })
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn at(dir: &Path, api: Api) -> Self {
        Self::under(dir, api)
    }

    fn under(dir: &Path, api: Api) -> Self {
        Grok {
            auth_path: dir.join("auth.json"),
            dir: dir.to_owned(),
            api,
        }
    }
}

impl Provider for Grok {
    fn id(&self) -> &'static str {
        "grok"
    }

    fn name(&self) -> &'static str {
        "Grok"
    }

    fn home(&self) -> PathBuf {
        self.auth_path
            .parent()
            .map(PathBuf::from)
            .unwrap_or_default()
    }

    fn live_file(&self) -> Option<PathBuf> {
        Some(self.auth_path.clone())
    }

    fn access_token<'a>(&self, creds: &'a Value) -> Option<&'a str> {
        text(oidc(creds)?, "key")
    }

    fn refresh_token<'a>(&self, creds: &'a Value) -> Option<&'a str> {
        text(oidc(creds)?, "refresh_token")
    }

    fn expires_at(&self, creds: &Value) -> Option<i64> {
        inferfolio::credentials::expiry_seconds(&claims(self.access_token(creds)?)?)?
            .checked_mul(1000)
    }

    /// The tier is not in the file; TokenGauge asks x.ai for it.
    fn plan(&self, creds: &Value) -> String {
        match oidc(creds).and_then(|e| text(e, "principal_type")) {
            Some(t) if t.eq_ignore_ascii_case("team") => "team".to_owned(),
            _ => "-".to_owned(),
        }
    }

    fn live(&self) -> Result<Option<Value>> {
        let Some(file) = read_json(&self.auth_path)? else {
            return Ok(None);
        };
        Ok(oidc_scope(&file).is_some().then_some(file))
    }

    fn foreign_login(&self) -> Result<Option<String>> {
        let Some(file) = read_json(&self.auth_path)? else {
            return Ok(None);
        };
        if oidc_scope(&file).is_some() {
            return Ok(None);
        }
        let keyed = file
            .as_object()
            .is_some_and(|m| m.values().any(|e| text(e, "key").is_some()));
        Ok(keyed.then(|| "an API key".to_owned()))
    }

    fn live_identity(&self, creds: &Value) -> Result<Option<Identity>> {
        Ok(identity_of(creds))
    }

    fn identify(&self, creds: &Value) -> Result<Identity> {
        identity_of(creds).context("the token does not name its x.ai account")
    }

    /// Replaces the x.ai sign-in and nothing else: an API key or session the
    /// file holds under another scope stays.
    fn install(&self, entry: &Entry, outgoing: Option<&Value>) -> Result<()> {
        let (scope, login) = oidc_scope(&entry.creds)
            .and_then(|s| Some((s.to_owned(), entry.creds.get(s)?.clone())))
            .context("stored credential has no x.ai sign-in")?;
        update_json(&self.auth_path, |file| {
            if outgoing.is_some_and(|o| oidc_entries(file) != oidc_entries(o)) {
                return Err(Changed.into());
            }
            let map = file.as_object_mut().context("auth.json is not an object")?;
            map.retain(|k, _| !k.starts_with(OIDC_SCOPE));
            map.insert(scope.clone(), login.clone());
            Ok(())
        })
    }

    fn signs_out(&self) -> bool {
        true
    }

    fn sign_out(&self, outgoing: &Value) -> Result<()> {
        update_json(&self.auth_path, |file| {
            if oidc_entries(file) != oidc_entries(outgoing) {
                return Err(Changed.into());
            }
            let map = file.as_object_mut().context("auth.json is not an object")?;
            map.retain(|k, _| !k.starts_with(OIDC_SCOPE));
            Ok(())
        })
    }

    fn refresh(&self, creds: &mut Value) -> Result<Option<String>> {
        let entry = oidc(creds).context("credential has no x.ai sign-in")?;
        let refresh_token = text(entry, "refresh_token")
            .context("credential has no refresh token")?
            .to_owned();
        let client_id = text(entry, "oidc_client_id")
            .unwrap_or(CLIENT_ID)
            .to_owned();
        let answer = oauth::token_request(self.api.client.post(self.api.token_url()).form(&[
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh_token.as_str()),
            ("client_id", client_id.as_str()),
        ]))?;
        let access = oauth::text(&answer, "access_token")
            .context("the token endpoint sent no access token")?;
        let entry = oidc_mut(creds).context("credential has no x.ai sign-in")?;
        entry.insert("key".into(), json!(access));
        if let Some(rotated) = oauth::text(&answer, "refresh_token") {
            entry.insert("refresh_token".into(), json!(rotated));
        }
        if let Some(secs) = answer.get("expires_in").and_then(Value::as_i64) {
            entry.insert("expires_at".into(), json!(rfc3339(now_ms() + secs * 1000)));
        }
        Ok(account_of(&access))
    }

    /// The grok CLI refreshes the live login under this lock.
    fn lock_live(&self) -> Result<Option<std::fs::File>> {
        lock_file(&self.auth_path.with_file_name("auth.json.lock")).map(Some)
    }

    fn run_sessions(&self) -> Option<crate::provider::SessionsOf> {
        Some(sessions_of)
    }

    fn run_spec(&self) -> Option<RunSpec> {
        Some(RunSpec {
            command: "grok",
            var: "GROK_HOME",
            dir: self.dir.clone(),
            unset: &["GROK_AUTH", "GROK_AUTH_PATH", "GROK_LEADER_SOCKET"],
            copied: Vec::new(),
            // The CLI refuses a linked auth lock, and a shared leader would
            // answer on the login it was started with.
            private: &[
                "auth.json*",
                "auth-xai-subscription-token.json*",
                "active_sessions.*",
                "leader*",
            ],
        })
    }

    /// `install` gives a session the x.ai sign-in alone.
    fn after_session(&self, stored: &Value, ended: Value) -> Value {
        let mut kept = stored.clone();
        if let (Some(kept), Value::Object(ended)) = (kept.as_object_mut(), &ended) {
            kept.retain(|k, _| !k.starts_with(OIDC_SCOPE));
            kept.extend(ended.clone());
        }
        kept
    }

    fn access_only(&self, creds: &mut Value) -> bool {
        let Some(entry) = oidc_mut(creds) else {
            return false;
        };
        entry.remove("refresh_token");
        true
    }

    fn relocated(&self, dir: &Path) -> Option<Box<dyn Provider>> {
        Some(Box::new(Self::under(dir, self.api.clone())))
    }

    fn begin_login(&self, _paste: bool) -> Result<Box<dyn PendingLogin>> {
        DeviceFlow {
            client: self.api.client.clone(),
            device_url: self.api.device_url(),
            token_url: self.api.token_url(),
            client_id: CLIENT_ID.to_owned(),
            scope: Some(LOGIN_SCOPE.to_owned()),
            headers: Vec::new(),
            into_login: Box::new(|answer| {
                let creds = auth_json(&answer, &rfc3339(now_ms()))?;
                let identity = identity_of(&creds).context("the new login names no account")?;
                Ok(Login { creds, identity })
            }),
        }
        .begin()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fsx::write_json;
    use crate::oauth::fake_jwt as jwt;
    use crate::ops::testing::OFFLINE;
    use crate::ops::{self, LiveState};
    use crate::store::Store;
    use mockito::Matcher;

    fn key(user: &str, tag: &str, exp_secs: i64) -> String {
        jwt(json!({"sub": user, "tag": tag, "exp": exp_secs}))
    }

    fn auth(user: &str, access: &str, refresh: &str, exp_secs: i64) -> Value {
        json!({
            format!("{OIDC_SCOPE}{user}"): {
                "key": key(user, access, exp_secs),
                "auth_mode": "oidc",
                "user_id": user,
                "email": format!("{user}@example.com"),
                "principal_type": "User",
                "refresh_token": refresh,
                "expires_at": "2026-09-01T00:00:00Z",
                "oidc_issuer": ISSUER,
                "oidc_client_id": CLIENT_ID,
            }
        })
    }

    fn grok(dir: &Path, base: &str) -> Grok {
        Grok::at(dir, Api::local(base))
    }

    #[test]
    fn the_account_is_the_tokens_own_subject() {
        let tmp = tempfile::tempdir().unwrap();
        let g = grok(tmp.path(), &OFFLINE);
        let mut creds = auth("u-1", "a", "r", 1_900_000_000);
        creds[format!("{OIDC_SCOPE}u-1")]["user_id"] = json!("someone-else");
        let id = g.identify(&creds).unwrap();
        assert_eq!(id.account_id, "u-1");
        assert_eq!(id.email, "u-1@example.com");
        assert_eq!(g.expires_at(&creds), Some(1_900_000_000_000));
        assert_eq!(g.refresh_token(&creds), Some("r"));
        assert_eq!(g.plan(&creds), "-");
    }

    #[test]
    fn an_api_key_is_not_a_login_to_switch() {
        let tmp = tempfile::tempdir().unwrap();
        let g = grok(tmp.path(), &OFFLINE);
        write_json(
            &tmp.path().join("auth.json"),
            &json!({"https://accounts.x.ai/sign-in": {"key": "xai-123"}}),
        )
        .unwrap();
        assert_eq!(g.live().unwrap(), None);
        assert_eq!(g.foreign_login().unwrap().as_deref(), Some("an API key"));
        let store = Store::open(&tmp.path().join("store"));
        assert_eq!(
            ops::sync_live(&store, &g).unwrap(),
            LiveState::Foreign {
                what: "an API key".into()
            }
        );
    }

    #[test]
    fn switching_replaces_auth_json_whole() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::open(&tmp.path().join("store"));
        let g = grok(tmp.path(), &OFFLINE);
        for (name, user) in [("work", "u-1"), ("perso", "u-2")] {
            let creds = auth(user, name, &format!("r-{name}"), 1_900_000_000);
            let identity = g.identify(&creds).unwrap();
            store
                .save(&Entry::new("grok", name, creds, identity, 1))
                .unwrap();
        }
        let work = store.get("grok", "work").unwrap().unwrap();
        g.install(&work, None).unwrap();

        let said = ops::switch(&store, &g, "perso", false).unwrap();

        assert_eq!(said, "switched Grok to perso (u-2@example.com)");
        let live = read_json(&tmp.path().join("auth.json")).unwrap().unwrap();
        assert_eq!(live, store.get("grok", "perso").unwrap().unwrap().creds);
    }

    #[test]
    fn a_switch_leaves_the_files_other_scopes_alone() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::open(&tmp.path().join("store"));
        let g = grok(tmp.path(), &OFFLINE);
        let creds = auth("u-2", "b", "r-b", 1_900_000_000);
        let identity = g.identify(&creds).unwrap();
        store
            .save(&Entry::new("grok", "perso", creds, identity, 1))
            .unwrap();
        let mut live = auth("u-1", "a", "r-a", 1_900_000_000);
        live["https://accounts.x.ai/sign-in"] = json!({"key": "xai-key"});
        write_json(&tmp.path().join("auth.json"), &live).unwrap();

        let perso = store.get("grok", "perso").unwrap().unwrap();
        g.install(&perso, Some(&live)).unwrap();

        let file = read_json(&tmp.path().join("auth.json")).unwrap().unwrap();
        assert_eq!(file["https://accounts.x.ai/sign-in"]["key"], "xai-key");
        assert!(file.get(format!("{OIDC_SCOPE}u-1")).is_none());
        assert_eq!(g.identify(&file).unwrap().account_id, "u-2");
    }

    #[test]
    fn a_switch_refuses_while_any_x_ai_entry_moved() {
        let tmp = tempfile::tempdir().unwrap();
        let g = grok(tmp.path(), &OFFLINE);
        let path = tmp.path().join("auth.json");
        let two = |second: &str| {
            let mut file = auth("u-1", "a", "r-a", 1_900_000_000);
            let other = format!("{OIDC_SCOPE}u-2");
            file[&other] = auth("u-2", "b", second, 1_900_000_000)[&other].clone();
            file
        };
        write_json(&path, &two("r-new")).unwrap();
        let creds = auth("u-3", "c", "r-c", 1_900_000_000);
        let identity = g.identify(&creds).unwrap();
        let perso = Entry::new("grok", "perso", creds, identity, 1);

        let moved = g.install(&perso, Some(&two("r-old")));
        assert!(moved.unwrap_err().is::<crate::fsx::Changed>());
        assert_eq!(read_json(&path).unwrap().unwrap(), two("r-new"));

        g.install(&perso, Some(&two("r-new"))).unwrap();
        let file = read_json(&path).unwrap().unwrap();
        assert!(file.get(format!("{OIDC_SCOPE}u-2")).is_none());
        assert_eq!(g.identify(&file).unwrap().account_id, "u-3");
    }

    #[test]
    fn a_sign_out_leaves_the_files_other_scopes_alone() {
        let tmp = tempfile::tempdir().unwrap();
        let g = grok(tmp.path(), &OFFLINE);
        let mut live = auth("u-1", "a", "r-a", 1_900_000_000);
        live["https://accounts.x.ai/sign-in"] = json!({"key": "xai-key"});
        write_json(&tmp.path().join("auth.json"), &live).unwrap();

        let moved = g.sign_out(&auth("u-1", "a", "r-old", 1_900_000_000));
        assert!(moved.unwrap_err().is::<crate::fsx::Changed>());
        g.sign_out(&live).unwrap();

        let file = read_json(&tmp.path().join("auth.json")).unwrap().unwrap();
        assert_eq!(file["https://accounts.x.ai/sign-in"]["key"], "xai-key");
        assert!(file.get(format!("{OIDC_SCOPE}u-1")).is_none());
        assert_eq!(g.live().unwrap(), None);
    }

    #[test]
    fn a_sign_out_refuses_while_any_x_ai_entry_moved() {
        let tmp = tempfile::tempdir().unwrap();
        let g = grok(tmp.path(), &OFFLINE);
        let path = tmp.path().join("auth.json");
        let two = |second: &str| {
            let mut file = auth("u-1", "a", "r-a", 1_900_000_000);
            let other = format!("{OIDC_SCOPE}u-2");
            file[&other] = auth("u-2", "b", second, 1_900_000_000)[&other].clone();
            file
        };
        write_json(&path, &two("r-new")).unwrap();

        let moved = g.sign_out(&two("r-old"));
        assert!(moved.unwrap_err().is::<crate::fsx::Changed>());
        assert_eq!(read_json(&path).unwrap().unwrap(), two("r-new"));

        g.sign_out(&two("r-new")).unwrap();
        let file = read_json(&path).unwrap().unwrap();
        assert!(file.get(format!("{OIDC_SCOPE}u-1")).is_none());
        assert!(file.get(format!("{OIDC_SCOPE}u-2")).is_none());
        assert_eq!(g.live().unwrap(), None);
    }

    #[test]
    fn a_refresh_rotates_the_tokens_and_keeps_the_rest() {
        let mut server = mockito::Server::new();
        let token = server
            .mock("POST", "/oauth2/token")
            .match_body(Matcher::AllOf(vec![
                Matcher::UrlEncoded("grant_type".into(), "refresh_token".into()),
                Matcher::UrlEncoded("refresh_token".into(), "r1".into()),
                Matcher::UrlEncoded("client_id".into(), CLIENT_ID.into()),
            ]))
            .with_body(
                json!({
                    "access_token": key("u-1", "new", 1_900_000_000),
                    "refresh_token": "r2",
                    "expires_in": 21600,
                })
                .to_string(),
            )
            .create();
        let tmp = tempfile::tempdir().unwrap();
        let g = grok(tmp.path(), &server.url());
        let mut creds = auth("u-1", "old", "r1", 1);

        let account = g.refresh(&mut creds).unwrap();

        token.assert();
        assert_eq!(account.as_deref(), Some("u-1"));
        let entry = &creds[format!("{OIDC_SCOPE}u-1")];
        assert_eq!(entry["key"], key("u-1", "new", 1_900_000_000));
        assert_eq!(entry["refresh_token"], "r2");
        assert_ne!(entry["expires_at"], "2026-09-01T00:00:00Z");
        assert_eq!(entry["email"], "u-1@example.com");
    }

    #[test]
    fn a_device_sign_in_writes_the_file_the_cli_would() {
        let mut server = mockito::Server::new();
        server
            .mock("POST", "/oauth2/device/code")
            .match_body(Matcher::UrlEncoded("client_id".into(), CLIENT_ID.into()))
            .with_body(
                json!({"device_code": "dc", "verification_uri_complete": "https://accounts.x.ai/device?code=X", "interval": 1})
                    .to_string(),
            )
            .create();
        server
            .mock("POST", "/oauth2/token")
            .with_body(
                json!({
                    "access_token": key("u-9", "a", 1_900_000_000),
                    "refresh_token": "r9",
                    "id_token": jwt(json!({"sub": "u-9", "email": "nine@example.com"})),
                    "expires_in": 21600,
                })
                .to_string(),
            )
            .create();
        let tmp = tempfile::tempdir().unwrap();
        let g = grok(tmp.path(), &server.url());

        let pending = g.begin_login(false).unwrap();
        assert_eq!(pending.url(), "https://accounts.x.ai/device?code=X");
        let login = pending.finish(None).unwrap();

        assert_eq!(login.identity.account_id, "u-9");
        assert_eq!(login.identity.email, "nine@example.com");
        let entry = &login.creds[format!("{OIDC_SCOPE}{CLIENT_ID}")];
        assert_eq!(entry["auth_mode"], "oidc");
        assert_eq!(entry["refresh_token"], "r9");
        assert_eq!(g.refresh_token(&login.creds), Some("r9"));
    }

    #[test]
    fn a_switch_holds_the_lock_the_cli_refreshes_under() {
        let tmp = tempfile::tempdir().unwrap();
        let g = grok(tmp.path(), &OFFLINE);
        let held = g.lock_live().unwrap().unwrap();
        assert!(matches!(
            std::fs::File::open(tmp.path().join("auth.json.lock"))
                .unwrap()
                .try_lock(),
            Err(std::fs::TryLockError::WouldBlock)
        ));
        drop(held);
    }

    #[test]
    fn a_refused_refresh_leaves_the_tokens_alone() {
        let mut server = mockito::Server::new();
        server
            .mock("POST", "/oauth2/token")
            .with_status(400)
            .with_body(r#"{"error":"invalid_grant"}"#)
            .create();
        let tmp = tempfile::tempdir().unwrap();
        let g = grok(tmp.path(), &server.url());
        let mut creds = auth("u-1", "a1", "r1", 1);
        let before = creds.clone();
        let err = g.refresh(&mut creds).unwrap_err();
        assert!(
            err.to_string().contains("sign this credential in again"),
            "{err}"
        );
        assert_eq!(creds, before);
    }

    fn stored(store: &Store, name: &str, creds: &Value) {
        let identity = identity_of(creds).unwrap();
        store
            .save(&Entry::new("grok", name, creds.clone(), identity, 0))
            .unwrap();
    }

    fn lasting(user: &str, access: &str, refresh: &str) -> Value {
        auth(user, access, refresh, now_ms() / 1000 + 7200)
    }

    #[test]
    fn a_session_shares_grok_s_files_but_no_login_lock_or_leader() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("grok");
        std::fs::create_dir_all(dir.join("sessions")).unwrap();
        for own in [
            "auth.json.lock",
            "auth.json.commit.lock",
            "auth-xai-subscription-token.json",
            "active_sessions.json",
            "active_sessions.lock",
            "leader-1a2b.sock",
            "leader.lock",
        ] {
            std::fs::write(dir.join(own), "the live login's").unwrap();
        }
        std::fs::write(dir.join("config.toml"), "").unwrap();
        let live = lasting("u-1", "live", "r-live");
        write_json(&dir.join("auth.json"), &live).unwrap();
        let g = grok(&dir, &OFFLINE);
        let store = Store::open(&tmp.path().join("store"));
        let _lock = store.lock().unwrap();
        stored(&store, "perso", &lasting("u-2", "a", "r"));

        let (lease, spec, home) = crate::session::start(&store, &g, "perso").unwrap();
        assert_eq!((spec.command, spec.var), ("grok", "GROK_HOME"));
        let mut names: Vec<_> = std::fs::read_dir(&home)
            .unwrap()
            .map(|f| f.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        assert_eq!(names, ["auth.json", "config.toml", "sessions"]);
        assert!(home.join("sessions").is_symlink());
        assert_eq!(
            g.relocated(&home)
                .unwrap()
                .live_identity(&read_json(&home.join("auth.json")).unwrap().unwrap())
                .unwrap()
                .unwrap()
                .account_id,
            "u-2"
        );

        write_json(&home.join("auth.json"), &lasting("u-2", "a2", "r2")).unwrap();
        std::fs::write(home.join("leader.sock"), "").unwrap();
        std::fs::write(home.join("active_sessions.json"), "[]").unwrap();
        crate::session::leave(&store, &g, lease);
        assert!(!home.exists());
        let kept = store.get("grok", "perso").unwrap().unwrap();
        assert_eq!(g.refresh_token(&kept.creds), Some("r2"));
        assert_eq!(read_json(&dir.join("auth.json")).unwrap().unwrap(), live);
        assert!(!dir.join("leader.sock").exists());
        assert_eq!(
            std::fs::read_to_string(dir.join("active_sessions.json")).unwrap(),
            "the live login's"
        );
    }

    #[test]
    fn a_session_links_grok_s_home_when_the_login_is_kept_elsewhere() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("grok");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("config.toml"), "").unwrap();
        let elsewhere = tmp.path().join("secrets");
        std::fs::create_dir_all(&elsewhere).unwrap();
        std::fs::write(elsewhere.join("other"), "").unwrap();
        let g = Grok {
            auth_path: elsewhere.join("login.json"),
            dir: dir.clone(),
            api: Api::local(&OFFLINE),
        };
        let store = Store::open(&tmp.path().join("store"));
        let _lock = store.lock().unwrap();
        stored(&store, "perso", &lasting("u-2", "a", "r"));
        let (lease, spec, home) = crate::session::start(&store, &g, "perso").unwrap();
        assert!(spec.unset.contains(&"GROK_AUTH_PATH"));
        assert!(home.join("config.toml").exists());
        assert!(home.join("auth.json").exists());
        assert!(!home.join("other").exists());
        std::fs::write(home.join("new.json"), "{}").unwrap();
        crate::session::leave(&store, &g, lease);
        assert!(dir.join("new.json").exists());
        assert!(!elsewhere.join("new.json").exists());
    }

    #[test]
    fn a_session_never_links_the_login_whatever_its_name() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("grok");
        std::fs::create_dir_all(dir.join("secrets")).unwrap();
        std::fs::write(dir.join("config.toml"), "").unwrap();
        let live = lasting("u-1", "live", "r-live");
        write_json(&dir.join("login.json"), &live).unwrap();
        write_json(&dir.join("secrets/login.json"), &live).unwrap();
        std::os::unix::fs::symlink(dir.join("login.json"), dir.join("linked.json")).unwrap();
        let store = Store::open(&tmp.path().join("store"));
        let _lock = store.lock().unwrap();
        stored(&store, "perso", &lasting("u-2", "a", "r"));
        for (login, hidden) in [
            ("login.json", &["login.json", "linked.json"][..]),
            ("linked.json", &["login.json", "linked.json"]),
            ("secrets/login.json", &["secrets"]),
        ] {
            let g = Grok {
                auth_path: dir.join(login),
                dir: dir.clone(),
                api: Api::local(&OFFLINE),
            };
            let (lease, _, home) = crate::session::start(&store, &g, "perso").unwrap();
            assert!(home.join("config.toml").exists());
            for name in hidden {
                assert!(!home.join(name).exists(), "{login}: {name}");
            }
            crate::session::leave(&store, &g, lease);
            assert_eq!(read_json(&dir.join(login)).unwrap().unwrap(), live);
        }
    }

    #[test]
    fn a_session_s_end_keeps_the_other_keys_stored_with_the_login() {
        let tmp = tempfile::tempdir().unwrap();
        let g = grok(&tmp.path().join("grok"), &OFFLINE);
        let store = Store::open(&tmp.path().join("store"));
        let _lock = store.lock().unwrap();
        let mut creds = lasting("u-2", "a", "r");
        creds["https://api.x.ai"] = json!({"key": "xai-key"});
        stored(&store, "perso", &creds);
        for rotated in [None, Some(lasting("u-2", "a2", "r2"))] {
            let (lease, _, home) = crate::session::start(&store, &g, "perso").unwrap();
            let file = home.join("auth.json");
            let given = read_json(&file).unwrap().unwrap();
            assert_eq!(given.get("https://api.x.ai"), None);
            if let Some(rotated) = &rotated {
                write_json(&file, rotated).unwrap();
            }
            crate::session::leave(&store, &g, lease);
            let kept = store.get("grok", "perso").unwrap().unwrap().creds;
            assert_eq!(kept["https://api.x.ai"]["key"], "xai-key");
            let refresh = if rotated.is_some() { "r2" } else { "r" };
            assert_eq!(g.refresh_token(&kept), Some(refresh));
        }
    }

    #[test]
    fn a_managed_session_on_the_live_login_cannot_renew_it() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("grok");
        let live = lasting("u-1", "a", "r");
        write_json(&dir.join("auth.json"), &live).unwrap();
        let g = grok(&dir, &OFFLINE);
        let store = Store::open(&tmp.path().join("store"));
        let _lock = store.lock().unwrap();
        stored(&store, "work", &live);
        let (lease, _, home) = crate::session::start_managed(&store, &g, "work").unwrap();
        assert!(lease.access_only());
        let creds = read_json(&home.join("auth.json")).unwrap().unwrap();
        assert!(g.access_token(&creds).is_some());
        assert_eq!(oidc(&creds).unwrap().get("refresh_token"), None);
        crate::session::leave(&store, &g, lease);
        assert_eq!(read_json(&dir.join("auth.json")).unwrap().unwrap(), live);
        let kept = store.get("grok", "work").unwrap().unwrap();
        assert_eq!(g.refresh_token(&kept.creds), Some("r"));
        assert!(!g.access_only(&mut json!({"xai::api": {"key": "k"}})));
    }

    #[test]
    fn a_run_s_sessions_are_its_open_ones_and_those_started_in_its_directory() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("home");
        std::fs::create_dir_all(&home).unwrap();
        let link = tmp.path().join("link");
        std::os::unix::fs::symlink(&home, &link).unwrap();
        let alias = tmp.path().join("alias");
        std::os::unix::fs::symlink(&home, &alias).unwrap();
        let sorted = |home: &Path, start: u64, since: SystemTime| {
            let mut found = sessions_of(home, std::process::id(), start, since);
            found.sort();
            found
        };
        let me = std::process::id();
        let start = crate::pidstart::start_time(me).unwrap();
        let past = SystemTime::now() - std::time::Duration::from_secs(60);
        assert!(sessions_of(&home, me, start, past).is_empty());

        let open = |pid: u32, id: &str| json!({"session_id": id, "pid": pid, "cwd": "/w", "opened_at": "2026-12-25T00:00:00Z"});
        write_json(
            &home.join("active_sessions.json"),
            &json!([open(me, "terminal"), open(1, "other")]),
        )
        .unwrap();
        let session = |id: &str, grok_home: &Path| {
            let dir = home.join("sessions").join("%2Fw").join(id);
            std::fs::create_dir_all(&dir).unwrap();
            let summary = json!({"info": {"id": id, "cwd": "/w"}, "grok_home": grok_home});
            write_json(&dir.join("summary.json"), &summary).unwrap();
        };
        session("headless", &home);
        session("aliased", &alias);
        session("live", &tmp.path().join("grok"));
        std::fs::create_dir_all(home.join("sessions/%2Fw/unfinished")).unwrap();

        assert_eq!(
            sorted(&home, start, past),
            ["aliased", "headless", "terminal"]
        );
        assert_eq!(sorted(&link, start + 1, past), ["aliased", "headless"]);
        let later = SystemTime::now() + std::time::Duration::from_secs(60);
        assert_eq!(sessions_of(&home, me, start, later), ["terminal"]);
    }
}
