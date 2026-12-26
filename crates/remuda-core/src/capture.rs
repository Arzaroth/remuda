use crate::fsx::now_ms;
use crate::logbook::{self, Event, Kind};
use crate::ops::LiveState;
use crate::provider::Provider;
use crate::session;
use crate::store::{Entry, Store, validate_name};
use anyhow::{Context, Result, bail};

/// Import the live login while holding the store lock, after syncing live state.
pub fn import(
    store: &Store,
    p: &dyn Provider,
    state: &LiveState,
    name: &str,
    force: bool,
) -> Result<Entry> {
    validate_name(name)?;
    if let Some(current) = state.active_name() {
        bail!("the live {} login is already stored as {current}", p.name());
    }
    refuse_in_use(store, p, name)?;
    let creds = p
        .live()?
        .with_context(|| format!("{} is not signed in", p.name()))?;
    if !force && store.get(p.id(), name)?.is_some() {
        bail!(
            "{}/{name} already exists, pass --force to replace it",
            p.id()
        );
    }
    let own = p.live_identity(&creds)?;
    let identity = match (p.identify(&creds), own) {
        (Ok(confirmed), Some(own)) if own.account_id == confirmed.account_id => own,
        (Ok(confirmed), _) => confirmed,
        (Err(_), Some(own)) if store.list(p.id())?.is_empty() => own,
        (Err(err), _) => {
            return Err(err.context(format!(
                "could not confirm whose {} login this is; retry online",
                p.name()
            )));
        }
    };
    let entry = Entry::new(p.id(), name, creds, identity, now_ms());
    ensure_new_account(store, &entry)?;
    store.save(&entry)?;
    let message = stored_message(p, &entry);
    logbook::note(
        store,
        Event::new(Kind::Store, true, &message).about(p.id(), Some(name)),
    );
    Ok(entry)
}

pub fn stored_message(p: &dyn Provider, entry: &Entry) -> String {
    format!(
        "stored {} ({}, {})",
        entry.qualified(),
        entry.meta.email,
        plan_shown(p, entry)
    )
}

fn ensure_new_account(store: &Store, entry: &Entry) -> Result<()> {
    if let Some(other) = store
        .list(&entry.provider)?
        .into_iter()
        .find(|e| e.meta.account_id == entry.meta.account_id && e.name != entry.name)
    {
        bail!(
            "{} is already stored as {}; remove it first to store it again",
            entry.meta.email,
            other.qualified()
        );
    }
    Ok(())
}

/// Takes the store lock itself: a login has spent minutes in the browser by
/// the time it gets here, and nothing may hold the lock across that.
pub fn save_login(
    store: &Store,
    p: &dyn Provider,
    name: &str,
    force: bool,
    done: crate::provider::Login,
) -> Result<Entry> {
    save_login_if(store, p, name, force, done, || Ok(()))
}

/// `save_login`, unless `may` refuses it once the store is locked.
pub fn save_login_if(
    store: &Store,
    p: &dyn Provider,
    name: &str,
    force: bool,
    done: crate::provider::Login,
    may: impl FnOnce() -> Result<()>,
) -> Result<Entry> {
    let target = LoginTarget::read(store, p, name, force)?;
    if !force && target.exists() {
        bail!(
            "{}/{name} already exists, pass --force to replace it",
            p.id()
        );
    }
    target.save(store, p, done, may)
}

#[derive(Clone)]
pub struct LoginTarget {
    provider: &'static str,
    name: String,
    previous: Option<(String, i64)>,
    force: bool,
}

impl LoginTarget {
    pub fn read(store: &Store, p: &dyn Provider, name: &str, force: bool) -> Result<Self> {
        refuse_in_use(store, p, name)?;
        let previous = store
            .get(p.id(), name)?
            .map(|e| (e.meta.account_id, e.meta.captured_at));
        Ok(Self {
            provider: p.id(),
            name: name.into(),
            previous,
            force,
        })
    }

    pub fn exists(&self) -> bool {
        self.previous.is_some()
    }

    pub fn save(
        self,
        store: &Store,
        p: &dyn Provider,
        done: crate::provider::Login,
        may: impl FnOnce() -> Result<()>,
    ) -> Result<Entry> {
        anyhow::ensure!(self.provider == p.id(), "sign-in provider changed");
        let name = self.name.as_str();
        let _lock = store.lock()?;
        may()?;
        let _live = if self.exists() { p.lock_live()? } else { None };
        let outgoing = if self.exists() {
            let (state, live) = crate::ops::sync_live_read(store, p)?;
            match state {
                LiveState::Stored {
                    name: active,
                    synced,
                } if active == name => {
                    if !synced {
                        bail!("cannot confirm the active login is {}/{name}", p.id());
                    }
                    if crate::process::sessions_open(p).is_some() {
                        bail!("close {} sessions before signing in again", p.name());
                    }
                    live
                }
                _ => None,
            }
        } else {
            None
        };
        refuse_in_use(store, p, name)?;
        let replaced = store.get(p.id(), name)?;
        if replaced
            .as_ref()
            .map(|e| (&e.meta.account_id, e.meta.captured_at))
            != self.previous.as_ref().map(|(id, at)| (id, *at))
        {
            bail!("{}/{name} changed while signing in, start again", p.id());
        }
        let mut entry = Entry::new(p.id(), name, done.creds, done.identity, now_ms());
        if let Some(old) = replaced {
            if old.meta.account_id == entry.meta.account_id {
                entry.meta.label = old.meta.label;
                entry.creds = p.synced(&old.creds, entry.creds);
            } else if outgoing.is_some() {
                bail!(
                    "sign in with the same account as active login {}",
                    entry.qualified()
                );
            } else if !self.force {
                bail!(
                    "{} belongs to a different account, pass --force to replace it",
                    entry.qualified()
                );
            }
        }
        ensure_new_account(store, &entry)?;
        persist_login(store, p, &entry, outgoing)?;
        let message = format!("signed in and {}", stored_message(p, &entry));
        logbook::note(
            store,
            Event::new(Kind::Store, true, message).about(p.id(), Some(name)),
        );
        Ok(entry)
    }
}

#[derive(Debug)]
pub struct SavedButNotInstalled(String);

impl std::fmt::Display for SavedButNotInstalled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

fn persist_login(
    store: &Store,
    p: &dyn Provider,
    entry: &Entry,
    outgoing: Option<serde_json::Value>,
) -> Result<()> {
    let save = || {
        let marker = outgoing
            .as_ref()
            .filter(|live| p.id() == "codex" && **live != entry.creds)
            .map(|live| crate::ops::mark_rotation(store, entry, live))
            .transpose()?;
        store.save(entry)?;
        Ok(marker)
    };
    let marker = save().or_else(|error: anyhow::Error| {
        let kept = store.set_aside(p.id(), &entry.meta.account_id, &entry.creds)?;
        Err(error.context(format!(
            "could not save {}, its tokens are in {}",
            entry.qualified(),
            kept.display()
        )))
    })?;
    if let Some(live) = outgoing
        && let Err(error) = p.install(entry, Some(&live))
    {
        let recovery = match store.set_aside(p.id(), &entry.meta.account_id, &entry.creds) {
            Ok(kept) => format!("A copy is in {}", kept.display()),
            Err(why) => format!("Could not keep a recovery copy: {why}"),
        };
        return Err(error.context(SavedButNotInstalled(format!(
            "saved {}, but could not update {}. {recovery}",
            entry.qualified(),
            p.name()
        ))));
    }
    if let Some(marker) = marker {
        let _ = std::fs::remove_file(marker);
    }
    Ok(())
}

pub fn refuse_in_use(store: &Store, p: &dyn Provider, name: &str) -> Result<()> {
    crate::store::validate_provider(p.id())?;
    validate_name(name)?;
    if session::in_use(store, p.id(), name) {
        bail!(
            "{}/{name} is in a `remuda run` session; end it first",
            p.id()
        );
    }
    Ok(())
}

/// The seat a Claude Team login holds, as the user reads it.
pub fn seat_shown(p: &dyn Provider, e: &Entry) -> Option<&'static str> {
    (p.id() == "claude")
        .then(|| crate::claude::seat(e))
        .flatten()
        .map(crate::claude::seat_word)
}

/// The plan as listed: a Team login says which seat, and says Team when only
/// its profile does.
pub fn plan_shown(p: &dyn Provider, e: &Entry) -> String {
    let mut plan = p.plan(&e.creds);
    if plan == "-" && p.id() == "claude" && crate::claude::on_team(e) {
        plan = "team".to_owned();
    }
    match seat_shown(p, e) {
        Some(seat) => format!("{plan} {seat}"),
        None => plan,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::testing::{OFFLINE, env, identity, oauth};

    #[test]
    fn library_saves_are_create_only_without_force() {
        let e = env(&OFFLINE);
        let done = |token| crate::provider::Login {
            creds: oauth("a", token, 1000),
            identity: identity("u-work"),
        };
        save_login(&e.store, &e.claude, "work", false, done("first")).unwrap();
        let err = save_login(&e.store, &e.claude, "work", false, done("second")).unwrap_err();
        assert!(err.to_string().contains("already exists"));
        assert_eq!(e.stored_refresh_token("work").as_deref(), Some("first"));
    }

    #[test]
    fn failed_sign_in_retry_preserves_the_pending_codex_installation() {
        use crate::codex::testing::{auth, codex};
        let e = env(&OFFLINE);
        let p = codex(e.tmp.path(), &OFFLINE);
        let login = |token| {
            let creds = auth("acct-1", token, token, 1_900_000_000);
            let id = p.identify(&creds).unwrap();
            Entry::new("codex", "work", creds, id, 1)
        };
        let live = login("old").creds;
        crate::fsx::write_json(&e.tmp.path().join("auth.json"), &live).unwrap();
        let install = e
            .tmp
            .path()
            .join(format!(".auth.json.remuda-{}", std::process::id()));
        let save = e
            .store
            .root()
            .join(format!("codex/.work.json.remuda-{}", std::process::id()));
        std::fs::create_dir(&install).unwrap();
        let pending = login("pending");
        let attempt = |entry: &Entry| persist_login(&e.store, &p, entry, Some(live.clone()));
        assert!(
            attempt(&pending)
                .unwrap_err()
                .to_string()
                .contains("could not update")
        );
        for token in ["retry", "another"] {
            std::fs::create_dir(&save).unwrap();
            assert!(
                attempt(&login(token))
                    .unwrap_err()
                    .to_string()
                    .contains("could not save")
            );
            std::fs::remove_dir(&save).unwrap();
            crate::ops::sync_live(&e.store, &p).unwrap();
            assert_eq!(
                e.store.get("codex", "work").unwrap().unwrap().creds,
                pending.creds
            );
        }
        let next = login("saved");
        assert!(
            attempt(&next)
                .unwrap_err()
                .to_string()
                .contains("could not update")
        );
        crate::ops::sync_live(&e.store, &p).unwrap();
        assert_eq!(
            e.store.get("codex", "work").unwrap().unwrap().creds,
            next.creds
        );
        assert_eq!(p.live().unwrap(), Some(live.clone()));
        std::fs::remove_dir(install).unwrap();
        attempt(&next).unwrap();
        assert_eq!(p.live().unwrap(), Some(next.creds));
    }

    #[test]
    fn failed_codex_install_keeps_equal_expiry_tokens_through_sync() {
        use crate::codex::testing::{auth, codex};
        let e = env(&OFFLINE);
        let p = codex(e.tmp.path(), &OFFLINE);
        let old = auth("acct-1", "a", "old", 1_900_000_000);
        let next = auth("acct-1", "b", "new", 1_900_000_000);
        let entry = Entry::new("codex", "work", next.clone(), p.identify(&next).unwrap(), 1);
        crate::fsx::write_json(&e.tmp.path().join("auth.json"), &old).unwrap();
        let block = e
            .tmp
            .path()
            .join(format!(".auth.json.remuda-{}", std::process::id()));
        std::fs::create_dir(&block).unwrap();
        let err = persist_login(&e.store, &p, &entry, Some(old.clone())).unwrap_err();
        assert!(err.is::<SavedButNotInstalled>());
        assert!(err.to_string().contains("could not update"), "{err:#}");
        crate::ops::sync_live(&e.store, &p).unwrap();
        assert_eq!(e.store.get("codex", "work").unwrap().unwrap().creds, next);
        assert_eq!(p.live().unwrap(), Some(old.clone()));
        std::fs::remove_dir(block).unwrap();
        persist_login(&e.store, &p, &entry, Some(old)).unwrap();
        assert_eq!(p.live().unwrap(), Some(next));
        assert!(!e.store.root().read_dir().unwrap().any(|file| {
            file.unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with(".codex-install-")
        }));
    }
}
