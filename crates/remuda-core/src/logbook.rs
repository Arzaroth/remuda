use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::fsx::{now_ms, read_json, write_private};
use crate::store::Store;

/// Past this size the log moves to `.log.1.jsonl`, replacing the one there,
/// so the two files never hold much more than twice this.
const ROTATE_AT: u64 = 1 << 20;

/// The spend export used by Value, in days.
pub const VALUE_DAYS: u32 = 400;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Switch,
    Auto,
    Refresh,
    Warm,
    Reset,
    Proxy,
    Store,
    Run,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Switch => "switch",
            Kind::Auto => "auto",
            Kind::Refresh => "refresh",
            Kind::Warm => "warm",
            Kind::Reset => "reset",
            Kind::Proxy => "proxy",
            Kind::Store => "store",
            Kind::Run => "run",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum By {
    Cli,
    Page,
    Auto,
    /// Claude Code's artifact hook, for a call on another login's artifact.
    Hook,
}

/// The grant Claude confirmed and the readings just before redemption.
/// Only the account digest and quota data belong in the log.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Reset {
    pub account: String,
    pub kind: String,
    pub clears: Vec<String>,
    pub weekly: Option<u64>,
    pub fable: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Event {
    pub at: i64,
    pub kind: Kind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<By>,
    pub ok: bool,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reset: Option<Reset>,
}

impl Event {
    pub fn new(kind: Kind, ok: bool, message: impl Into<String>) -> Event {
        Event {
            at: now_ms(),
            kind,
            provider: None,
            name: None,
            by: None,
            ok,
            message: message.into(),
            reset: None,
        }
    }

    pub fn about(mut self, provider: &str, name: Option<&str>) -> Event {
        self.provider = Some(provider.to_owned());
        self.name = name.map(str::to_owned);
        self
    }

    pub fn by(mut self, by: By) -> Event {
        self.by = Some(by);
        self
    }

    /// `claude/work`, `claude`, or nothing for an event about the whole store.
    pub fn subject(&self) -> String {
        match (&self.provider, &self.name) {
            (Some(p), Some(n)) => format!("{p}/{n}"),
            (Some(p), None) => p.clone(),
            _ => String::new(),
        }
    }

    /// Whether `spec` (a provider, `provider/name` or a bare name) names
    /// what this event is about.
    pub fn concerns(&self, spec: &str) -> bool {
        let provider = self.provider.as_deref();
        let name = self.name.as_deref();
        match spec.split_once('/') {
            Some((p, n)) => provider == Some(p) && name == Some(n),
            None => provider == Some(spec) || name == Some(spec),
        }
    }

    pub fn confirmed_reset(&self) -> bool {
        self.kind == Kind::Reset
            && self.ok
            && self.provider.as_deref() == Some("claude")
            && (self.reset.is_some()
                || self.message.ends_with("banked reset reset")
                || self.message.ends_with("banked reset applied"))
    }

    fn same_subject(&self, other: &Event) -> bool {
        self.kind == other.kind && self.provider == other.provider && self.name == other.name
    }

    /// Whether `other` is about this event's login, or about any of its
    /// provider's when this event names none.
    fn touches(&self, other: &Event) -> bool {
        self.provider == other.provider && (self.name.is_none() || self.name == other.name)
    }
}

fn path(store: &Store) -> PathBuf {
    store.root().join(".log.jsonl")
}

fn rotated_path(store: &Store) -> PathBuf {
    store.root().join(".log.1.jsonl")
}

/// Best effort, as the other records: a log that cannot be written never
/// fails the command it describes.
pub fn note(store: &Store, event: Event) {
    append(store, &event, false);
}

/// Logs a failure unless the log already says it and nothing about that
/// login has gone right since, so a login every timer run fails to refresh
/// is one line rather than one per run.
pub fn note_once(store: &Store, event: Event) {
    append(store, &event, true);
}

fn append(store: &Store, event: &Event, once: bool) {
    if let Err(e) = try_append(store, event, once) {
        eprintln!("warning: could not log this: {e:#}");
    }
}

fn already_said(logged: &[Event], event: &Event) -> bool {
    for e in logged.iter().rev().filter(|e| event.touches(e)) {
        if e.ok {
            return false;
        }
        if e.same_subject(event) {
            return e.message == event.message;
        }
    }
    false
}

fn lock(store: &Store) -> Result<File> {
    let path = store.root().join(".log.lock");
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .mode(0o600)
        .open(&path)
        .with_context(|| format!("failed to open {}", path.display()))?;
    file.lock()
        .with_context(|| format!("failed to lock {}", path.display()))?;
    Ok(file)
}

fn try_append(store: &Store, event: &Event, once: bool) -> Result<()> {
    if !store.root().is_dir() {
        return Ok(());
    }
    let _lock = lock(store)?;
    if once && !event.ok && already_said(&read_unlocked(store), event) {
        return Ok(());
    }
    let path = path(store);
    let rotate = fs::metadata(&path).is_ok_and(|m| m.len() >= ROTATE_AT);
    // Capture older clients' entries before rotation can evict them.
    if (rotate || event.confirmed_reset())
        && let Err(e) = save_resets(store, event)
    {
        eprintln!("warning: could not save reset history: {e:#}");
    }
    if rotate {
        fs::rename(&path, rotated_path(store))
            .with_context(|| format!("failed to rotate {}", path.display()))?;
    }
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .read(true)
        .mode(0o600)
        .open(&path)
        .with_context(|| format!("failed to open {}", path.display()))?;
    let mut line = String::new();
    if !ends_a_line(&mut file)? {
        line.push('\n');
    }
    line.push_str(&serde_json::to_string(event)?);
    line.push('\n');
    file.write_all(line.as_bytes())
        .with_context(|| format!("failed to write {}", path.display()))
}

/// An append cut short leaves a line without its end; the next one starts
/// on a line of its own rather than spoiling both.
fn ends_a_line(file: &mut File) -> Result<bool> {
    if file.metadata()?.len() == 0 {
        return Ok(true);
    }
    file.seek(SeekFrom::End(-1))?;
    let mut last = [0u8];
    file.read_exact(&mut last)?;
    Ok(last[0] == b'\n')
}

/// Every event kept, oldest first. A line that does not parse is skipped.
/// The log's lock keeps a rotation from landing between the two reads.
pub fn read(store: &Store) -> Vec<Event> {
    if !store.root().is_dir() {
        return Vec::new();
    }
    let _lock = lock(store);
    read_unlocked(store)
}

fn read_unlocked(store: &Store) -> Vec<Event> {
    [rotated_path(store), path(store)]
        .iter()
        .filter_map(|p| fs::read(p).ok())
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        .flat_map(|text| {
            text.lines()
                .filter_map(|l| serde_json::from_str(l).ok())
                .collect::<Vec<Event>>()
        })
        .collect()
}

fn reset_path(store: &Store) -> PathBuf {
    store.root().join(".usage-resets.json")
}

/// Include entries written before reset history existed, even if the user
/// has not redeemed another reset since upgrading.
pub fn resets(store: &Store) -> Result<Vec<Event>> {
    if !store.root().is_dir() {
        return Ok(Vec::new());
    }
    let _lock = lock(store)?;
    resets_unlocked(store, None)
}

fn resets_unlocked(store: &Store, pending: Option<&Event>) -> Result<Vec<Event>> {
    let mut events: Vec<Event> = read_json(&reset_path(store))?
        .map(serde_json::from_value)
        .transpose()?
        .unwrap_or_default();
    events.extend(read_unlocked(store));
    events.extend(pending.cloned());
    // Keep the entire week that overlaps the start of the spend export.
    let cutoff = now_ms() - i64::from(VALUE_DAYS + 7) * 86_400_000;
    events.retain(|e| e.at >= cutoff && e.confirmed_reset());
    events.sort_by(|a, b| (a.at, &a.name).cmp(&(b.at, &b.name)));
    events.dedup();
    Ok(events)
}

fn save_resets(store: &Store, event: &Event) -> Result<()> {
    let events = resets_unlocked(store, Some(event))?;
    let path = reset_path(store);
    if events.is_empty() && !path.exists() {
        return Ok(());
    }
    write_private(&path, &serde_json::to_string(&events)?)
}

/// The latest `limit` events `spec` concerns, or of any login without one,
/// oldest first.
pub fn recent(store: &Store, spec: Option<&str>, limit: usize) -> Vec<Event> {
    let mut all: Vec<Event> = read(store)
        .into_iter()
        .filter(|e| spec.is_none_or(|s| e.concerns(s)))
        .collect();
    let skip = all.len().saturating_sub(limit);
    all.drain(..skip);
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> (tempfile::TempDir, Store) {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::open(tmp.path());
        (tmp, store)
    }

    fn failed(message: &str) -> Event {
        Event::new(Kind::Refresh, false, message).about("claude", Some("work"))
    }

    #[test]
    fn events_are_kept_in_order_with_what_they_are_about() {
        let (_tmp, store) = store();
        assert!(read(&store).is_empty());
        let switch = Event::new(Kind::Switch, true, "switched Claude Code to work")
            .about("claude", Some("work"))
            .by(By::Page);
        note(&store, switch.clone());
        note(
            &store,
            Event::new(Kind::Proxy, false, "signed out").about("codex", None),
        );
        let all = read(&store);
        assert_eq!(all.len(), 2);
        assert_eq!(all[0], switch);
        assert_eq!(all[0].subject(), "claude/work");
        assert_eq!(all[1].subject(), "codex");

        let line = fs::read_to_string(path(&store)).unwrap();
        let first: serde_json::Value = serde_json::from_str(line.lines().next().unwrap()).unwrap();
        assert_eq!(first["kind"], "switch");
        assert_eq!(first["by"], "page");
        assert!(first.get("name").is_some());
        let second: serde_json::Value = serde_json::from_str(line.lines().nth(1).unwrap()).unwrap();
        assert!(second.get("name").is_none() && second.get("by").is_none());
    }

    #[test]
    fn the_log_is_private_and_never_creates_the_store() {
        let tmp = tempfile::tempdir().unwrap();
        let missing = Store::open(&tmp.path().join("store"));
        note(&missing, failed("x"));
        assert!(!tmp.path().join("store").exists());

        let (_tmp, store) = store();
        note(&store, failed("x"));
        use std::os::unix::fs::PermissionsExt;
        for file in [path(&store), store.root().join(".log.lock")] {
            let mode = fs::metadata(file).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }

    #[test]
    fn a_repeated_failure_is_logged_once_until_something_else_happens() {
        let (_tmp, store) = store();
        note_once(&store, failed("invalid_grant"));
        note_once(&store, failed("invalid_grant"));
        note_once(
            &store,
            Event::new(Kind::Refresh, false, "invalid_grant").about("claude", Some("perso")),
        );
        assert_eq!(read(&store).len(), 2);
        note_once(&store, failed("timed out"));
        assert_eq!(read(&store).len(), 3);
        note(
            &store,
            Event::new(Kind::Refresh, true, "refreshed").about("claude", Some("work")),
        );
        note_once(&store, failed("timed out"));
        assert_eq!(read(&store).len(), 5);

        let provider_wide = || Event::new(Kind::Switch, false, "busy").about("claude", None);
        note_once(&store, provider_wide());
        note_once(&store, provider_wide());
        assert_eq!(read(&store).len(), 6);
        note(
            &store,
            Event::new(Kind::Store, true, "signed in").about("claude", Some("perso")),
        );
        note_once(&store, provider_wide());
        note_once(&store, failed("timed out"));
        assert_eq!(
            read(&store).len(),
            8,
            "a success about any login clears a failure about the CLI, not one about another login"
        );
    }

    #[test]
    fn a_torn_line_costs_only_itself() {
        let (_tmp, store) = store();
        note(&store, failed("a"));
        let mut file = OpenOptions::new().append(true).open(path(&store)).unwrap();
        file.write_all(b"{\"at\": 1, \"ki").unwrap();
        note(&store, failed("b"));
        let messages: Vec<String> = read(&store).into_iter().map(|e| e.message).collect();
        assert_eq!(messages, ["a", "b"]);

        let mut file = OpenOptions::new().append(true).open(path(&store)).unwrap();
        file.write_all(
            "{\"message\": \"caf\u{e9}"
                .as_bytes()
                .split_last()
                .unwrap()
                .1,
        )
        .unwrap();
        note(&store, failed("c"));
        assert_eq!(
            read(&store).len(),
            3,
            "a character cut in two spoils its line only"
        );
    }

    #[test]
    fn a_full_log_rotates_and_both_halves_are_read() {
        let (_tmp, store) = store();
        note(&store, failed("old"));
        let big = format!("{}\n", "x".repeat(ROTATE_AT as usize));
        let mut file = OpenOptions::new().append(true).open(path(&store)).unwrap();
        file.write_all(big.as_bytes()).unwrap();
        note(&store, failed("new"));
        assert!(rotated_path(&store).exists());
        assert!(fs::metadata(path(&store)).unwrap().len() < 1024);
        let messages: Vec<String> = read(&store).into_iter().map(|e| e.message).collect();
        assert_eq!(messages, ["old", "new"]);
    }

    #[test]
    fn reset_history_survives_two_rotations_including_pre_upgrade_events() {
        use std::os::unix::fs::PermissionsExt;
        let (_tmp, store) = store();
        let mut legacy = Event::new(Kind::Reset, true, "work: banked reset applied")
            .about("claude", Some("work"));
        legacy.at -= 402 * 86_400_000;
        let mut expired = legacy.clone();
        expired.at -= 7 * 86_400_000;
        fs::write(
            rotated_path(&store),
            format!(
                "{}\n{}\n",
                serde_json::to_string(&expired).unwrap(),
                serde_json::to_string(&legacy).unwrap()
            ),
        )
        .unwrap();
        note(
            &store,
            Event {
                ok: false,
                ..legacy.clone()
            },
        );
        note(
            &store,
            Event {
                message: "no reset available".into(),
                ..legacy.clone()
            },
        );
        assert!(!reset_path(&store).exists());
        assert_eq!(resets(&store).unwrap(), [legacy.clone()]);

        let rotate = || {
            OpenOptions::new()
                .write(true)
                .open(path(&store))
                .unwrap()
                .set_len(ROTATE_AT)
                .unwrap();
            note(&store, failed("new"));
        };
        rotate();
        assert_eq!(resets(&store).unwrap(), [legacy.clone()]);
        let event = Event {
            at: now_ms(),
            reset: Some(Reset {
                account: "digest".into(),
                kind: "fable".into(),
                clears: vec!["seven_day_overage_included".into()],
                weekly: Some(52),
                fable: Some(96),
            }),
            ..legacy.clone()
        };
        note(&store, event.clone());
        let expected = [legacy, event];
        assert_eq!(
            fs::metadata(reset_path(&store))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
        assert_eq!(
            crate::fsx::read_record::<Vec<Event>>(&reset_path(&store)).unwrap(),
            expected
        );
        for _ in 0..2 {
            rotate();
            assert_eq!(resets(&store).unwrap(), expected);
        }
        assert!(!read(&store).iter().any(Event::confirmed_reset));
    }

    #[test]
    fn recent_filters_by_provider_login_or_bare_name_and_keeps_the_latest() {
        let (_tmp, store) = store();
        for (p, n) in [("claude", "work"), ("codex", "work"), ("claude", "perso")] {
            note(
                &store,
                Event::new(Kind::Switch, true, format!("{p}/{n}")).about(p, Some(n)),
            );
        }
        note(
            &store,
            Event::new(Kind::Proxy, false, "codex").about("codex", None),
        );
        let messages = |spec, limit| -> Vec<String> {
            recent(&store, spec, limit)
                .into_iter()
                .map(|e| e.message)
                .collect()
        };
        assert_eq!(
            messages(Some("claude"), 10),
            ["claude/work", "claude/perso"]
        );
        assert_eq!(messages(Some("work"), 10), ["claude/work", "codex/work"]);
        assert_eq!(messages(Some("codex/work"), 10), ["codex/work"]);
        assert_eq!(messages(None, 2), ["claude/perso", "codex"]);
    }
}
