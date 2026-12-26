use anyhow::{Context, Result, bail};

use crate::fsx::now_ms;
use crate::logbook::{self, By, Event, Kind};
use crate::provider::{Identity, Provider};
use crate::store::{Entry, Store};
use serde_json::Value;

#[derive(Debug, PartialEq)]
pub enum LiveState {
    SignedOut,
    /// `synced` is false when the live login could not be tied to this entry
    /// with certainty, so its tokens were not copied back.
    Stored {
        name: String,
        synced: bool,
    },
    Unstored {
        email: Option<String>,
    },
    /// A login remuda cannot store, such as an API key.
    Foreign {
        what: String,
    },
    /// The CLI's files could not be read, so which credential is active is
    /// unknown.
    Unreadable {
        error: String,
    },
}

impl LiveState {
    pub fn active_name(&self) -> Option<&str> {
        match self {
            LiveState::Stored { name, .. } => Some(name),
            _ => None,
        }
    }
}

/// Re-identifies each credential whose sidecar was written for other tokens (a
/// save interrupted between its two renames) and rewrites the sidecar for the
/// tokens actually there. One that cannot be identified yet stays unverified,
/// and nothing refreshes, switches to or matches it.
pub fn heal(store: &Store, p: &dyn Provider, live: Option<&Value>) -> Result<()> {
    store.rekey(p.id())?;
    let live_refresh = live.and_then(|l| p.refresh_token(l));
    for mut entry in store.list(p.id())?.into_iter().filter(|e| !e.verified) {
        let identified = match p.identify(&entry.creds) {
            Ok(id) => Ok(id),
            // Its tokens are the CLI's own: rotating them would sign the CLI
            // out, so it waits until they can be identified as they are.
            Err(err) if live_refresh.is_some() && p.refresh_token(&entry.creds) == live_refresh => {
                Err(err)
            }
            // An expired access token cannot be identified, so it is refreshed
            // and the new one asked instead. The old refresh token is spent
            // either way, so the result is saved whoever it belongs to.
            // A refresh that names nobody, asked about by an identify that
            // still fails, proves nothing: the new tokens are set aside rather
            // than filed under the account the sidecar only claims.
            Err(_) => match p.refresh(&mut entry.creds) {
                Ok(answered) => match (p.identify(&entry.creds), answered) {
                    (Ok(id), _) => Ok(id),
                    (Err(_), Some(account_id)) => Ok(Identity {
                        account_id,
                        email: String::new(),
                        oauth_account: None,
                    }),
                    (Err(err), None) => {
                        let kept = store.set_aside(p.id(), &entry.meta.account_id, &entry.creds)?;
                        Err(err.context(format!(
                            "its tokens were refreshed and are kept in {}",
                            kept.display()
                        )))
                    }
                },
                Err(err) => Err(err),
            },
        };
        match identified {
            Ok(id) => {
                if id.account_id != entry.meta.account_id {
                    eprintln!(
                        "note: {} held another account's tokens than its sidecar said; it now says {}",
                        entry.qualified(),
                        if id.email.is_empty() {
                            &id.account_id
                        } else {
                            &id.email
                        }
                    );
                    entry.meta.email = String::new();
                    entry.meta.oauth_account = None;
                }
                entry.meta.account_id = id.account_id;
                if !id.email.is_empty() {
                    entry.meta.email = id.email;
                }
                if let Some(fresh) = id.oauth_account {
                    entry.meta.oauth_account =
                        Some(profile_over(entry.meta.oauth_account.take(), fresh));
                }
                entry.verified = true;
                store.save(&entry)?;
            }
            Err(err) => eprintln!(
                "warning: {} does not match its sidecar and cannot be identified yet: {err:#}",
                entry.qualified()
            ),
        }
    }
    Ok(())
}

/// The account block a profile describes, laid over the one already kept for
/// the same account: a profile says less than the CLI's own copy (Claude
/// Code's `userRateLimitTier`, which tells a premium Team seat apart), and
/// what it does not say is kept.
fn profile_over(kept: Option<Value>, fresh: Value) -> Value {
    match (kept, fresh) {
        (Some(Value::Object(mut kept)), Value::Object(fresh)) => {
            kept.extend(fresh);
            Value::Object(kept)
        }
        (_, fresh) => fresh,
    }
}

/// A login put to use with less than this left is refreshed first.
pub const REFRESH_BEFORE_MS: i64 = 5 * 60 * 1000;

/// Copies the live login back into the entry it belongs to. A CLI rotates the
/// refresh token of the account it is signed into, which leaves the stored
/// copy dead unless it is brought forward before anything else reads it.
/// Finishes the provider's `remuda run` sessions whose processes all ended
/// first, so nothing acts on a login whose newest tokens are still in one.
pub fn sync_live(store: &Store, p: &dyn Provider) -> Result<LiveState> {
    Ok(sync_live_read(store, p)?.0)
}

pub(crate) fn sync_live_read(
    store: &Store,
    p: &dyn Provider,
) -> Result<(LiveState, Option<Value>)> {
    crate::session::recover(store, &[p]);
    let live = p.live()?;
    let state = sync_live_files(store, p, live.clone())?;
    crate::attribution::noticed(store, p, &state);
    Ok((state, live))
}

fn install_marker(store: &Store, entry: &Entry) -> Result<(std::path::PathBuf, Option<String>)> {
    use std::io::Read;
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt};

    let seat = crate::store::digest(&entry.meta.account_id);
    let path = store.root().join(format!(".codex-install-{seat}"));
    let file = match std::fs::File::options()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(&path)
    {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok((path, None)),
        result => result?,
    };
    let m = file.metadata()?;
    if !m.is_file() || m.nlink() != 1 || m.mode() & 0o7177 != 0 || !matches!(m.len(), 64 | 129) {
        bail!("invalid Codex installation marker");
    }
    let mut marker = String::new();
    file.take(130).read_to_string(&mut marker)?;
    if marker.len() as u64 != m.len()
        || !marker.split('\n').all(|digest| {
            digest.len() == 64
                && digest
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        })
    {
        bail!("invalid Codex installation marker");
    }
    Ok((path, Some(marker)))
}

fn rotation_digest(outgoing: &Value, replacement: &Value) -> Result<String> {
    Ok(crate::store::digest(&serde_json::to_string(&(
        outgoing,
        replacement,
    ))?))
}

pub(crate) fn mark_rotation(
    store: &Store,
    entry: &Entry,
    outgoing: &Value,
) -> Result<std::path::PathBuf> {
    let (marker, previous) = install_marker(store, entry)?;
    let mut digest = rotation_digest(outgoing, &entry.creds)?;
    if let Some(previous) = previous
        && let Some(stored) = store.get(&entry.provider, &entry.name)?
        && stored.meta.account_id == entry.meta.account_id
        && stored.creds != entry.creds
    {
        let pending = rotation_digest(outgoing, &stored.creds)?;
        if previous.lines().any(|d| d == pending) {
            digest.push('\n');
            digest.push_str(&pending);
        }
    }
    crate::fsx::write_private(&marker, &digest)?;
    std::fs::File::open(store.root())?.sync_all()?;
    Ok(marker)
}

enum PendingRotation {
    Install,
    Save(std::path::PathBuf),
}

fn pending_rotation(store: &Store, entry: &Entry, live: &Value) -> Result<Option<PendingRotation>> {
    if entry.provider != "codex" || entry.creds == *live {
        return Ok(None);
    }
    let (path, Some(marker)) = install_marker(store, entry)? else {
        return Ok(None);
    };
    let install = rotation_digest(live, &entry.creds)?;
    let save = rotation_digest(&entry.creds, live)?;
    if marker.lines().any(|d| d == install) {
        Ok(Some(PendingRotation::Install))
    } else if marker.lines().any(|d| d == save) {
        Ok(Some(PendingRotation::Save(path)))
    } else {
        Ok(None)
    }
}

fn sync_live_files(store: &Store, p: &dyn Provider, live: Option<Value>) -> Result<LiveState> {
    heal(store, p, live.as_ref())?;
    let Some(creds) = live else {
        return Ok(match p.foreign_login()? {
            Some(what) => LiveState::Foreign { what },
            None => LiveState::SignedOut,
        });
    };
    let identity = p.live_identity(&creds)?;
    let all = store.list(p.id())?;

    let refresh = p.refresh_token(&creds);
    let access = p.access_token(&creds);
    let by_token = all.iter().find(|e| {
        (refresh.is_some() && p.refresh_token(&e.creds) == refresh)
            || (access.is_some() && p.access_token(&e.creds) == access)
    });
    // The live login is this one's tokens, but whose they are is not settled:
    // it is neither refreshed nor overwritten, and a switch asks for --discard.
    if let Some(e) = by_token.filter(|e| !e.verified) {
        return Ok(LiveState::Stored {
            name: e.name.clone(),
            synced: false,
        });
    }
    let entries: Vec<&Entry> = all.iter().filter(|e| e.verified).collect();
    let found = match by_token {
        Some(e) => e,
        None if entries.is_empty() => {
            return Ok(LiveState::Unstored {
                email: identity.map(|id| id.email),
            });
        }
        None => match p.identify(&creds) {
            Ok(confirmed) => {
                match entries
                    .iter()
                    .find(|e| e.meta.account_id == confirmed.account_id)
                {
                    Some(e) => e,
                    None => {
                        return Ok(LiveState::Unstored {
                            email: Some(confirmed.email),
                        });
                    }
                }
            }
            // Nothing offline says whose login this is either, so it may be
            // any stored one: calling it unstored would let a refresh spend
            // the CLI's own tokens and a removal drop the active credential.
            Err(err) if identity.is_none() => {
                bail!(
                    "could not tell which stored {} login is live: {err:#}",
                    p.name()
                );
            }
            Err(err) => {
                let by_account = identity
                    .as_ref()
                    .and_then(|id| entries.iter().find(|e| e.meta.account_id == id.account_id));
                return Ok(match by_account {
                    Some(e) => {
                        eprintln!(
                            "warning: could not confirm the live login is {}: {err:#}",
                            e.qualified()
                        );
                        LiveState::Stored {
                            name: e.name.clone(),
                            synced: false,
                        }
                    }
                    None => LiveState::Unstored {
                        email: identity.map(|id| id.email),
                    },
                });
            }
        },
    };
    let mut entry = found.clone();
    let mut changed = false;
    let older = matches!(
        (p.expires_at(&creds), p.expires_at(&entry.creds)),
        (Some(live), Some(stored)) if live < stored
    );
    let pending = pending_rotation(store, &entry, &creds)?;
    let keep_stored = match &pending {
        Some(PendingRotation::Install) => true,
        Some(PendingRotation::Save(_)) => false,
        None => older,
    };
    if keep_stored {
        eprintln!(
            "warning: {} is newer in the store than in {}; keeping the store's copy",
            entry.qualified(),
            p.name()
        );
    } else {
        let creds = p.synced(&entry.creds, creds);
        if entry.creds != creds {
            entry.creds = creds;
            changed = true;
        }
    }
    if let Some(id) = identity.filter(|id| id.account_id == entry.meta.account_id) {
        if id.oauth_account.is_some() && entry.meta.oauth_account != id.oauth_account {
            entry.meta.oauth_account = id.oauth_account;
            changed = true;
        }
        if !id.email.is_empty() && entry.meta.email != id.email {
            entry.meta.email = id.email;
            changed = true;
        }
    }
    if changed {
        store.save(&entry)?;
        if let Some(PendingRotation::Save(marker)) = pending {
            let _ = std::fs::remove_file(marker);
        }
    }
    Ok(LiveState::Stored {
        name: entry.name,
        synced: true,
    })
}

pub fn expires_in_ms(p: &dyn Provider, entry: &Entry) -> Option<i64> {
    p.expires_at(&entry.creds).map(|at| at - now_ms())
}

/// Leaves `entry` unusable on error; only save it on success. Tokens that
/// turn out to belong to another account are already rotated by then, so they
/// are kept aside rather than dropped.
/// [`refresh_entry`], then the save, logged either way.
pub fn refresh_saved(store: &Store, p: &dyn Provider, entry: &mut Entry) -> Result<()> {
    let done = refresh_entry(store, p, entry).and_then(|()| store.save(entry));
    note_refresh(store, entry, &done);
    done
}

/// A token endpoint that names the account but not the organization answers
/// for every login of that account; the profile asked next tells them apart.
fn answers_for(answered: &str, stored: &str) -> bool {
    answered == stored
        || stored
            .strip_prefix(answered)
            .is_some_and(|rest| rest.starts_with("__"))
}

fn rejection(store: &Store, entry: &Entry) -> std::path::PathBuf {
    let seat = crate::store::digest(&entry.meta.account_id);
    store
        .root()
        .join(format!(".rejected-{}-{seat}.json", entry.provider))
}

fn generation(p: &dyn Provider, entry: &Entry) -> Option<String> {
    let token = p.refresh_token(&entry.creds)?;
    Some(format!(
        "{}-{}",
        entry.meta.captured_at,
        crate::store::digest(token)
    ))
}

pub fn needs_sign_in(store: &Store, p: &dyn Provider, entry: &Entry, now: i64) -> bool {
    p.refresh_expires_at(&entry.creds)
        .is_some_and(|at| at <= now)
        || generation(p, entry).is_some_and(|current| {
            crate::fsx::read_record::<String>(&rejection(store, entry)).as_ref() == Some(&current)
        })
}

pub fn refresh_entry(store: &Store, p: &dyn Provider, entry: &mut Entry) -> Result<()> {
    let marker = rejection(store, entry);
    let answered = p.refresh(&mut entry.creds).inspect_err(|error| {
        if error.is::<crate::oauth::Rejected>()
            && let Some(current) = generation(p, entry)
        {
            crate::fsx::write_record(&marker, &current, "refresh refusal");
        }
    })?;
    if let Some(account) = answered
        && !answers_for(&account, &entry.meta.account_id)
    {
        let kept = store.set_aside(p.id(), &account, &entry.creds)?;
        bail!(
            "the token endpoint answered for account {account}, not {}; its new tokens are in {}",
            entry.meta.account_id,
            kept.display()
        );
    }
    match p.replan(&mut entry.creds) {
        Ok(Some(id)) if id.account_id != entry.meta.account_id => {
            let kept = store.set_aside(p.id(), &id.account_id, &entry.creds)?;
            bail!(
                "the refreshed tokens belong to account {}, not {}; they are in {}",
                id.account_id,
                entry.meta.account_id,
                kept.display()
            );
        }
        Ok(Some(id)) => {
            if let Some(fresh) = id.oauth_account {
                entry.meta.oauth_account =
                    Some(profile_over(entry.meta.oauth_account.take(), fresh));
            }
        }
        Ok(None) => {}
        Err(e) => eprintln!(
            "warning: {} is refreshed, but its plan could not be read again: {e:#}",
            entry.qualified()
        ),
    }
    let _ = std::fs::remove_file(marker);
    Ok(())
}

/// How long the access token has been expired, if it has.
pub fn expired_for_ms(p: &dyn Provider, entry: &Entry) -> Option<i64> {
    creds_expired_for_ms(p, &entry.creds)
}

fn creds_expired_for_ms(p: &dyn Provider, creds: &Value) -> Option<i64> {
    p.expires_at(creds)
        .map(|at| now_ms() - at)
        .filter(|ms| *ms >= 0)
}

fn note_refresh(store: &Store, entry: &Entry, done: &Result<()>) {
    let event = match done {
        Ok(()) => Event::new(Kind::Refresh, true, "refreshed"),
        Err(e) => Event::new(Kind::Refresh, false, format!("{e:#}")),
    }
    .about(&entry.provider, Some(&entry.name));
    match done {
        Ok(()) => logbook::note(store, event),
        Err(_) => logbook::note_once(store, event),
    }
}

/// Renews the login `name` the CLI is on, once its access token has been
/// expired for `after_ms`: a CLI in use renews its own well before then, so
/// nothing else is likely to be spending that refresh token. The new tokens
/// go to the store and then into the CLI's files, over the login read under
/// the lock. A store holding newer tokens than the CLI's expired login, left
/// by a write that failed, is installed without refreshing again. Waits out a
/// CLI that keeps its login in memory ([`Provider::sessions`]) and a
/// `remuda run` session on the login, which holds a copy. False when
/// there was nothing to do.
pub fn refresh_active(store: &Store, p: &dyn Provider, name: &str, after_ms: i64) -> Result<bool> {
    refresh_active_with_recovery(store, p, name, after_ms, |_, _, _| Ok(None))
}

/// Restores a reservation when the login or session state changed before use.
pub type CancelRecovery = Box<dyn FnOnce() -> Result<()>>;

/// Like [`refresh_active`], with a decision under both locks for a verified,
/// unexpired Codex login. The caller holds the store lock. The callback sees
/// the live access token and whether a saved rotation only needs installation.
/// Return a cancellation action to proceed, or None to skip recovery.
pub fn refresh_active_with_recovery(
    store: &Store,
    p: &dyn Provider,
    name: &str,
    after_ms: i64,
    recover: impl FnOnce(&Entry, &str, bool) -> Result<Option<CancelRecovery>>,
) -> Result<bool> {
    let _live = p.lock_live()?;
    let (live, outgoing) = sync_live_read(store, p)?;
    let confirmed = matches!(&live, LiveState::Stored { name: n, synced: true } if n == name);
    let Some(outgoing) = outgoing.filter(|_| confirmed) else {
        return Ok(false);
    };
    let early = match creds_expired_for_ms(p, &outgoing) {
        Some(ms) if ms >= after_ms => false,
        None if p.id() == "codex" && p.expires_at(&outgoing).is_some() => true,
        _ => return Ok(false),
    };
    let busy = || {
        crate::session::in_use(store, p.id(), name) || crate::process::sessions_open(p).is_some()
    };
    if busy() {
        return Ok(false);
    }
    let entry = store
        .get(p.id(), name)?
        .with_context(|| format!("no credential named {}/{name}", p.id()))?;
    if !entry.verified {
        return Ok(false);
    }
    let pending = if early {
        let Some(access) = p.access_token(&outgoing) else {
            return Ok(false);
        };
        let pending = p.access_token(&entry.creds) != Some(access)
            || p.refresh_token(&entry.creds) != p.refresh_token(&outgoing);
        if entry.confirm_identity(p, &outgoing).is_err()
            || (pending && entry.confirm_identity(p, &entry.creds).is_err())
            || p.refresh_token(&entry.creds).is_none()
        {
            return Ok(false);
        }
        let Some(cancel) = recover(&entry, access, pending)? else {
            return Ok(false);
        };
        if let Err(e) = install_marker(store, &entry) {
            cancel()?;
            return Err(e);
        }
        let current = p.live();
        if !matches!(&current, Ok(Some(live)) if live == &outgoing) || busy() {
            cancel()?;
            current?;
            return Ok(false);
        }
        pending
    } else {
        p.refresh_token(&entry.creds) != p.refresh_token(&outgoing)
            && expired_for_ms(p, &entry).is_none()
    };
    renew_active(store, p, entry, outgoing, pending, early)
}

fn recover_codex(store: &Store, p: &dyn Provider, entry: &mut Entry) -> Result<()> {
    refresh_entry(store, p, entry).map_err(|_| {
        anyhow::anyhow!("Codex recovery failed, sign this credential in again if needed")
    })?;
    if entry.confirm_identity(p, &entry.creds).is_err() {
        let kept = store.set_aside(p.id(), &entry.meta.account_id, &entry.creds)?;
        bail!(
            "cannot verify the renewed Codex login, its tokens are in {}",
            kept.display()
        );
    }
    Ok(())
}

fn renew_active(
    store: &Store,
    p: &dyn Provider,
    mut entry: Entry,
    outgoing: Value,
    pending: bool,
    early: bool,
) -> Result<bool> {
    let saved = if pending {
        Ok(())
    } else {
        let rotated = if early {
            recover_codex(store, p, &mut entry)
        } else {
            refresh_entry(store, p, &mut entry)
        };
        if rotated.is_err() {
            note_refresh(store, &entry, &rotated);
        }
        rotated?;
        if early
            && p.expires_at(&entry.creds) <= p.expires_at(&outgoing)
            && mark_rotation(store, &entry, &outgoing).is_err()
        {
            eprintln!("warning: could not record the pending Codex rotation");
        }
        let saved = store.save(&entry);
        note_refresh(store, &entry, &saved);
        saved
    };
    let installed = match p.install(&entry, Some(&outgoing)) {
        Err(e) if e.is::<crate::fsx::Changed>() => Err(anyhow::anyhow!(
            "{} changed its login while remuda renewed it",
            p.name()
        )),
        result => result,
    };
    if early
        && saved.is_ok()
        && installed.is_ok()
        && let Ok((marker, Some(_))) = install_marker(store, &entry)
    {
        let _ = std::fs::remove_file(marker);
    }
    match (saved, installed) {
        (Ok(()), Ok(())) => Ok(true),
        (Ok(()), Err(e)) if early && !pending => {
            let kept = store.set_aside(p.id(), &entry.meta.account_id, &entry.creds)?;
            Err(e.context(format!(
                "the new tokens are in the store and in {}",
                kept.display()
            )))
        }
        (Ok(()), Err(e)) => Err(e.context(format!(
            "the new tokens are in the store, and go into {} on the next refresh",
            p.name()
        ))),
        (Err(e), Ok(())) if early => {
            let kept = store
                .set_aside(p.id(), &entry.meta.account_id, &entry.creds)
                .context(
                    "the new tokens are in Codex's files but could not be saved or set aside",
                )?;
            Err(e.context(format!(
                "the new tokens are in Codex's files and in {}",
                kept.display()
            )))
        }
        (Err(e), Ok(())) => Err(e.context(format!(
            "the new tokens are in {}'s files, and come back to the store on its next sync",
            p.name()
        ))),
        (Err(e), Err(_)) => {
            let kept = store.set_aside(p.id(), &entry.meta.account_id, &entry.creds)?;
            Err(e.context(format!("the new tokens are in {}", kept.display())))
        }
    }
}

/// Takes the live login out of the CLI's files once it is safe in the store,
/// so every login is remuda's to refresh and sign in again.
pub fn sign_out(store: &Store, p: &dyn Provider, discard: bool, by: By) -> Result<String> {
    let already = || Ok(format!("{} is already signed out", p.name()));
    let live = sync_live(store, p)?;
    if live == LiveState::SignedOut {
        return already();
    }
    signed_in_as(p, &live)?;
    refuse_to_replace(p, live, discard)?;
    let _live = p.lock_live()?;
    let mut attempts = 0;
    let was = loop {
        let (live, outgoing) = sync_live_read(store, p)?;
        let was = signed_in_as(p, &live)?;
        let Some(outgoing) = outgoing else {
            return already();
        };
        refuse_to_replace(p, live, discard)?;
        match p.sign_out(&outgoing) {
            Err(e) if e.is::<crate::fsx::Changed>() && attempts < 3 => attempts += 1,
            result => {
                result?;
                break was;
            }
        }
    };
    crate::switches::switched(store, p.id(), now_ms());
    let left = sync_live(store, p).unwrap_or(LiveState::SignedOut);
    crate::attribution::noticed(store, p, &left);
    let mut message = match &was {
        Some(name) => format!("signed {} out of {name}", p.name()),
        None => format!("signed {} out, dropping its login", p.name()),
    };
    if let Some(name) = left.active_name() {
        message.push_str(&format!("; it goes on with {name}, which it also held"));
    }
    logbook::note(
        store,
        Event::new(Kind::Switch, true, &message)
            .about(p.id(), was.as_deref())
            .by(by),
    );
    Ok(message)
}

fn signed_in_as(p: &dyn Provider, live: &LiveState) -> Result<Option<String>> {
    match live {
        LiveState::Foreign { what } => {
            bail!(
                "{} is signed in with {what}, which remuda does not sign out",
                p.name()
            )
        }
        LiveState::Unreadable { error } => bail!("could not read {}'s login: {error}", p.name()),
        LiveState::Stored { name, .. } => Ok(Some(name.clone())),
        LiveState::SignedOut | LiveState::Unstored { .. } => Ok(None),
    }
}

fn refuse_to_replace(p: &dyn Provider, live: LiveState, discard: bool) -> Result<()> {
    match live {
        LiveState::Stored {
            synced: false,
            name: current,
        } if !discard => {
            bail!(
                "the live {} login looks like {current} but could not be confirmed, so replacing it could lose its newest tokens; retry online or pass --discard",
                p.name()
            );
        }
        LiveState::Foreign { what } if !discard => {
            bail!(
                "{} is signed in with {what}, which remuda cannot store; pass --discard to replace it",
                p.name()
            );
        }
        LiveState::Unstored { email } if !discard => {
            let who = email.map(|e| format!(" ({e})")).unwrap_or_default();
            bail!(
                "the live {} login{who} is not in the store: `remuda import` it first, or pass --discard to drop it",
                p.name()
            );
        }
        _ => Ok(()),
    }
}

fn guards_live(discard: bool, live: &LiveState) -> bool {
    !discard || matches!(live, LiveState::Stored { synced: true, .. })
}

/// Switch the active login while holding the store lock. Pass false for
/// discard to protect an unsaved live login. Returns a human-readable status.
pub fn switch(store: &Store, p: &dyn Provider, name: &str, discard: bool) -> Result<String> {
    switch_by(store, p, name, discard, By::Cli)
}

pub fn switch_by(
    store: &Store,
    p: &dyn Provider,
    name: &str,
    discard: bool,
    by: By,
) -> Result<String> {
    switch_when(store, p, name, discard, by, None, &|| Ok(()))
}

/// [`switch_by`], asking `ready` once the live login is locked, right before
/// the write: auto mode refuses there when a session has started meanwhile.
/// The switch is logged with `why` it was made.
pub fn switch_when(
    store: &Store,
    p: &dyn Provider,
    name: &str,
    discard: bool,
    by: By,
    why: Option<&str>,
    ready: &dyn Fn() -> Result<()>,
) -> Result<String> {
    let mut target = store
        .get(p.id(), name)?
        .with_context(|| format!("no credential named {}/{name}", p.id()))?;
    let live = sync_live(store, p)?;
    let guarded = guards_live(discard, &live);
    if live.active_name() == Some(name) {
        return Ok(format!("{} is already active", target.qualified()));
    }
    refuse_to_replace(p, live, discard)?;
    target = store
        .get(p.id(), name)?
        .with_context(|| format!("no credential named {}/{name}", p.id()))?;
    if !target.verified {
        bail!(
            "{} does not match its sidecar; run `remuda ls` online to identify it first",
            target.qualified()
        );
    }
    if crate::session::in_use(store, p.id(), name) {
        bail!(
            "{} is in a `remuda run` session, whose tokens would then be in two places; end it first",
            target.qualified()
        );
    }
    let refreshed = expires_in_ms(p, &target).is_some_and(|ms| ms < REFRESH_BEFORE_MS);
    if refreshed {
        refresh_saved(store, p, &mut target)?;
    }
    let _live = p.lock_live()?;
    ready()?;
    let mut attempts = 0;
    loop {
        // The CLI may rotate its own login at any moment, so the login being
        // replaced is read again right before, and the write is refused if it
        // moved in between; its new tokens are then synced back first.
        if refreshed || attempts > 0 {
            sync_live(store, p)?;
        }
        let outgoing = if guarded { p.live()? } else { None };
        match p.install(&target, outgoing.as_ref()) {
            Err(e) if e.is::<crate::fsx::Changed>() && attempts < 3 => attempts += 1,
            result => break result?,
        }
    }
    crate::switches::switched(store, p.id(), now_ms());
    crate::attribution::switched(store, p, &target);
    let message = format!(
        "switched {} to {} ({})",
        p.name(),
        target.name,
        target.meta.email
    );
    let logged = match why {
        Some(why) => format!("{message}: {why}"),
        None => message.clone(),
    };
    logbook::note(
        store,
        Event::new(Kind::Switch, true, logged)
            .about(p.id(), Some(name))
            .by(by),
    );
    Ok(message)
}

#[cfg(any(test, feature = "test-support"))]
pub mod testing {
    use serde_json::{Value, json};

    use crate::claude::{Api, Claude, OAUTH_KEY};
    use crate::fsx::{now_ms, write_json};
    use crate::provider::{Identity, Provider};
    use crate::store::{Entry, Store};

    pub const HOUR: i64 = 3_600_000;
    /// A loopback port nothing listens on: bound for the whole run without
    /// listening, so connecting is refused at once and no other test's server
    /// can be given it. macOS drops a connection to such a port instead, and
    /// the client waits out its timeout, so there it is port 1, below any
    /// the system hands out.
    pub static OFFLINE: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        use socket2::{Domain, Socket, Type};
        if cfg!(target_os = "macos") {
            return "http://127.0.0.1:1".into();
        }
        let socket = Socket::new(Domain::IPV4, Type::STREAM, None).unwrap();
        socket
            .bind(&std::net::SocketAddr::from(([127, 0, 0, 1], 0)).into())
            .unwrap();
        let addr = socket.local_addr().unwrap().as_socket().unwrap();
        std::mem::forget(socket);
        format!("http://{addr}")
    });

    pub struct Env {
        pub tmp: tempfile::TempDir,
        pub store: Store,
        pub claude: Claude,
    }

    pub fn env(api_base: &str) -> Env {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::open(&tmp.path().join("store"));
        let claude = Claude::at(tmp.path(), Api::local(api_base));
        Env { tmp, store, claude }
    }

    pub fn oauth(access: &str, refresh: &str, expires_in_ms: i64) -> Value {
        json!({ OAUTH_KEY: {
            "accessToken": access,
            "refreshToken": refresh,
            "expiresAt": now_ms() + expires_in_ms,
            "refreshTokenExpiresAt": now_ms() + 20 * 86_400_000 + HOUR,
            "scopes": ["user:inference", "user:profile"],
            "subscriptionType": "max",
            "rateLimitTier": "default_claude_max_5x",
        }})
    }

    pub fn account(uuid: &str) -> Value {
        json!({"accountUuid": uuid, "emailAddress": format!("{uuid}@example.com"), "organizationUuid": "o-1"})
    }

    /// The id [`profile_body`]'s login of `uuid` is keyed on.
    pub fn id(uuid: &str) -> String {
        format!("{uuid}__o-1")
    }

    pub fn identity(uuid: &str) -> Identity {
        Identity {
            account_id: id(uuid),
            email: format!("{uuid}@example.com"),
            oauth_account: Some(account(uuid)),
        }
    }

    impl Env {
        pub fn stored(&self, name: &str, uuid: &str, expires_in_ms: i64) {
            let creds = oauth(&format!("a-{name}"), &format!("r-{name}"), expires_in_ms);
            self.store
                .save(&Entry::new("claude", name, creds, identity(uuid), 1))
                .unwrap();
        }

        pub fn sign_in(&self, creds: Value, account: Value) {
            let mut file = creds;
            file["mcpOAuth"] = json!({"srv": {"t": 1}});
            write_json(&self.tmp.path().join(".credentials.json"), &file).unwrap();
            write_json(
                &self.tmp.path().join(".claude.json"),
                &json!({"numStartups": 7, "oauthAccount": account}),
            )
            .unwrap();
        }

        pub fn live_refresh_token(&self) -> Option<String> {
            let live = self.claude.live().unwrap()?;
            self.claude.refresh_token(&live).map(str::to_owned)
        }

        pub fn stored_refresh_token(&self, name: &str) -> Option<String> {
            let entry = self.store.get("claude", name).unwrap()?;
            self.claude.refresh_token(&entry.creds).map(str::to_owned)
        }
    }

    pub fn profile_body(uuid: &str) -> String {
        json!({
            "account": {"uuid": uuid, "email": format!("{uuid}@example.com"), "full_name": "Someone", "created_at": "2025-01-01"},
            "organization": {"uuid": "o-1", "organization_type": "claude_pro", "rate_limit_tier": "default_claude_pro"}
        })
        .to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::testing::*;
    use super::*;
    use crate::claude::OAUTH_KEY;
    use crate::fsx::{read_json, write_json};
    use serde_json::json;

    #[test]
    fn offline_keeps_its_port_for_the_whole_run() {
        let addr: std::net::SocketAddr = OFFLINE.trim_start_matches("http://").parse().unwrap();
        if cfg!(target_os = "macos") {
            assert!(addr.port() < 1024, "the system may hand out {addr}");
        } else {
            assert!(std::net::TcpListener::bind(addr).is_err());
        }
    }

    #[test]
    fn offline_refuses_a_connection_without_waiting() {
        let addr = OFFLINE.trim_start_matches("http://").parse().unwrap();
        let err = std::net::TcpStream::connect_timeout(&addr, std::time::Duration::from_secs(5))
            .unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::ConnectionRefused);
    }

    fn confirming(uuid: &str) -> mockito::ServerGuard {
        let mut server = mockito::Server::new();
        server
            .mock("GET", "/api/oauth/profile")
            .with_body(profile_body(uuid))
            .create();
        server
    }

    #[test]
    fn a_rotated_live_token_is_copied_back_once_the_account_is_confirmed() {
        let server = confirming("u-work");
        let e = env(&server.url());
        e.stored("work", "u-work", HOUR);
        e.sign_in(oauth("a2", "r2", HOUR), account("u-work"));

        let state = sync_live(&e.store, &e.claude).unwrap();

        assert_eq!(
            state,
            LiveState::Stored {
                name: "work".into(),
                synced: true
            }
        );
        assert_eq!(e.stored_refresh_token("work").as_deref(), Some("r2"));
    }

    #[test]
    fn an_unconfirmed_account_match_copies_nothing() {
        let e = env(&OFFLINE);
        e.stored("work", "u-work", HOUR);
        e.sign_in(oauth("a2", "r2", HOUR), account("u-work"));

        let state = sync_live(&e.store, &e.claude).unwrap();

        assert_eq!(
            state,
            LiveState::Stored {
                name: "work".into(),
                synced: false
            }
        );
        assert_eq!(e.stored_refresh_token("work").as_deref(), Some("r-work"));
    }

    #[test]
    fn a_stale_account_block_does_not_file_tokens_under_the_wrong_name() {
        let server = confirming("u-other");
        let e = env(&server.url());
        e.stored("work", "u-work", HOUR);
        e.sign_in(oauth("a9", "r9", HOUR), account("u-work"));

        let state = sync_live(&e.store, &e.claude).unwrap();

        assert!(matches!(state, LiveState::Unstored { .. }));
        assert_eq!(e.stored_refresh_token("work").as_deref(), Some("r-work"));
    }

    #[test]
    fn tokens_confirmed_as_another_stored_account_are_filed_there() {
        let server = confirming("u-a");
        let e = env(&server.url());
        e.stored("a", "u-a", HOUR);
        e.stored("b", "u-b", HOUR);
        e.sign_in(oauth("a2", "r2", 2 * HOUR), account("u-b"));

        let state = sync_live(&e.store, &e.claude).unwrap();

        assert_eq!(
            state,
            LiveState::Stored {
                name: "a".into(),
                synced: true
            }
        );
        assert_eq!(e.stored_refresh_token("a").as_deref(), Some("r2"));
        assert_eq!(e.stored_refresh_token("b").as_deref(), Some("r-b"));
    }

    #[test]
    fn an_older_live_copy_never_overwrites_a_newer_stored_one() {
        let server = confirming("u-work");
        let e = env(&server.url());
        e.stored("work", "u-work", 8 * HOUR);
        e.sign_in(oauth("a-old", "r-old", HOUR), account("u-work"));

        let state = sync_live(&e.store, &e.claude).unwrap();

        assert!(matches!(state, LiveState::Stored { synced: true, .. }));
        assert_eq!(e.stored_refresh_token("work").as_deref(), Some("r-work"));
    }

    fn tear(e: &Env, name: &str, access: &str) {
        let path = e.store.root().join(format!("claude/{name}.json"));
        crate::fsx::write_json(&path, &oauth(access, &format!("r-{access}"), HOUR)).unwrap();
    }

    #[test]
    fn a_torn_credential_is_relabelled_for_the_account_it_holds() {
        let server = confirming("u-real");
        let e = env(&server.url());
        e.stored("work", "u-work", HOUR);
        tear(&e, "work", "a-real");

        heal(&e.store, &e.claude, None).unwrap();

        let work = e.store.get("claude", "work").unwrap().unwrap();
        assert!(work.verified);
        assert_eq!(work.meta.account_id, super::testing::id("u-real"));
        assert_eq!(work.meta.email, "u-real@example.com");
    }

    #[test]
    fn a_healed_credential_keeps_what_its_profile_does_not_say() {
        let server = confirming("u-work");
        let e = env(&server.url());
        e.stored("work", "u-work", HOUR);
        let mut work = e.store.get("claude", "work").unwrap().unwrap();
        work.meta.oauth_account = Some(json!({
            "accountUuid": "u-work",
            "seatTier": "team_tier_1",
            "userRateLimitTier": "default_claude_max_5x",
        }));
        e.store.save(&work).unwrap();
        tear(&e, "work", "a-torn");

        heal(&e.store, &e.claude, None).unwrap();

        let account = e
            .store
            .get("claude", "work")
            .unwrap()
            .unwrap()
            .meta
            .oauth_account
            .unwrap();
        assert_eq!(account["userRateLimitTier"], "default_claude_max_5x");
        assert_eq!(account["seatTier"], Value::Null, "the profile's word wins");
        assert_eq!(account["fullName"], "Someone");
    }

    #[test]
    fn a_torn_credential_relabelled_for_another_account_keeps_nothing_of_it() {
        let server = confirming("u-real");
        let e = env(&server.url());
        e.stored("work", "u-work", HOUR);
        let mut work = e.store.get("claude", "work").unwrap().unwrap();
        work.meta.oauth_account =
            Some(json!({"accountUuid": "u-work", "userRateLimitTier": "default_claude_max_5x"}));
        e.store.save(&work).unwrap();
        tear(&e, "work", "a-real");

        heal(&e.store, &e.claude, None).unwrap();

        let account = e
            .store
            .get("claude", "work")
            .unwrap()
            .unwrap()
            .meta
            .oauth_account
            .unwrap();
        assert_eq!(account["accountUuid"], "u-real");
        assert!(account.get("userRateLimitTier").is_none());
    }

    #[test]
    fn an_unidentified_torn_credential_is_not_switched_to() {
        let e = env(&OFFLINE);
        e.stored("work", "u-work", -HOUR);
        tear(&e, "work", "a-torn");

        let err = switch(&e.store, &e.claude, "work", true).unwrap_err();
        assert!(
            err.to_string().contains("does not match its sidecar"),
            "{err}"
        );
        assert!(e.claude.live().unwrap().is_none());
    }

    #[test]
    fn a_torn_credential_is_healed_even_while_the_cli_is_signed_out() {
        let server = confirming("u-work");
        let e = env(&server.url());
        e.stored("work", "u-work", HOUR);
        tear(&e, "work", "a-torn");

        assert_eq!(
            sync_live(&e.store, &e.claude).unwrap(),
            LiveState::SignedOut
        );

        assert!(e.store.get("claude", "work").unwrap().unwrap().verified);
    }

    #[test]
    fn an_expired_torn_credential_is_refreshed_to_be_identified() {
        let mut server = mockito::Server::new();
        server
            .mock("GET", "/api/oauth/profile")
            .match_header("authorization", "Bearer a-torn")
            .with_status(401)
            .create();
        server
            .mock("POST", "/v1/oauth/token")
            .with_body(
                json!({"access_token": "a-new", "refresh_token": "r-new", "expires_in": 28800,
                       "account": {"uuid": "u-other"}})
                .to_string(),
            )
            .expect(1)
            .create();
        server
            .mock("GET", "/api/oauth/profile")
            .match_header("authorization", "Bearer a-new")
            .with_body(profile_body("u-other"))
            .create();
        let e = env(&server.url());
        e.stored("work", "u-work", HOUR);
        tear(&e, "work", "a-torn");

        heal(&e.store, &e.claude, None).unwrap();

        let work = e.store.get("claude", "work").unwrap().unwrap();
        assert!(work.verified);
        assert_eq!(work.meta.account_id, super::testing::id("u-other"));
        assert_eq!(work.meta.email, "u-other@example.com");
        assert_eq!(e.stored_refresh_token("work").as_deref(), Some("r-new"));
    }

    #[test]
    fn a_torn_credential_holding_the_live_login_is_kept_and_never_rotated() {
        let e = env(&OFFLINE);
        e.stored("work", "u-work", HOUR);
        e.stored("perso", "u-perso", HOUR);
        tear(&e, "work", "a-live");
        let torn = e.store.get("claude", "work").unwrap().unwrap();
        e.sign_in(torn.creds, account("u-work"));

        let state = sync_live(&e.store, &e.claude).unwrap();

        assert_eq!(
            state,
            LiveState::Stored {
                name: "work".into(),
                synced: false
            }
        );
        let err = switch(&e.store, &e.claude, "perso", false).unwrap_err();
        assert!(err.to_string().contains("could not be confirmed"), "{err}");
        assert_eq!(e.live_refresh_token().as_deref(), Some("r-a-live"));
    }

    #[test]
    fn a_changed_profile_travels_back_with_the_tokens() {
        let e = env(&OFFLINE);
        e.stored("work", "u-work", HOUR);
        let mut renamed = account("u-work");
        renamed["displayName"] = json!("New name");
        let stored = e.store.get("claude", "work").unwrap().unwrap();
        e.sign_in(stored.creds, renamed);

        sync_live(&e.store, &e.claude).unwrap();

        let stored = e.store.get("claude", "work").unwrap().unwrap();
        assert_eq!(
            stored.meta.oauth_account.unwrap()["displayName"],
            "New name"
        );
    }

    #[test]
    fn switching_swaps_the_login_and_the_account_and_keeps_everything_else() {
        let e = env(&OFFLINE);
        e.stored("work", "u-work", HOUR);
        e.stored("perso", "u-perso", HOUR);
        let work = e.store.get("claude", "work").unwrap().unwrap();
        e.sign_in(work.creds, account("u-work"));

        let said = switch(&e.store, &e.claude, "perso", false).unwrap();

        assert_eq!(said, "switched Claude Code to perso (u-perso@example.com)");
        assert!(crate::switches::switches(&e.store)["claude"] > now_ms() - 60_000);
        let creds = read_json(&e.tmp.path().join(".credentials.json"))
            .unwrap()
            .unwrap();
        assert_eq!(creds[OAUTH_KEY]["refreshToken"], "r-perso");
        assert_eq!(creds["mcpOAuth"]["srv"]["t"], 1);
        let config = read_json(&e.tmp.path().join(".claude.json"))
            .unwrap()
            .unwrap();
        assert_eq!(config["oauthAccount"]["accountUuid"], "u-perso");
        assert_eq!(config["numStartups"], 7);
    }

    #[test]
    fn signing_out_syncs_the_login_back_and_takes_only_it_out_of_the_cli() {
        let server = confirming("u-work");
        let e = env(&server.url());
        e.stored("work", "u-work", HOUR);
        e.sign_in(oauth("a2", "r2", 2 * HOUR), account("u-work"));

        let said = sign_out(&e.store, &e.claude, false, By::Cli).unwrap();

        assert_eq!(said, "signed Claude Code out of work");
        assert_eq!(e.stored_refresh_token("work").as_deref(), Some("r2"));
        assert_eq!(e.claude.live().unwrap(), None);
        let creds = read_json(&e.tmp.path().join(".credentials.json"))
            .unwrap()
            .unwrap();
        assert!(creds.get(OAUTH_KEY).is_none());
        assert_eq!(creds["mcpOAuth"]["srv"]["t"], 1);
        let config = read_json(&e.tmp.path().join(".claude.json"))
            .unwrap()
            .unwrap();
        assert!(config.get("oauthAccount").is_none());
        assert_eq!(config["numStartups"], 7);
        assert!(crate::switches::switches(&e.store)["claude"] > now_ms() - 60_000);
        assert_eq!(
            sync_live(&e.store, &e.claude).unwrap(),
            LiveState::SignedOut
        );
    }

    #[test]
    fn a_refresh_during_the_sign_out_is_synced_before_its_tokens_leave_the_cli() {
        let mut server = mockito::Server::new();
        let e = env(&server.url());
        let path = e.tmp.path().join(".credentials.json");
        let refreshed = std::sync::atomic::AtomicBool::new(false);
        server
            .mock("GET", "/api/oauth/profile")
            .with_body_from_request(move |_| {
                if !refreshed.swap(true, std::sync::atomic::Ordering::SeqCst) {
                    let mut file = oauth("a3", "r3", 3 * HOUR);
                    file["mcpOAuth"] = json!({"srv": {"t": 1}});
                    write_json(&path, &file).unwrap();
                }
                profile_body("u-work").into_bytes()
            })
            .create();
        e.stored("work", "u-work", HOUR);
        e.sign_in(oauth("a2", "r2", 2 * HOUR), account("u-work"));

        sign_out(&e.store, &e.claude, false, By::Cli).unwrap();

        assert_eq!(e.claude.live().unwrap(), None);
        assert_eq!(e.stored_refresh_token("work").as_deref(), Some("r3"));
    }

    #[test]
    fn a_login_gone_before_the_lock_is_already_signed_out() {
        let mut server = mockito::Server::new();
        let e = env(&server.url());
        let path = e.tmp.path().join(".credentials.json");
        server
            .mock("GET", "/api/oauth/profile")
            .with_body_from_request(move |_| {
                let _ = std::fs::remove_file(&path);
                profile_body("u-work").into_bytes()
            })
            .create();
        e.stored("work", "u-work", HOUR);
        e.sign_in(oauth("a2", "r2", 2 * HOUR), account("u-work"));

        let said = sign_out(&e.store, &e.claude, false, By::Cli).unwrap();

        assert_eq!(said, "Claude Code is already signed out");
        assert_eq!(e.stored_refresh_token("work").as_deref(), Some("r2"));
        assert!(!crate::switches::switches(&e.store).contains_key("claude"));
    }

    #[test]
    fn signing_out_a_login_nobody_stored_needs_discard() {
        let server = confirming("u-other");
        let e = env(&server.url());
        e.stored("work", "u-work", HOUR);
        e.sign_in(oauth("a9", "r9", HOUR), account("u-other"));

        let err = sign_out(&e.store, &e.claude, false, By::Cli).unwrap_err();
        assert!(err.to_string().contains("--discard"), "{err}");
        assert_eq!(e.live_refresh_token().as_deref(), Some("r9"));

        let said = sign_out(&e.store, &e.claude, true, By::Cli).unwrap();
        assert_eq!(said, "signed Claude Code out, dropping its login");
        assert_eq!(e.claude.live().unwrap(), None);
        assert_eq!(e.stored_refresh_token("work").as_deref(), Some("r-work"));
    }

    #[test]
    fn signing_out_a_signed_out_cli_changes_nothing() {
        let e = env(&OFFLINE);
        e.stored("work", "u-work", HOUR);

        let said = sign_out(&e.store, &e.claude, false, By::Cli).unwrap();

        assert_eq!(said, "Claude Code is already signed out");
        assert!(!e.tmp.path().join(".credentials.json").exists());
        assert!(!e.tmp.path().join(".claude.json").exists());
    }

    #[test]
    fn a_sign_out_refuses_a_live_login_that_moved() {
        let e = env(&OFFLINE);
        e.sign_in(oauth("a2", "r2-rotated", HOUR), account("u-work"));

        let err = e.claude.sign_out(&oauth("a1", "r1", HOUR)).unwrap_err();

        assert!(err.is::<crate::fsx::Changed>(), "{err}");
        assert_eq!(e.live_refresh_token().as_deref(), Some("r2-rotated"));
        let config = read_json(&e.tmp.path().join(".claude.json"))
            .unwrap()
            .unwrap();
        assert_eq!(config["oauthAccount"]["accountUuid"], "u-work");
    }

    #[test]
    fn a_corrupt_credentials_file_stops_a_switch_before_anything_is_written() {
        let e = env(&OFFLINE);
        e.stored("perso", "u-perso", HOUR);
        e.sign_in(oauth("a", "r", HOUR), account("u-work"));
        std::fs::write(e.tmp.path().join(".credentials.json"), "[1, 2]").unwrap();
        let config = std::fs::read_to_string(e.tmp.path().join(".claude.json")).unwrap();

        let perso = e.store.get("claude", "perso").unwrap().unwrap();
        let err = e.claude.install(&perso, None).unwrap_err();

        assert!(err.to_string().contains("not a JSON object"), "{err}");
        assert_eq!(
            std::fs::read_to_string(e.tmp.path().join(".claude.json")).unwrap(),
            config
        );
        assert_eq!(
            std::fs::read_to_string(e.tmp.path().join(".credentials.json")).unwrap(),
            "[1, 2]"
        );
    }

    #[test]
    fn an_install_refuses_a_live_login_that_moved_and_undoes_its_first_half() {
        let e = env(&OFFLINE);
        e.stored("perso", "u-perso", HOUR);
        let seen = oauth("a1", "r1", HOUR);
        e.sign_in(oauth("a2", "r2-rotated", HOUR), account("u-work"));
        let config_before = std::fs::read_to_string(e.tmp.path().join(".claude.json")).unwrap();

        let perso = e.store.get("claude", "perso").unwrap().unwrap();
        let err = e.claude.install(&perso, Some(&seen)).unwrap_err();

        assert!(err.is::<crate::fsx::Changed>(), "{err}");
        assert_eq!(e.live_refresh_token().as_deref(), Some("r2-rotated"));
        let config: Value = serde_json::from_str(
            &std::fs::read_to_string(e.tmp.path().join(".claude.json")).unwrap(),
        )
        .unwrap();
        let before: Value = serde_json::from_str(&config_before).unwrap();
        assert_eq!(config["oauthAccount"], before["oauthAccount"]);
    }

    #[test]
    fn discarding_keeps_the_rotation_guard_for_a_stored_confirmed_login() {
        let stored = |synced| LiveState::Stored {
            name: "work".into(),
            synced,
        };
        assert!(guards_live(false, &LiveState::SignedOut));
        assert!(guards_live(true, &stored(true)));
        assert!(!guards_live(true, &stored(false)));
        assert!(!guards_live(true, &LiveState::Unstored { email: None }));
    }

    #[test]
    fn switching_away_from_a_login_nobody_stored_is_refused() {
        let e = env(&OFFLINE);
        e.stored("perso", "u-perso", HOUR);
        e.sign_in(oauth("x", "y", HOUR), account("u-new"));

        let err = switch(&e.store, &e.claude, "perso", false).unwrap_err();

        assert!(err.to_string().contains("not in the store"), "{err}");
        assert_eq!(e.live_refresh_token().as_deref(), Some("y"));
    }

    #[test]
    fn a_live_login_that_could_not_be_confirmed_is_not_switched_away_from() {
        let e = env(&OFFLINE);
        e.stored("work", "u-work", HOUR);
        e.stored("perso", "u-perso", HOUR);
        e.sign_in(oauth("a2", "r2", HOUR), account("u-work"));

        let err = switch(&e.store, &e.claude, "perso", false).unwrap_err();
        assert!(err.to_string().contains("could not be confirmed"), "{err}");
        assert_eq!(e.live_refresh_token().as_deref(), Some("r2"));

        switch(&e.store, &e.claude, "perso", true).unwrap();
        assert_eq!(e.live_refresh_token().as_deref(), Some("r-perso"));
    }

    #[test]
    fn an_expired_target_is_refreshed_before_it_goes_live() {
        let mut server = mockito::Server::new();
        server
            .mock("POST", "/v1/oauth/token")
            .with_body(
                json!({"access_token": "fresh", "expires_in": 28800, "account": {"uuid": "u-perso"}})
                    .to_string(),
            )
            .create();
        let e = env(&server.url());
        e.stored("perso", "u-perso", -1);

        switch(&e.store, &e.claude, "perso", false).unwrap();

        let live = e.claude.live().unwrap().unwrap();
        assert_eq!(e.claude.access_token(&live), Some("fresh"));
        let stored = e.store.get("claude", "perso").unwrap().unwrap();
        assert_eq!(e.claude.access_token(&stored.creds), Some("fresh"));
    }

    #[test]
    fn switching_to_the_active_credential_changes_nothing() {
        let e = env(&OFFLINE);
        e.stored("work", "u-work", HOUR);
        let work = e.store.get("claude", "work").unwrap().unwrap();
        e.sign_in(work.creds, account("u-work"));
        assert_eq!(
            switch(&e.store, &e.claude, "work", false).unwrap(),
            "claude/work is already active"
        );
        assert!(crate::switches::switches(&e.store).is_empty());
    }

    #[test]
    fn a_refresh_that_answers_for_another_account_is_refused() {
        let mut server = mockito::Server::new();
        server
            .mock("POST", "/v1/oauth/token")
            .with_body(
                json!({"access_token": "x", "expires_in": 60, "account": {"uuid": "u-someone"}})
                    .to_string(),
            )
            .create();
        let e = env(&server.url());
        e.stored("work", "u-work", HOUR);
        let mut entry = e.store.get("claude", "work").unwrap().unwrap();
        let err = refresh_entry(&e.store, &e.claude, &mut entry).unwrap_err();
        assert!(err.to_string().contains("u-someone"), "{err}");
        let kept: Vec<_> = std::fs::read_dir(e.store.root().join("claude"))
            .unwrap()
            .filter_map(|f| f.ok()?.file_name().into_string().ok())
            .filter(|f| f.starts_with(".set-aside-u-someone-"))
            .collect();
        assert_eq!(kept.len(), 1, "{kept:?}");
        assert_eq!(e.store.list("claude").unwrap().len(), 1);
    }

    #[test]
    fn a_refresh_that_answers_for_the_account_on_another_team_is_refused() {
        let mut server = mockito::Server::new();
        server
            .mock("POST", "/v1/oauth/token")
            .with_body(
                json!({"access_token": "x", "expires_in": 60, "account": {"uuid": "u-work"},
                       "organization": {"uuid": "o-team"}})
                .to_string(),
            )
            .create();
        let e = env(&server.url());
        e.stored("work", "u-work", HOUR);
        let mut entry = e.store.get("claude", "work").unwrap().unwrap();
        let err = refresh_entry(&e.store, &e.claude, &mut entry).unwrap_err();
        assert!(err.to_string().contains("u-work__o-team"), "{err}");
        let kept = std::fs::read_dir(e.store.root().join("claude"))
            .unwrap()
            .filter_map(|f| f.ok()?.file_name().into_string().ok())
            .filter(|f| f.starts_with(".set-aside-u-work__o-team-"))
            .count();
        assert_eq!(kept, 1);
    }

    #[test]
    fn a_refresh_that_names_no_organization_answers_for_its_account() {
        assert!(answers_for("u-work", "u-work__o-1"));
        assert!(answers_for("u-work__o-1", "u-work__o-1"));
        assert!(!answers_for("u-work__o-2", "u-work__o-1"));
        assert!(!answers_for("u-wor", "u-work__o-1"));
        assert!(!answers_for("u-work", "u-workshop"));
    }

    fn refreshing(server: &mut mockito::Server) {
        server
            .mock("POST", "/v1/oauth/token")
            .with_body(
                json!({"access_token": "a-fresh", "refresh_token": "r-fresh", "expires_in": 28800,
                       "account": {"uuid": "u-perso"}})
                .to_string(),
            )
            .create();
    }

    #[test]
    fn a_refresh_reads_the_plan_the_account_is_on_now() {
        let mut server = mockito::Server::new();
        refreshing(&mut server);
        server
            .mock("GET", "/api/oauth/profile")
            .match_header("authorization", "Bearer a-fresh")
            .with_body(
                json!({
                    "account": {"uuid": "u-perso", "email": "u-perso@example.com"},
                    "organization": {"uuid": "o-1", "organization_type": "claude_free",
                                     "rate_limit_tier": "default_claude_ai", "billing_type": "none"}
                })
                .to_string(),
            )
            .create();
        let e = env(&server.url());
        e.stored("perso", "u-perso", HOUR);
        let mut entry = e.store.get("claude", "perso").unwrap().unwrap();
        entry.meta.oauth_account = Some(
            json!({"accountUuid": "u-perso", "billingType": "stripe_subscription", "userRateLimitTier": "kept"}),
        );

        refresh_entry(&e.store, &e.claude, &mut entry).unwrap();

        let oauth = &entry.creds[OAUTH_KEY];
        assert_eq!(oauth["accessToken"], "a-fresh");
        assert_eq!(oauth["subscriptionType"], Value::Null);
        assert_eq!(oauth["rateLimitTier"], "default_claude_ai");
        assert_eq!(e.claude.plan(&entry.creds), "free");
        let account = entry.meta.oauth_account.as_ref().unwrap();
        assert_eq!(account["billingType"], "none");
        assert_eq!(account["userRateLimitTier"], "kept");
    }

    #[test]
    fn a_refresh_whose_profile_fails_keeps_its_new_tokens_and_old_plan() {
        let mut server = mockito::Server::new();
        refreshing(&mut server);
        server
            .mock("GET", "/api/oauth/profile")
            .with_status(500)
            .create();
        let e = env(&server.url());
        e.stored("perso", "u-perso", HOUR);
        let mut entry = e.store.get("claude", "perso").unwrap().unwrap();

        refresh_entry(&e.store, &e.claude, &mut entry).unwrap();

        assert_eq!(e.claude.refresh_token(&entry.creds), Some("r-fresh"));
        assert_eq!(e.claude.plan(&entry.creds), "max");
    }

    #[test]
    fn a_refresh_whose_profile_names_another_account_is_refused() {
        let mut server = mockito::Server::new();
        refreshing(&mut server);
        server
            .mock("GET", "/api/oauth/profile")
            .with_body(profile_body("u-someone"))
            .create();
        let e = env(&server.url());
        e.stored("perso", "u-perso", HOUR);
        let mut entry = e.store.get("claude", "perso").unwrap().unwrap();

        let err = refresh_entry(&e.store, &e.claude, &mut entry).unwrap_err();

        assert!(err.to_string().contains("u-someone"), "{err}");
        let kept = std::fs::read_dir(e.store.root().join("claude"))
            .unwrap()
            .filter_map(|f| f.ok()?.file_name().into_string().ok())
            .filter(|f| f.starts_with(".set-aside-u-someone__o-1-"))
            .count();
        assert_eq!(kept, 1);
    }
}
