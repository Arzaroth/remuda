use std::collections::BTreeMap;
use std::path::PathBuf;

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::fsx::{now_ms, read_record, write_record};
use crate::logbook::By;
use crate::ops::{self, LiveState};
use crate::provider::Provider;
use crate::store::Store;

pub mod page;

pub const TOOLS: [&str; 3] = ["Artifact", "ArtifactComments", "ArtifactData"];

/// How long another session's call may hold the login before a call that
/// needs another one switches anyway.
const WAIT_MS: i64 = 30_000;
/// A switch-back no hook came to make: the session crashed or its call never
/// returned.
const STALE_MS: i64 = 10 * 60_000;
const FORGET_MS: i64 = 30 * 86_400_000;

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Ledger {
    /// An artifact's slug or id, and the account that published it.
    #[serde(default)]
    owners: BTreeMap<String, String>,
    #[serde(default)]
    sessions: BTreeMap<String, Session>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Session {
    /// The file each artifact was published from: a republish names the file,
    /// not the artifact.
    #[serde(default)]
    paths: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    restore: Option<Restore>,
    #[serde(default)]
    seen: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Restore {
    /// The login the call was switched to, and the one to go back to.
    on: String,
    back: String,
    at: i64,
}

#[derive(Deserialize)]
struct Input {
    hook_event_name: String,
    session_id: String,
    tool_name: String,
    #[serde(default)]
    tool_input: Value,
    #[serde(default)]
    tool_response: Value,
}

fn path(store: &Store) -> PathBuf {
    store.root().join(".artifacts.json")
}

/// The slug or id an artifact link ends with, the query and fragment aside.
pub fn key(url: &str) -> Option<String> {
    let url = url.split(['?', '#']).next()?;
    let mut segments = url.split('/').skip_while(|s| *s != "artifact").skip(1);
    segments.next().filter(|s| !s.is_empty()).map(str::to_owned)
}

/// Set to 1 for a session whose artifact calls may move the CLI's login.
pub const SWITCH_VAR: &str = "REMUDA_ARTIFACT_SWITCH";

/// Where the hook may act: the CLI's own login, or a `remuda run` session's,
/// which stays on its login whatever the CLI's files hold.
#[derive(Clone, Copy)]
pub enum Seat<'a> {
    /// `switch`: this session asked for the login to be moved for its calls.
    /// Claude Code stops any other session that sends meanwhile.
    Live {
        switch: bool,
    },
    Run(&'a str),
}

struct Login {
    name: String,
    account: String,
}

fn live(store: &Store, p: &dyn Provider) -> Result<Option<Login>> {
    let LiveState::Stored { name, .. } = ops::sync_live(store, p)? else {
        return Ok(None);
    };
    login(store, p, &name)
}

fn login(store: &Store, p: &dyn Provider, name: &str) -> Result<Option<Login>> {
    Ok(store.get(p.id(), name)?.map(|e| Login {
        name: e.name,
        account: e.meta.account_id,
    }))
}

/// The stored logins that may hold `account`. An owner written down before
/// Claude logins were keyed on their organization names the bare account,
/// which every login of that account may hold.
fn owner_logins(store: &Store, p: &dyn Provider, account: &str) -> Result<Vec<String>> {
    Ok(store
        .list(p.id())?
        .into_iter()
        .filter(|e| {
            e.verified
                && (e.meta.account_id == account
                    || inferfolio::accounts::claude_account(&e.meta.account_id) == account)
        })
        .map(|e| e.name)
        .collect())
}

fn said(event: &str, text: String) -> Value {
    json!({"hookSpecificOutput": {"hookEventName": event, "additionalContext": text}})
}

/// A republish names a file, not the artifact, so on another account it can
/// make a second one.
fn republishes(input: &Input) -> bool {
    let field = |name| input.tool_input.get(name).and_then(Value::as_str);
    input.tool_name == "Artifact"
        && field("url").is_none()
        && matches!(field("action"), None | Some("publish"))
}

/// `why`, as a refusal where the call could make a second artifact.
fn answer(input: &Input, current: &str, why: String) -> Value {
    if !republishes(input) {
        return said("PreToolUse", why);
    }
    json!({"hookSpecificOutput": {
        "hookEventName": "PreToolUse",
        "permissionDecision": "deny",
        "permissionDecisionReason": format!(
            "{why} Publishing this file now could make a second artifact under {current}. If it is shared with {current} for editing, publish with its `url`. If the user wants a new one there, publish a copy of the file from another path."
        ),
    }})
}

/// Handles one Claude Code hook event on an artifact tool, given its JSON;
/// what to print back, if anything. `pause` is called, the store unlocked,
/// while another session's call holds the login this one must leave, and
/// `nudge` once a call's login is switched back.
pub fn hook(
    store: &Store,
    p: &dyn Provider,
    seat: Seat,
    raw: &str,
    pause: &dyn Fn(),
    nudge: &dyn Fn(),
) -> Result<Option<Value>> {
    let input: Input = serde_json::from_str(raw)?;
    if !TOOLS.contains(&input.tool_name.as_str()) {
        return Ok(None);
    }
    match input.hook_event_name.as_str() {
        "PreToolUse" => before(store, p, &seat, &input, pause, nudge),
        "PostToolUse" | "PostToolUseFailure" => after(store, p, &seat, &input, nudge),
        _ => Ok(None),
    }
}

fn target(input: &Input, session: &Session) -> Option<String> {
    if let Some(url) = input.tool_input.get("url").and_then(Value::as_str) {
        return key(url);
    }
    let path = input.tool_input.get("file_path").and_then(Value::as_str)?;
    session.paths.get(path).cloned()
}

fn before(
    store: &Store,
    p: &dyn Provider,
    seat: &Seat,
    input: &Input,
    pause: &dyn Fn(),
    nudge: &dyn Fn(),
) -> Result<Option<Value>> {
    const EVENT: &str = "PreToolUse";
    let started = now_ms();
    loop {
        let lock = store.lock()?;
        let mut ledger = load(store);
        if matches!(seat, Seat::Live { switch: true }) {
            restore_stale(store, p, &mut ledger, &input.session_id, nudge)?;
        }
        let now = now_ms();
        ledger.sessions.retain(|_, s| now - s.seen < FORGET_MS);
        let session = ledger.sessions.entry(input.session_id.clone()).or_default();
        session.seen = now_ms();
        let Some(owner) = target(input, session).and_then(|k| ledger.owners.get(&k).cloned())
        else {
            save(store, &ledger);
            return Ok(None);
        };
        let owns = |owners: &[String], l: &Login| l.account == owner || owners.contains(&l.name);
        if let Seat::Run(name) = seat {
            save(store, &ledger);
            let owners = owner_logins(store, p, &owner)?;
            if login(store, p, name)?.is_some_and(|l| owns(&owners, &l)) {
                return Ok(None);
            }
            let whose = match owners.as_slice() {
                [one] => one.clone(),
                _ => owner.clone(),
            };
            return Ok(Some(answer(
                input,
                name,
                format!(
                    "remuda: this session runs on {name} through `remuda run`, but {whose} published this artifact, so the call is likely refused."
                ),
            )));
        }
        let Some(current) = live(store, p)? else {
            save(store, &ledger);
            return Ok(None);
        };
        let owners = owner_logins(store, p, &owner)?;
        if owns(&owners, &current) {
            save(store, &ledger);
            return Ok(None);
        }
        let busy = !owners.is_empty()
            && ledger.sessions.iter().any(|(id, s)| {
                *id != input.session_id
                    && s.restore
                        .as_ref()
                        .is_some_and(|r| r.on == current.name && now - r.at <= STALE_MS)
            });
        if busy && now_ms() - started < WAIT_MS {
            drop(lock);
            pause();
            continue;
        }
        let to = match owners.as_slice() {
            [one] => one.clone(),
            [] => {
                save(store, &ledger);
                return Ok(Some(answer(
                    input,
                    &current.name,
                    format!(
                        "remuda: this artifact was published by account {owner}, which remuda does not store, and {} is signed in now: the call is likely refused.",
                        current.name
                    ),
                )));
            }
            several => {
                save(store, &ledger);
                return Ok(Some(answer(
                    input,
                    &current.name,
                    format!(
                        "remuda: this artifact was published by account {owner}, which {} each hold in a different organization, and remuda cannot tell which one published it; {} is signed in now, and the call is likely refused if it is not that one.",
                        several.join(" and "),
                        current.name
                    ),
                )));
            }
        };
        if !matches!(seat, Seat::Live { switch: true }) {
            save(store, &ledger);
            let current = &current.name;
            return Ok(Some(answer(
                input,
                current,
                format!(
                    "remuda: {to} published this artifact and {current} is signed in, so the call is refused unless the artifact is shared with {current}. remuda keeps Claude Code on {current}, because moving it stops the other open sessions. To act as {to}, start a separate session with `remuda run claude/{to}`; ask the user before `remuda use claude/{to}`, which moves every session."
                ),
            )));
        }
        let why = "for an artifact it published";
        if let Err(e) = ops::switch_when(store, p, &to, false, By::Hook, Some(why), &|| Ok(())) {
            save(store, &ledger);
            return Ok(Some(said(
                EVENT,
                format!(
                    "remuda: {to} published this artifact but could not be switched to ({e:#}); the call runs on {} and is likely refused.",
                    current.name
                ),
            )));
        }
        let session = ledger.sessions.entry(input.session_id.clone()).or_default();
        let back = session
            .restore
            .take()
            .filter(|r| r.on == current.name)
            .map_or(current.name.clone(), |r| r.back);
        session.restore = Some(Restore {
            on: to.clone(),
            back: back.clone(),
            at: now_ms(),
        });
        save(store, &ledger);
        return Ok(Some(said(
            EVENT,
            format!(
                "remuda switched Claude Code from {} to {to}, which published this artifact; it switches back to {back} once the call returns.",
                current.name
            ),
        )));
    }
}

fn after(
    store: &Store,
    p: &dyn Provider,
    seat: &Seat,
    input: &Input,
    nudge: &dyn Fn(),
) -> Result<Option<Value>> {
    const EVENT: &str = "PostToolUse";
    let _lock = store.lock()?;
    let mut ledger = load(store);
    let account = match seat {
        Seat::Run(name) => login(store, p, name)?,
        Seat::Live { .. } => live(store, p)?,
    };
    let session = ledger.sessions.entry(input.session_id.clone()).or_default();
    session.seen = now_ms();
    if input.hook_event_name == "PostToolUse"
        && let Some(account) = &account
    {
        learn(&mut ledger, input, &account.account);
    }
    let Some(restore) = ledger
        .sessions
        .get_mut(&input.session_id)
        .and_then(|s| s.restore.take())
    else {
        save(store, &ledger);
        return Ok(None);
    };
    let said_back = put_back(store, p, &restore, account.as_ref(), nudge);
    save(store, &ledger);
    Ok(Some(said(
        if input.hook_event_name == "PostToolUseFailure" {
            "PostToolUseFailure"
        } else {
            EVENT
        },
        said_back?,
    )))
}

/// Switches back to the login a call left, unless something else moved the
/// CLI meanwhile.
fn put_back(
    store: &Store,
    p: &dyn Provider,
    restore: &Restore,
    now_on: Option<&Login>,
    nudge: &dyn Fn(),
) -> Result<String> {
    if now_on.is_none_or(|l| l.name != restore.on) {
        return Ok(format!(
            "remuda left Claude Code where it is: it was moved off {} since the artifact call began.",
            restore.on
        ));
    }
    let why = "back after an artifact call";
    match ops::switch_when(store, p, &restore.back, false, By::Hook, Some(why), &|| {
        Ok(())
    }) {
        Ok(_) => {
            nudge();
            Ok(format!(
                "remuda switched Claude Code back to {} after the artifact call.",
                restore.back
            ))
        }
        Err(e) => Ok(format!(
            "remuda could not switch Claude Code back to {} ({e:#}); it stays on {} until auto mode or `remuda use` moves it.",
            restore.back, restore.on
        )),
    }
}

fn restore_stale(
    store: &Store,
    p: &dyn Provider,
    ledger: &mut Ledger,
    except: &str,
    nudge: &dyn Fn(),
) -> Result<()> {
    let now = now_ms();
    let stale: Vec<String> = ledger
        .sessions
        .iter()
        .filter(|(id, s)| {
            *id != except && s.restore.as_ref().is_some_and(|r| now - r.at > STALE_MS)
        })
        .map(|(id, _)| id.clone())
        .collect();
    for id in stale {
        let Some(restore) = ledger.sessions.get_mut(&id).and_then(|s| s.restore.take()) else {
            continue;
        };
        let current = live(store, p)?;
        put_back(store, p, &restore, current.as_ref(), nudge)?;
    }
    Ok(())
}

/// What a call's result says about which account owns which artifact.
fn learn(ledger: &mut Ledger, input: &Input, account: &str) {
    if input.tool_name != "Artifact" {
        return;
    }
    let r = &input.tool_response;
    let action = input
        .tool_input
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or("publish");
    match action {
        "publish" => {
            let Some(slug) = r.get("url").and_then(Value::as_str).and_then(key) else {
                return;
            };
            // An account the artifact is shared with can update it by its link.
            let update = input.tool_input.get("url").is_some();
            let mut own = |key: String| {
                let owner = ledger
                    .owners
                    .entry(key)
                    .or_insert_with(|| account.to_owned());
                if !update {
                    account.clone_into(owner);
                }
            };
            if let Some(id) = r.get("artifact_id").and_then(Value::as_str) {
                own(id.to_owned());
            }
            own(slug.clone());
            let file = r
                .get("path")
                .or_else(|| input.tool_input.get("file_path"))
                .and_then(Value::as_str);
            if let Some(file) = file
                && let Some(session) = ledger.sessions.get_mut(&input.session_id)
            {
                session.paths.insert(file.to_owned(), slug);
            }
        }
        "list" => {
            let scope = input.tool_input.get("scope").and_then(Value::as_str);
            if !matches!(scope, None | Some("mine")) || input.tool_input.get("type").is_some() {
                return;
            }
            let urls = r
                .get("artifacts")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|a| a.get("url").and_then(Value::as_str))
                .filter_map(key);
            for slug in urls {
                ledger.owners.insert(slug, account.to_owned());
            }
        }
        _ => {}
    }
}

fn load(store: &Store) -> Ledger {
    read_record(&path(store)).unwrap_or_default()
}

fn save(store: &Store, ledger: &Ledger) {
    write_record(&path(store), ledger, "which account owns which artifact");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::testing::*;
    use std::cell::Cell;

    fn event(name: &str, session: &str, tool_input: Value, response: Value) -> String {
        json!({
            "hook_event_name": name,
            "session_id": session,
            "tool_name": "Artifact",
            "tool_input": tool_input,
            "tool_response": response,
        })
        .to_string()
    }

    fn published(slug: &str, file: &str) -> Value {
        json!({"url": format!("https://claude.ai/artifact/{slug}"), "path": file, "artifact_id": format!("id-{slug}"), "updated": false})
    }

    fn on(e: &Env, name: &str) {
        let entry = e.store.get("claude", name).unwrap().unwrap();
        e.sign_in(
            entry.creds,
            account(inferfolio::accounts::claude_account(&entry.meta.account_id)),
        );
    }

    fn active(e: &Env) -> String {
        match ops::sync_live(&e.store, &e.claude).unwrap() {
            LiveState::Stored { name, .. } => name,
            other => panic!("{other:?}"),
        }
    }

    fn two() -> Env {
        let e = env(&OFFLINE);
        e.stored("work", "u-work", HOUR);
        e.stored("perso", "u-perso", HOUR);
        on(&e, "perso");
        e
    }

    fn store_login(e: &Env, name: &str, account_id: &str, oauth_account: Value) {
        let mut id = identity("u-x");
        id.account_id = account_id.into();
        id.oauth_account = Some(oauth_account);
        let creds = oauth(&format!("a-{name}"), &format!("r-{name}"), HOUR);
        e.store
            .save(&crate::store::Entry::new("claude", name, creds, id, 1))
            .unwrap();
    }

    #[test]
    fn an_owner_written_down_by_account_alone_is_its_only_login() {
        let e = two();
        let owners = |account: &str| owner_logins(&e.store, &e.claude, account).unwrap();
        assert_eq!(owners("u-work"), ["work"]);
        store_login(&e, "team", "u-work__o-team", account("u-work"));
        assert_eq!(owners("u-work"), ["team", "work"]);
        assert_eq!(owners("u-work__o-team"), ["team"]);

        store_login(&e, "solo", "u-solo", json!({"accountUuid": "u-solo"}));
        let stored = e.store.get("claude", "solo").unwrap().unwrap();
        assert_eq!(stored.meta.account_id, "u-solo");
        assert_eq!(owners("u-solo"), ["solo"]);
        store_login(&e, "solo-team", "u-solo__o-team", account("u-solo"));
        assert_eq!(owners("u-solo"), ["solo", "solo-team"]);
        assert!(owners("u-nobody").is_empty());
    }

    #[test]
    fn an_owner_two_logins_may_be_is_named_and_not_switched_to() {
        let e = two();
        store_login(&e, "team", "u-work__o-team", account("u-work"));
        let mut ledger = load(&e.store);
        ledger.owners.insert("Abc".into(), "u-work".into());
        save(&e.store, &ledger);
        let call = json!({"url": "https://claude.ai/artifact/Abc"});

        let said = run(&e, &event("PreToolUse", "s1", call.clone(), Value::Null));
        assert_eq!(active(&e), "perso");
        let said = context(&said);
        assert!(said.contains("team and work"), "{said}");
        assert!(said.contains("cannot tell which"), "{said}");

        ops::switch(&e.store, &e.claude, "work", false).unwrap();
        assert!(run(&e, &event("PreToolUse", "s2", call, Value::Null)).is_none());
        assert_eq!(active(&e), "work");
    }

    fn run(e: &Env, raw: &str) -> Option<Value> {
        counted(e, raw, &Cell::new(0))
    }

    fn counted(e: &Env, raw: &str, nudges: &Cell<u32>) -> Option<Value> {
        let nudge = || nudges.set(nudges.get() + 1);
        hook(
            &e.store,
            &e.claude,
            Seat::Live { switch: true },
            raw,
            &|| panic!("no wait"),
            &nudge,
        )
        .unwrap()
    }

    fn unasked(e: &Env, raw: &str) -> Option<Value> {
        hook(
            &e.store,
            &e.claude,
            Seat::Live { switch: false },
            raw,
            &|| panic!("no wait"),
            &|| panic!("no nudge"),
        )
        .unwrap()
    }

    fn context(v: &Option<Value>) -> &str {
        v.as_ref().unwrap()["hookSpecificOutput"]["additionalContext"]
            .as_str()
            .unwrap()
    }

    #[test]
    fn a_session_that_did_not_ask_leaves_the_login_alone() {
        let e = two();
        let page = json!({"file_path": "/s/page.html"});
        let post = event(
            "PostToolUse",
            "s1",
            page.clone(),
            published("Abc", "/s/page.html"),
        );
        assert!(unasked(&e, &post).is_none());
        ops::switch(&e.store, &e.claude, "work", false).unwrap();

        let link = "https://claude.ai/artifact/Abc";
        for input in [
            json!({"action": "read", "url": link}),
            json!({"file_path": "/s/page.html", "url": link}),
        ] {
            let said = unasked(&e, &event("PreToolUse", "s1", input.clone(), Value::Null));
            assert!(context(&said).contains("perso published"), "{said:?}");
            assert!(said.unwrap()["hookSpecificOutput"]["permissionDecision"].is_null());
            assert!(unasked(&e, &event("PostToolUseFailure", "s1", input, Value::Null)).is_none());
        }

        let said = unasked(&e, &event("PreToolUse", "s1", page, Value::Null)).unwrap();
        let out = &said["hookSpecificOutput"];
        assert_eq!(out["permissionDecision"], "deny");
        let why = out["permissionDecisionReason"].as_str().unwrap();
        assert!(why.contains("remuda run claude/perso"), "{why}");

        assert_eq!(active(&e), "work");
        assert!(load(&e.store).sessions["s1"].restore.is_none());
        let by_hook = crate::logbook::read(&e.store)
            .into_iter()
            .filter(|ev| ev.by == Some(By::Hook))
            .count();
        assert_eq!(by_hook, 0);
    }

    #[test]
    fn a_session_that_did_not_ask_still_uses_its_own_artifacts() {
        let e = two();
        let post = event("PostToolUse", "s1", json!({}), published("P", "/p.html"));
        unasked(&e, &post);
        let again = event(
            "PreToolUse",
            "s1",
            json!({"file_path": "/p.html"}),
            Value::Null,
        );
        assert!(unasked(&e, &again).is_none());
    }

    #[test]
    fn a_link_names_its_artifact_by_its_last_segment() {
        assert_eq!(
            key("https://claude.ai/artifact/6uEPq?x=1#y").as_deref(),
            Some("6uEPq")
        );
        assert_eq!(
            key("https://claude.ai/code/artifact/2fc8-9f9b/").as_deref(),
            Some("2fc8-9f9b")
        );
        assert_eq!(key("https://claude.ai/chat/abc"), None);
        assert_eq!(key("https://claude.ai/artifact/"), None);
    }

    #[test]
    fn a_call_on_an_artifact_another_login_published_switches_to_it_and_back() {
        let e = two();
        let publish = json!({"file_path": "/s/page.html"});
        assert!(run(&e, &event("PreToolUse", "s1", publish.clone(), Value::Null)).is_none());
        assert!(
            run(
                &e,
                &event(
                    "PostToolUse",
                    "s1",
                    publish,
                    published("Abc", "/s/page.html")
                )
            )
            .is_none()
        );

        ops::switch(&e.store, &e.claude, "work", false).unwrap();
        let again = json!({"file_path": "/s/page.html"});
        let nudges = Cell::new(0);
        let said = counted(
            &e,
            &event("PreToolUse", "s1", again.clone(), Value::Null),
            &nudges,
        );
        assert_eq!(active(&e), "perso");
        assert!(context(&said).contains("from work to perso"), "{said:?}");
        assert_eq!(nudges.get(), 0);

        let said = counted(
            &e,
            &event("PostToolUse", "s1", again, published("Abc", "/s/page.html")),
            &nudges,
        );
        assert_eq!(active(&e), "work");
        assert_eq!(nudges.get(), 1);
        assert!(context(&said).contains("back to work"), "{said:?}");
        let switches: Vec<_> = crate::logbook::read(&e.store)
            .into_iter()
            .filter(|ev| ev.by == Some(By::Hook))
            .collect();
        assert_eq!(switches.len(), 2);
    }

    #[test]
    fn a_link_learnt_from_a_list_is_switched_for_and_a_failed_call_still_switches_back() {
        let e = two();
        let list = json!({"action": "list"});
        let rows = json!({"artifacts": [{"url": "https://claude.ai/artifact/Old"}], "total": 1});
        run(&e, &event("PostToolUse", "s1", list, rows));
        ops::switch(&e.store, &e.claude, "work", false).unwrap();

        let read = json!({"action": "read", "url": "https://claude.ai/artifact/Old"});
        run(&e, &event("PreToolUse", "s2", read.clone(), Value::Null));
        assert_eq!(active(&e), "perso");
        run(&e, &event("PostToolUseFailure", "s2", read, Value::Null));
        assert_eq!(active(&e), "work");
    }

    #[test]
    fn a_shared_list_and_an_unknown_artifact_leave_the_login_alone() {
        let e = two();
        let shared = json!({"action": "list", "scope": "shared"});
        let rows = json!({"artifacts": [{"url": "https://claude.ai/artifact/Theirs"}]});
        run(&e, &event("PostToolUse", "s1", shared, rows));
        ops::switch(&e.store, &e.claude, "work", false).unwrap();

        for slug in ["Theirs", "Never"] {
            let read =
                json!({"action": "read", "url": format!("https://claude.ai/artifact/{slug}")});
            assert!(run(&e, &event("PreToolUse", "s1", read, Value::Null)).is_none());
            assert_eq!(active(&e), "work");
        }
    }

    #[test]
    fn a_login_moved_during_the_call_is_not_moved_back() {
        let e = two();
        let publish = json!({"file_path": "/p.html"});
        run(
            &e,
            &event("PostToolUse", "s1", publish, published("P", "/p.html")),
        );
        ops::switch(&e.store, &e.claude, "work", false).unwrap();
        let read = json!({"action": "read", "url": "https://claude.ai/artifact/P"});
        run(&e, &event("PreToolUse", "s1", read.clone(), Value::Null));
        ops::switch(&e.store, &e.claude, "work", false).unwrap();

        let said = run(&e, &event("PostToolUse", "s1", read, Value::Null));

        assert_eq!(active(&e), "work");
        assert!(
            context(&said).contains("left Claude Code where it is"),
            "{said:?}"
        );
    }

    #[test]
    fn consecutive_calls_go_back_to_the_login_before_the_first() {
        let e = two();
        run(
            &e,
            &event("PostToolUse", "s1", json!({}), published("P", "/p.html")),
        );
        ops::switch(&e.store, &e.claude, "work", false).unwrap();
        let read = json!({"action": "read", "url": "https://claude.ai/artifact/P"});
        run(&e, &event("PreToolUse", "s1", read.clone(), Value::Null));
        run(&e, &event("PreToolUse", "s1", read.clone(), Value::Null));
        assert_eq!(active(&e), "perso");
        run(&e, &event("PostToolUse", "s1", read, Value::Null));
        assert_eq!(active(&e), "work");
    }

    #[test]
    fn a_restore_left_behind_does_not_undo_a_switch_made_since() {
        let e = two();
        e.stored("third", "u-third", HOUR);
        run(
            &e,
            &event("PostToolUse", "s1", json!({}), published("P", "/p.html")),
        );
        ops::switch(&e.store, &e.claude, "work", false).unwrap();
        let read = json!({"action": "read", "url": "https://claude.ai/artifact/P"});
        run(&e, &event("PreToolUse", "s1", read.clone(), Value::Null));
        ops::switch(&e.store, &e.claude, "third", false).unwrap();

        let said = run(&e, &event("PreToolUse", "s1", read.clone(), Value::Null));
        assert!(context(&said).contains("back to third"), "{said:?}");
        run(&e, &event("PostToolUse", "s1", read, Value::Null));
        assert_eq!(active(&e), "third");
    }

    #[test]
    fn a_call_waits_while_another_session_holds_the_login_it_must_leave() {
        let e = two();
        run(
            &e,
            &event("PostToolUse", "a", json!({}), published("P", "/p.html")),
        );
        ops::switch(&e.store, &e.claude, "work", false).unwrap();
        run(
            &e,
            &event("PostToolUse", "b", json!({}), published("W", "/w.html")),
        );
        let read_p = json!({"action": "read", "url": "https://claude.ai/artifact/P"});
        run(&e, &event("PreToolUse", "a", read_p.clone(), Value::Null));
        assert_eq!(active(&e), "perso");

        let read_w = json!({"action": "read", "url": "https://claude.ai/artifact/W"});
        let waits = Cell::new(0);
        let pause = || {
            waits.set(waits.get() + 1);
            hook(
                &e.store,
                &e.claude,
                Seat::Live { switch: true },
                &event("PostToolUse", "a", read_p.clone(), Value::Null),
                &|| {},
                &|| {},
            )
            .unwrap();
        };
        hook(
            &e.store,
            &e.claude,
            Seat::Live { switch: true },
            &event("PreToolUse", "b", read_w, Value::Null),
            &pause,
            &|| {},
        )
        .unwrap();
        assert_eq!(waits.get(), 1);
        assert_eq!(active(&e), "work");
    }

    #[test]
    fn a_session_that_did_not_ask_waits_out_another_s_switch_before_it_is_denied() {
        let e = two();
        run(
            &e,
            &event("PostToolUse", "a", json!({}), published("P", "/p.html")),
        );
        ops::switch(&e.store, &e.claude, "work", false).unwrap();
        run(
            &e,
            &event("PostToolUse", "b", json!({}), published("W", "/w.html")),
        );
        let read_p = json!({"action": "read", "url": "https://claude.ai/artifact/P"});
        run(&e, &event("PreToolUse", "a", read_p.clone(), Value::Null));
        assert_eq!(active(&e), "perso");

        let waits = Cell::new(0);
        let pause = || {
            waits.set(waits.get() + 1);
            run(&e, &event("PostToolUse", "a", read_p.clone(), Value::Null));
        };
        let republish = json!({"file_path": "/w.html"});
        let said = hook(
            &e.store,
            &e.claude,
            Seat::Live { switch: false },
            &event("PreToolUse", "b", republish, Value::Null),
            &pause,
            &|| {},
        )
        .unwrap();
        assert!(said.is_none(), "{said:?}");
        assert_eq!(waits.get(), 1);
        assert_eq!(active(&e), "work");
    }

    #[test]
    fn a_republish_is_denied_whoever_else_the_owner_may_be() {
        let e = two();
        store_login(&e, "team", "u-work__o-team", account("u-work"));
        let mut ledger = load(&e.store);
        ledger.owners.insert("Many".into(), "u-work".into());
        ledger.owners.insert("Gone".into(), "u-gone".into());
        let session = ledger.sessions.entry("s1".into()).or_default();
        session.seen = now_ms();
        session.paths.insert("/many.html".into(), "Many".into());
        session.paths.insert("/gone.html".into(), "Gone".into());
        save(&e.store, &ledger);

        let seats = [
            Seat::Live { switch: false },
            Seat::Live { switch: true },
            Seat::Run("perso"),
        ];
        for seat in seats {
            for (file, slug) in [("/many.html", "Many"), ("/gone.html", "Gone")] {
                let call = |input| {
                    let raw = event("PreToolUse", "s1", input, Value::Null);
                    hook(&e.store, &e.claude, seat, &raw, &|| panic!(), &|| panic!())
                        .unwrap()
                        .unwrap()["hookSpecificOutput"]
                        .clone()
                };
                assert_eq!(
                    call(json!({"file_path": file}))["permissionDecision"],
                    "deny"
                );
                let link = format!("https://claude.ai/artifact/{slug}");
                let read = call(json!({"action": "read", "url": link}));
                assert!(read["permissionDecision"].is_null(), "{read}");
            }
        }
        assert_eq!(active(&e), "perso");
    }

    #[test]
    fn an_update_through_a_shared_link_keeps_the_owner() {
        let e = two();
        let first = event("PostToolUse", "s1", json!({}), published("P", "/p.html"));
        unasked(&e, &first);
        let owner = load(&e.store).owners["P"].clone();
        ops::switch(&e.store, &e.claude, "work", false).unwrap();
        let update = json!({"file_path": "/copy.html", "url": "https://claude.ai/artifact/P"});
        let done = event("PostToolUse", "s2", update, published("P", "/copy.html"));
        unasked(&e, &done);
        let owners = load(&e.store).owners;
        assert_eq!((&owners["P"], &owners["id-P"]), (&owner, &owner));
    }

    #[test]
    fn a_switch_back_left_behind_waits_for_a_session_that_asked() {
        let e = two();
        run(
            &e,
            &event("PostToolUse", "a", json!({}), published("P", "/p.html")),
        );
        ops::switch(&e.store, &e.claude, "work", false).unwrap();
        run(
            &e,
            &event("PostToolUse", "b", json!({}), published("W", "/w.html")),
        );
        let read = |slug: &str| json!({"action": "read", "url": format!("https://claude.ai/artifact/{slug}")});
        run(&e, &event("PreToolUse", "a", read("P"), Value::Null));
        let mut ledger = load(&e.store);
        let left = ledger.sessions.get_mut("a").unwrap();
        left.restore.as_mut().unwrap().at -= STALE_MS + 1;
        save(&e.store, &ledger);

        let said = unasked(&e, &event("PreToolUse", "b", read("W"), Value::Null));
        assert!(context(&said).contains("work published"), "{said:?}");
        let pinned = event("PreToolUse", "c", read("W"), Value::Null);
        let seat = Seat::Run("perso");
        hook(
            &e.store,
            &e.claude,
            seat,
            &pinned,
            &|| panic!(),
            &|| panic!(),
        )
        .unwrap();
        assert_eq!(active(&e), "perso");

        assert!(run(&e, &event("PreToolUse", "b", read("W"), Value::Null)).is_none());
        assert_eq!(active(&e), "work");
    }

    #[test]
    fn a_run_session_is_never_switched_but_hears_whose_artifact_it_is() {
        let e = two();
        run(
            &e,
            &event("PostToolUse", "s1", json!({}), published("P", "/p.html")),
        );
        let read = json!({"action": "read", "url": "https://claude.ai/artifact/P"});
        let said = hook(
            &e.store,
            &e.claude,
            Seat::Run("work"),
            &event("PreToolUse", "s2", read, Value::Null),
            &|| panic!(),
            &|| panic!(),
        )
        .unwrap();
        assert_eq!(active(&e), "perso");
        assert!(context(&said).contains("perso published"), "{said:?}");
    }

    #[test]
    fn a_bare_owner_is_the_login_it_matches_once_it_is_in_use() {
        let e = two();
        let mut ledger = load(&e.store);
        ledger.owners.insert("Abc".into(), "u-work".into());
        save(&e.store, &ledger);
        let call = json!({"url": "https://claude.ai/artifact/Abc"});

        let said = hook(
            &e.store,
            &e.claude,
            Seat::Run("work"),
            &event("PreToolUse", "s1", call.clone(), Value::Null),
            &|| panic!(),
            &|| panic!(),
        )
        .unwrap();
        assert!(said.is_none(), "{said:?}");

        ops::switch(&e.store, &e.claude, "work", false).unwrap();
        assert!(run(&e, &event("PreToolUse", "s2", call, Value::Null)).is_none());
        assert!(load(&e.store).sessions["s2"].restore.is_none());
        let by_hook = crate::logbook::read(&e.store)
            .into_iter()
            .filter(|ev| ev.by == Some(By::Hook))
            .count();
        assert_eq!(by_hook, 0);
    }

    #[test]
    fn the_live_login_healed_before_the_call_is_among_a_bare_owner_s_logins() {
        let mut server = mockito::Server::new();
        server
            .mock("GET", "/api/oauth/profile")
            .with_body(profile_body("u-work"))
            .create();
        let e = env(&server.url());
        e.stored("work", "u-work", HOUR);
        e.stored("perso", "u-perso", HOUR);
        store_login(&e, "team", "u-work__o-team", account("u-work"));
        on(&e, "work");
        let meta = e.store.root().join("claude/work.meta.json");
        let mut torn = crate::fsx::read_json(&meta).unwrap().unwrap();
        torn["credsDigest"] = json!("0".repeat(64));
        crate::fsx::write_json(&meta, &torn).unwrap();
        assert!(!e.store.get("claude", "work").unwrap().unwrap().verified);
        let mut ledger = load(&e.store);
        ledger.owners.insert("Abc".into(), "u-work".into());
        save(&e.store, &ledger);

        let call = json!({"url": "https://claude.ai/artifact/Abc"});
        assert!(run(&e, &event("PreToolUse", "s1", call, Value::Null)).is_none());
        assert_eq!(active(&e), "work");
    }

    #[test]
    fn other_tools_and_events_are_ignored() {
        let e = two();
        let raw = json!({"hook_event_name": "PreToolUse", "session_id": "s", "tool_name": "Bash", "tool_input": {}}).to_string();
        assert!(run(&e, &raw).is_none());
        let raw = json!({"hook_event_name": "Stop", "session_id": "s", "tool_name": "Artifact"})
            .to_string();
        assert!(run(&e, &raw).is_none());
    }
}
