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
    let mut entry = Entry::new(p.id(), name, done.creds, done.identity, now_ms());
    let _lock = store.lock()?;
    may()?;
    refuse_in_use(store, p, name)?;
    let replaced = store.get(p.id(), name)?;
    if !force && replaced.is_some() {
        bail!(
            "{} was stored while this login was in progress",
            entry.qualified()
        );
    }
    if let Some(old) = replaced.filter(|old| old.meta.account_id == entry.meta.account_id) {
        entry.meta.label = old.meta.label;
        entry.creds = p.synced(&old.creds, entry.creds);
    }
    ensure_new_account(store, &entry)?;
    store.save(&entry)?;
    let message = format!("signed in and {}", stored_message(p, &entry));
    logbook::note(
        store,
        Event::new(Kind::Store, true, message).about(p.id(), Some(name)),
    );
    Ok(entry)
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
