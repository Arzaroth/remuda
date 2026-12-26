use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};
pub use inferfolio::credentials::Meta;
use serde_json::Value;

use crate::fsx::{read_json, write_json, write_private};
use crate::provider::Identity;

#[derive(Debug, Clone)]
pub struct Entry {
    pub provider: String,
    pub name: String,
    pub creds: Value,
    pub meta: Meta,
    /// False when the sidecar was written for other tokens than these: its
    /// account cannot be trusted until the provider says whose they are.
    pub verified: bool,
}

impl Entry {
    pub fn new(
        provider: &str,
        name: &str,
        creds: Value,
        identity: Identity,
        captured_at: i64,
    ) -> Self {
        Entry {
            provider: provider.to_owned(),
            name: name.to_owned(),
            creds,
            meta: Meta {
                label: None,
                account_id: identity.account_id,
                email: identity.email,
                captured_at,
                oauth_account: identity.oauth_account,
                creds_digest: None,
            },
            verified: true,
        }
    }

    /// Whether this stored identity can be used for a restricted operation.
    /// Older entries without a digest still work for ordinary store commands.
    pub fn has_verified_identity(&self) -> bool {
        let id = &self.meta.account_id;
        self.verified
            && self.meta.creds_digest.is_some()
            && !id.is_empty()
            && (self.provider != "claude"
                || id
                    .split_once("__")
                    .is_some_and(|(u, o)| !u.is_empty() && !o.is_empty()))
    }

    /// Check the credential about to be used, including a running session's
    /// possibly rotated copy, against this entry's verified identity.
    pub fn confirm_identity(&self, p: &dyn crate::Provider, creds: &Value) -> Result<()> {
        ensure!(
            self.has_verified_identity() && p.id() == self.provider,
            "unverified login identity"
        );
        if p.id() == "codex" {
            crate::codex::check_route(creds)?;
        }
        let id = p.identify(creds).map_err(|_| {
            anyhow::anyhow!("could not verify the selected login with its provider")
        })?;
        ensure!(
            id.account_id == self.meta.account_id,
            "the selected login changed identity"
        );
        Ok(())
    }

    pub fn qualified(&self) -> String {
        format!("{}/{}", self.provider, self.name)
    }
}

pub(crate) fn digest(text: &str) -> String {
    inferfolio::credentials::digest(text.as_bytes())
}

/// The id a Claude sidecar written before logins were keyed on their
/// organization has to move to, read from its own `oauthAccount`.
fn rekeyed(provider: &str, meta: &Meta) -> Option<String> {
    if provider != "claude" {
        return None;
    }
    let account = meta.oauth_account.as_ref()?;
    let uuid = account.get("accountUuid")?.as_str()?;
    let id = inferfolio::accounts::claude(
        uuid,
        account.get("organizationUuid").and_then(Value::as_str),
    );
    (meta.account_id == uuid && id != meta.account_id).then_some(id)
}

pub(crate) fn validate_provider(provider: &str) -> Result<()> {
    if provider.is_empty() || !provider.chars().all(|c| c.is_ascii_lowercase()) {
        bail!("{provider:?} is not a provider");
    }
    Ok(())
}

pub fn validate_name(name: &str) -> Result<()> {
    let ok = !name.is_empty()
        && !name.starts_with('.')
        && !name.ends_with(".meta")
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
    if !ok {
        bail!("{name:?} is not a usable name: letters, digits, '-', '_' and '.' only");
    }
    Ok(())
}

/// `<root>/<provider>/<name>.json` beside `<name>.meta.json`.
pub struct Store {
    root: PathBuf,
}

impl Store {
    pub fn open(root: &Path) -> Self {
        Store {
            root: root.to_owned(),
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Held for the length of a command, never across a wait on the user, or
    /// the refresh timer stalls behind it.
    pub fn lock(&self) -> Result<fs::File> {
        crate::fsx::lock(&self.root)
    }

    fn creds_path(&self, provider: &str, name: &str) -> PathBuf {
        self.root.join(provider).join(format!("{name}.json"))
    }

    fn meta_path(&self, provider: &str, name: &str) -> PathBuf {
        self.root.join(provider).join(format!("{name}.meta.json"))
    }

    /// Unix milliseconds of the last file change, including a rename into
    /// this slot. A name-only observation from before then cannot be trusted.
    pub fn credential_changed_at(&self, provider: &str, name: &str) -> Result<i64> {
        use std::os::unix::fs::MetadataExt;
        validate_provider(provider)?;
        validate_name(name)?;
        let meta = fs::metadata(self.creds_path(provider, name))?;
        Ok(meta.ctime() * 1000 + meta.ctime_nsec() / 1_000_000)
    }

    pub fn get(&self, provider: &str, name: &str) -> Result<Option<Entry>> {
        validate_provider(provider)?;
        validate_name(name)?;
        let path = self.creds_path(provider, name);
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e).with_context(|| format!("failed to read {}", path.display())),
        };
        let creds = serde_json::from_str(&text)
            .with_context(|| format!("{} is not valid JSON", path.display()))?;
        let meta = read_json(&self.meta_path(provider, name))?
            .with_context(|| format!("{provider}/{name} has no {name}.meta.json"))?;
        let mut meta: Meta = serde_json::from_value(meta)
            .with_context(|| format!("{provider}/{name}.meta.json is malformed"))?;
        if let Some(id) = rekeyed(provider, &meta) {
            meta.account_id = id;
        }
        let verified = meta.matches(text.as_bytes());
        Ok(Some(Entry {
            provider: provider.to_owned(),
            name: name.to_owned(),
            creds,
            meta,
            verified,
        }))
    }

    fn names(&self, provider: &str) -> Result<Vec<String>> {
        validate_provider(provider)?;
        let dir = self.root.join(provider);
        let read = match fs::read_dir(&dir) {
            Ok(r) => r,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => {
                return Err(e).with_context(|| format!("failed to read {}", dir.display()));
            }
        };
        Ok(inferfolio::credentials::names(read))
    }

    pub fn list_checked(&self, provider: &str) -> Result<Vec<Entry>> {
        self.names(provider)?
            .iter()
            .map(|name| {
                self.get(provider, name)?
                    .context("credential disappeared while reading the store")
            })
            .collect()
    }

    pub fn list(&self, provider: &str) -> Result<Vec<Entry>> {
        Ok(self
            .names(provider)?
            .iter()
            .filter_map(|n| match self.get(provider, n) {
                Ok(entry) => entry,
                Err(e) => {
                    eprintln!("warning: skipping {provider}/{n}: {e:#}");
                    None
                }
            })
            .collect())
    }

    pub fn save(&self, entry: &Entry) -> Result<()> {
        validate_provider(&entry.provider)?;
        validate_name(&entry.name)?;
        let mut creds = serde_json::to_string_pretty(&entry.creds)?;
        creds.push('\n');
        let mut meta = entry.meta.clone();
        meta.creds_digest = Some(digest(&creds));
        self.write_pair(
            &entry.provider,
            &entry.name,
            &creds,
            &serde_json::to_value(&meta)?,
        )
    }

    /// A crash between the two renames must leave a sidecar whose digest
    /// does not match, never one that passes for the other half. So the
    /// credential goes first, except over a sidecar with no digest (written by
    /// 0.1.0), which would pass for anything: that one is replaced first.
    fn write_pair(&self, provider: &str, name: &str, creds: &str, meta: &Value) -> Result<()> {
        let meta_path = self.meta_path(provider, name);
        let creds_path = self.creds_path(provider, name);
        let legacy = read_json(&meta_path)
            .ok()
            .flatten()
            .is_some_and(|m| m.get("credsDigest").is_none());
        if legacy {
            write_json(&meta_path, meta)?;
            return write_private(&creds_path, creds);
        }
        write_private(&creds_path, creds)?;
        write_json(&meta_path, meta)
    }

    /// Writes the id [`Store::get`] reads an older Claude sidecar under into
    /// the sidecar itself, for TokenGauge, which reads the file. Only the
    /// sidecar changes, so its digest still holds.
    pub fn rekey(&self, provider: &str) -> Result<()> {
        for entry in self.list(provider)? {
            let path = self.meta_path(provider, &entry.name);
            let Some(mut meta) = read_json(&path)? else {
                continue;
            };
            let Some(stored) = meta.get("accountId").and_then(Value::as_str) else {
                continue;
            };
            if entry.verified && stored != entry.meta.account_id {
                meta["accountId"] = Value::String(entry.meta.account_id.clone());
                write_json(&path, &meta)?;
            }
        }
        Ok(())
    }

    /// An entry's credential file as it is, and its sidecar.
    pub fn files(&self, provider: &str, name: &str) -> Result<Option<(String, Value)>> {
        validate_provider(provider)?;
        validate_name(name)?;
        let path = self.creds_path(provider, name);
        let creds = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e).with_context(|| format!("failed to read {}", path.display())),
        };
        let meta = read_json(&self.meta_path(provider, name))?
            .with_context(|| format!("{provider}/{name} has no {name}.meta.json"))?;
        Ok(Some((creds, meta)))
    }

    /// Stores an entry from the files [`Store::files`] read elsewhere, the
    /// credential byte for byte, so its digest still holds.
    pub fn put_files(&self, provider: &str, name: &str, creds: &str, meta: &Value) -> Result<()> {
        validate_name(name)?;
        validate_provider(provider)?;
        let mut meta = meta.clone();
        if let Some(fields) = meta.as_object_mut() {
            fields
                .entry("credsDigest")
                .or_insert_with(|| Value::String(digest(creds)));
        }
        self.write_pair(provider, name, creds, &meta)
    }

    /// Keeps tokens nothing else would hold, in a file `list` does not show.
    pub fn set_aside(&self, provider: &str, account: &str, creds: &Value) -> Result<PathBuf> {
        validate_provider(provider)?;
        let account: String = account
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let path = self.root.join(provider).join(format!(
            ".set-aside-{account}-{}.json",
            crate::fsx::now_ms()
        ));
        write_json(&path, creds)?;
        Ok(path)
    }

    pub fn rename(&self, provider: &str, from: &str, to: &str) -> Result<()> {
        validate_name(from)?;
        validate_name(to)?;
        if self.get(provider, to)?.is_some() {
            bail!("{provider}/{to} already exists");
        }
        self.get(provider, from)?
            .with_context(|| format!("no credential named {provider}/{from}"))?;
        fs::rename(self.meta_path(provider, from), self.meta_path(provider, to))
            .with_context(|| format!("failed to move {provider}/{from}"))?;
        if let Err(e) = fs::rename(
            self.creds_path(provider, from),
            self.creds_path(provider, to),
        ) {
            let _ = fs::rename(self.meta_path(provider, to), self.meta_path(provider, from));
            return Err(e).with_context(|| format!("failed to move {provider}/{from}"));
        }
        Ok(())
    }

    pub fn remove(&self, provider: &str, name: &str) -> Result<()> {
        validate_provider(provider)?;
        validate_name(name)?;
        fs::remove_file(self.creds_path(provider, name))
            .with_context(|| format!("no credential named {provider}/{name}"))?;
        let _ = fs::remove_file(self.meta_path(provider, name));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn entry(name: &str, account: &str) -> Entry {
        Entry::new(
            "claude",
            name,
            json!({"claudeAiOauth": {"accessToken": "a", "refreshToken": "r"}}),
            Identity {
                account_id: account.into(),
                email: format!("{name}@example.com"),
                oauth_account: Some(json!({"accountUuid": account})),
            },
            1,
        )
    }

    fn before_organizations(tmp: &Path, store: &Store, provider: &str) -> Value {
        let mut old = entry("work", "u-1");
        old.provider = provider.into();
        old.meta.oauth_account = Some(json!({"accountUuid": "u-1", "organizationUuid": "o-team"}));
        store.save(&old).unwrap();
        read_json(&tmp.join(provider).join("work.meta.json"))
            .unwrap()
            .unwrap()
    }

    #[test]
    fn a_claude_sidecar_keyed_before_organizations_is_read_and_rewritten_under_its_organization() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::open(tmp.path());
        let before = before_organizations(tmp.path(), &store, "claude");
        let meta_path = tmp.path().join("claude/work.meta.json");
        let creds = fs::read(tmp.path().join("claude/work.json")).unwrap();

        let work = store.get("claude", "work").unwrap().unwrap();
        assert_eq!(work.meta.account_id, "u-1__o-team");
        assert_eq!(read_json(&meta_path).unwrap().unwrap(), before);

        store.rekey("claude").unwrap();
        let mut after = before.clone();
        after["accountId"] = json!("u-1__o-team");
        assert_eq!(read_json(&meta_path).unwrap().unwrap(), after);
        assert_eq!(
            fs::read(tmp.path().join("claude/work.json")).unwrap(),
            creds
        );
        assert!(store.get("claude", "work").unwrap().unwrap().verified);
    }

    #[test]
    fn only_a_claude_sidecar_naming_its_organization_is_rekeyed() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::open(tmp.path());
        let before = before_organizations(tmp.path(), &store, "codex");
        store.rekey("codex").unwrap();
        assert_eq!(
            store.get("codex", "work").unwrap().unwrap().meta.account_id,
            "u-1"
        );
        assert_eq!(
            read_json(&tmp.path().join("codex/work.meta.json"))
                .unwrap()
                .unwrap(),
            before
        );

        store.save(&entry("perso", "u-2")).unwrap();
        store.rekey("claude").unwrap();
        assert_eq!(
            store
                .get("claude", "perso")
                .unwrap()
                .unwrap()
                .meta
                .account_id,
            "u-2"
        );
    }

    #[test]
    fn a_sidecar_whose_tokens_are_not_its_own_keeps_its_id_on_disk() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::open(tmp.path());
        let before = before_organizations(tmp.path(), &store, "claude");
        fs::write(tmp.path().join("claude/work.json"), "{}\n").unwrap();
        store.rekey("claude").unwrap();
        assert_eq!(
            read_json(&tmp.path().join("claude/work.meta.json"))
                .unwrap()
                .unwrap(),
            before
        );
    }

    #[test]
    fn an_entry_round_trips_through_two_files_under_its_provider() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::open(tmp.path());
        store.save(&entry("work", "u-1")).unwrap();
        store.save(&entry("perso", "u-2")).unwrap();
        let all = store.list("claude").unwrap();
        assert_eq!(
            all.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(),
            ["perso", "work"]
        );
        let work = store.get("claude", "work").unwrap().unwrap();
        assert_eq!(work.meta.account_id, "u-1");
        assert_eq!(work.qualified(), "claude/work");
        assert!(tmp.path().join("claude/work.meta.json").exists());
        assert!(store.list("codex").unwrap().is_empty());
    }

    #[test]
    fn a_sidecar_still_naming_a_chosen_seat_loads() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::open(tmp.path());
        store.save(&entry("work", "u-1")).unwrap();
        let path = tmp.path().join("claude/work.meta.json");
        let mut meta: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        meta["seatTier"] = json!("team_premium");
        fs::write(&path, meta.to_string()).unwrap();
        let work = store.get("claude", "work").unwrap().unwrap();
        assert!(work.verified);
        assert_eq!(work.meta.account_id, "u-1");
    }

    #[test]
    fn a_sidecar_without_a_config_block_leaves_it_out() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::open(tmp.path());
        let mut e = entry("work", "u-1");
        e.provider = "codex".into();
        e.meta.oauth_account = None;
        store.save(&e).unwrap();
        let meta = read_json(&tmp.path().join("codex/work.meta.json"))
            .unwrap()
            .unwrap();
        assert!(meta.get("oauthAccount").is_none());
        assert_eq!(meta["accountId"], "u-1");
    }

    #[test]
    fn provider_ids_are_checked_before_accessing_the_store() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::open(&tmp.path().join("store"));
        let mut login = entry("work", "id");
        let absolute = tmp.path().join("outside");
        for bad in [
            "",
            ".",
            "..",
            "../outside",
            "some/path",
            absolute.to_str().unwrap(),
        ] {
            login.provider = bad.to_owned();
            assert!(store.save(&login).is_err());
            assert!(store.get(bad, "work").is_err());
            assert!(store.list(bad).is_err());
            assert!(store.files(bad, "work").is_err());
            assert!(store.set_aside(bad, "id", &login.creds).is_err());
            assert!(store.remove(bad, "work").is_err());
        }
        assert!(!tmp.path().join("outside").exists());
    }

    #[test]
    fn names_cannot_escape_the_store_or_shadow_a_sidecar() {
        for bad in ["", "../x", ".hidden", "a/b", "x.meta"] {
            assert!(validate_name(bad).is_err(), "{bad} accepted");
        }
        validate_name("work-2.max").unwrap();
    }

    #[test]
    fn renaming_moves_both_files_and_never_overwrites() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::open(tmp.path());
        store.save(&entry("work", "u-1")).unwrap();
        store.save(&entry("perso", "u-2")).unwrap();

        let err = store.rename("claude", "work", "perso").unwrap_err();
        assert!(err.to_string().contains("already exists"), "{err}");
        assert!(store.rename("claude", "nope", "other").is_err());

        store.rename("claude", "work", "job").unwrap();
        assert!(store.get("claude", "work").unwrap().is_none());
        assert_eq!(
            store.get("claude", "job").unwrap().unwrap().meta.account_id,
            "u-1"
        );
    }

    #[test]
    fn one_broken_entry_does_not_hide_the_others() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::open(tmp.path());
        store.save(&entry("work", "u-1")).unwrap();
        std::fs::write(tmp.path().join("claude/broken.json"), "{}").unwrap();
        let names: Vec<String> = store
            .list("claude")
            .unwrap()
            .into_iter()
            .map(|e| e.name)
            .collect();
        assert_eq!(names, ["work"]);
    }

    #[test]
    fn a_sidecar_written_for_other_tokens_is_caught() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::open(tmp.path());
        store.save(&entry("work", "u-1")).unwrap();
        assert!(store.get("claude", "work").unwrap().unwrap().verified);
        let meta = read_json(&tmp.path().join("claude/work.meta.json"))
            .unwrap()
            .unwrap();
        assert_eq!(meta["credsDigest"].as_str().unwrap().len(), 64);

        write_json(
            &tmp.path().join("claude/work.json"),
            &serde_json::json!({"claudeAiOauth": {"accessToken": "other"}}),
        )
        .unwrap();
        assert!(!store.get("claude", "work").unwrap().unwrap().verified);

        let mut legacy = meta.clone();
        legacy.as_object_mut().unwrap().remove("credsDigest");
        write_json(&tmp.path().join("claude/work.meta.json"), &legacy).unwrap();
        assert!(store.get("claude", "work").unwrap().unwrap().verified);
    }

    #[test]
    fn a_sidecar_without_a_digest_is_replaced_before_the_credential() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::open(tmp.path());
        store.save(&entry("work", "u-1")).unwrap();
        let meta_path = tmp.path().join("claude/work.meta.json");
        let mut legacy = read_json(&meta_path).unwrap().unwrap();
        legacy.as_object_mut().unwrap().remove("credsDigest");
        write_json(&meta_path, &legacy).unwrap();
        // The sidecar's write fails: its temp file is already there.
        let blocker = tmp.path().join(format!(
            "claude/.work.meta.json.remuda-{}",
            std::process::id()
        ));
        std::fs::write(&blocker, "").unwrap();

        let mut changed = entry("work", "u-2");
        changed.creds = serde_json::json!({"claudeAiOauth": {"accessToken": "b"}});
        assert!(store.save(&changed).is_err());

        let after = store.get("claude", "work").unwrap().unwrap();
        assert_eq!(after.creds["claudeAiOauth"]["accessToken"], "a");
        assert_eq!(after.meta.account_id, "u-1");
    }

    fn legacy_work(tmp: &Path, store: &Store) -> Value {
        store.save(&entry("work", "u-1")).unwrap();
        let meta_path = tmp.join("claude/work.meta.json");
        let mut legacy = read_json(&meta_path).unwrap().unwrap();
        legacy.as_object_mut().unwrap().remove("credsDigest");
        write_json(&meta_path, &legacy).unwrap();
        legacy
    }

    fn blocked(tmp: &Path, file: &str) {
        let blocker = tmp.join(format!("claude/.{file}.remuda-{}", std::process::id()));
        std::fs::write(&blocker, "").unwrap();
    }

    #[test]
    fn files_put_over_a_sidecar_without_a_digest_replace_it_first() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::open(tmp.path());
        let legacy = legacy_work(tmp.path(), &store);
        blocked(tmp.path(), "work.meta.json");

        let mut meta = legacy.clone();
        meta["accountId"] = json!("u-2");
        let creds = "{\"claudeAiOauth\": {\"accessToken\": \"b\"}}\n";
        assert!(store.put_files("claude", "work", creds, &meta).is_err());

        let after = store.get("claude", "work").unwrap().unwrap();
        assert_eq!(after.creds["claudeAiOauth"]["accessToken"], "a");
        assert_eq!(after.meta.account_id, "u-1");
    }

    #[test]
    fn files_put_with_a_sidecar_without_a_digest_are_given_one() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::open(tmp.path());
        let legacy = legacy_work(tmp.path(), &store);
        blocked(tmp.path(), "work.json");

        let mut meta = legacy.clone();
        meta["accountId"] = json!("u-2");
        let creds = "{\"claudeAiOauth\": {\"accessToken\": \"b\"}}\n";
        assert!(store.put_files("claude", "work", creds, &meta).is_err());

        let after = store.get("claude", "work").unwrap().unwrap();
        assert_eq!(after.meta.account_id, "u-2");
        assert!(!after.verified);

        store.put_files("claude", "work", creds, &meta).unwrap();
        let after = store.get("claude", "work").unwrap().unwrap();
        assert!(after.verified);
        assert_eq!(
            after.meta.creds_digest.as_deref(),
            Some(digest(creds).as_str())
        );
    }

    #[test]
    fn files_put_over_a_sidecar_that_is_not_json_replace_it() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::open(tmp.path());
        std::fs::create_dir_all(tmp.path().join("claude")).unwrap();
        std::fs::write(tmp.path().join("claude/work.meta.json"), "not json").unwrap();
        let mut meta = serde_json::to_value(&entry("work", "u-1").meta).unwrap();
        meta.as_object_mut().unwrap().remove("credsDigest");
        let creds = "{\"claudeAiOauth\": {\"accessToken\": \"b\"}}\n";

        store.put_files("claude", "work", creds, &meta).unwrap();

        let after = store.get("claude", "work").unwrap().unwrap();
        assert!(after.verified);
        assert_eq!(after.meta.account_id, "u-1");
    }

    #[test]
    fn removing_takes_the_sidecar_with_it() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::open(tmp.path());
        store.save(&entry("work", "u-1")).unwrap();
        store.remove("claude", "work").unwrap();
        assert!(!tmp.path().join("claude/work.meta.json").exists());
        assert!(store.remove("claude", "work").is_err());
    }
}
