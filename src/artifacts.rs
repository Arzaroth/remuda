use std::collections::BTreeMap;
use std::path::PathBuf;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::fsx::{now_ms, read_record, write_record};
use crate::ops::{self, LiveState};
use crate::provider::Provider;
use crate::store::Store;

pub mod page;

pub const TOOLS: [&str; 3] = ["Artifact", "ArtifactComments", "ArtifactData"];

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
    restore: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    completed_restore: Option<Value>,
    #[serde(default)]
    seen: i64,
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

#[derive(Clone, Copy)]
pub enum Seat<'a> {
    Live,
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

fn target(input: &Input, session: &Session) -> Option<String> {
    if let Some(url) = input.tool_input.get("url").and_then(Value::as_str) {
        return key(url);
    }
    let path = input.tool_input.get("file_path").and_then(Value::as_str)?;
    session.paths.get(path).cloned()
}

pub fn hook(store: &Store, p: &dyn Provider, seat: Seat, raw: &str) -> Result<Option<Value>> {
    let input: Input = serde_json::from_str(raw)?;
    if !TOOLS.contains(&input.tool_name.as_str())
        || !matches!(
            input.hook_event_name.as_str(),
            "PreToolUse" | "PostToolUse" | "PostToolUseFailure"
        )
    {
        return Ok(None);
    }
    let _lock = store.lock()?;
    let mut ledger = load(store);
    let now = now_ms();
    if ledger.sessions.values().any(|s| s.restore.is_some()) {
        eprintln!(
            "warning: an older artifact hook recorded a pending restore. Check the active Claude login. This hook leaves it unchanged."
        );
    }
    if input.hook_event_name != "PreToolUse"
        && let Some(session) = ledger.sessions.get_mut(&input.session_id)
        && let Some(pending) = session.restore.take()
    {
        session.completed_restore = Some(pending);
        session.seen = now;
        crate::fsx::write_json(&path(store), &serde_json::to_value(&ledger)?).context(
            "could not archive the legacy restore. It is still pending. Repair store access and confirm the archive before rollback or an older hook may switch logins",
        )?;
    }
    if input.hook_event_name == "PostToolUseFailure" {
        return Ok(None);
    }
    let current = match seat {
        Seat::Live => live(store, p)?,
        Seat::Run(name) => login(store, p, name)?,
    };
    ledger
        .sessions
        .retain(|_, s| s.restore.is_some() || now.saturating_sub(s.seen) < FORGET_MS);
    let session = ledger.sessions.entry(input.session_id.clone()).or_default();
    session.seen = now;
    if input.hook_event_name == "PostToolUse" {
        if let Some(login) = current {
            learn(&mut ledger, &input, &login.account);
        }
        save(store, &ledger);
        return Ok(None);
    }
    let slug = target(&input, session);
    save(store, &ledger);
    let Some(slug) = slug else { return Ok(None) };
    let owner = ledger.owners.get(&slug);
    if owner.is_none() && !republishes(&input) {
        return Ok(None);
    }
    let names = match owner {
        Some(id) => owner_logins(store, p, id)?,
        None => Vec::new(),
    };
    if current
        .as_ref()
        .is_some_and(|l| Some(&l.account) == owner || names.contains(&l.name))
    {
        return Ok(None);
    }
    let current = current.as_ref().map_or("the current login", |l| &l.name);
    let why = match names.as_slice() {
        [] if owner.is_none() => {
            "This file was edited by URL. Its owner is unknown. Use the original URL.".to_owned()
        }
        [] => "The login that published this artifact is unavailable.".to_owned(),
        [one] => format!("{one} published this artifact."),
        _ => format!(
            "remuda cannot tell which of {} published this artifact.",
            names.join(" and ")
        ),
    };
    let link = if page::segment(&slug) {
        format!("https://claude.ai/artifact/{slug}")
    } else {
        "URL".into()
    };
    Ok(Some(answer(
        &input,
        current,
        format!(
            "{why} For HTML pages use remuda artifact read {link} or remuda artifact update {link} FILE. Choose --account for a shared page or an ambiguous owner. Leave the active login alone."
        ),
    )))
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
            if input.tool_input.get("url").is_none() {
                if let Some(id) = r.get("artifact_id").and_then(Value::as_str) {
                    ledger.owners.insert(id.to_owned(), account.to_owned());
                }
                ledger.owners.insert(slug.clone(), account.to_owned());
            }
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
    use crate::logbook::By;
    use crate::ops::testing::*;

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
        hook(&e.store, &e.claude, Seat::Live, raw).unwrap()
    }

    fn context(v: &Option<Value>) -> &str {
        v.as_ref().unwrap()["hookSpecificOutput"]["additionalContext"]
            .as_str()
            .unwrap()
    }

    #[test]
    fn a_cross_account_republish_names_the_direct_command() {
        let e = two();
        let page = json!({"file_path": "/s/page.html"});
        let post = event(
            "PostToolUse",
            "s1",
            page.clone(),
            published("Abc", "/s/page.html"),
        );
        assert!(run(&e, &post).is_none());
        ops::switch(&e.store, &e.claude, "work", false).unwrap();

        let link = "https://claude.ai/artifact/Abc";
        for input in [
            json!({"action": "read", "url": link}),
            json!({"file_path": "/s/page.html", "url": link}),
        ] {
            let said = run(&e, &event("PreToolUse", "s1", input.clone(), Value::Null));
            assert!(context(&said).contains("perso published"), "{said:?}");
            assert!(said.unwrap()["hookSpecificOutput"]["permissionDecision"].is_null());
            assert!(run(&e, &event("PostToolUseFailure", "s1", input, Value::Null)).is_none());
        }

        let said = run(&e, &event("PreToolUse", "s1", page, Value::Null)).unwrap();
        let out = &said["hookSpecificOutput"];
        assert_eq!(out["permissionDecision"], "deny");
        let why = out["permissionDecisionReason"].as_str().unwrap();
        assert!(
            why.contains("remuda artifact update https://claude.ai/artifact/Abc FILE"),
            "{why}"
        );

        assert_eq!(active(&e), "work");
        let by_hook = crate::logbook::read(&e.store)
            .into_iter()
            .filter(|ev| ev.by == Some(By::Hook))
            .count();
        assert_eq!(by_hook, 0);
    }

    #[test]
    fn a_session_still_uses_its_own_artifacts() {
        let e = two();
        let post = event("PostToolUse", "s1", json!({}), published("P", "/p.html"));
        run(&e, &post);
        let again = event(
            "PreToolUse",
            "s1",
            json!({"file_path": "/p.html"}),
            Value::Null,
        );
        assert!(run(&e, &again).is_none());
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

        let seats = [Seat::Live, Seat::Run("perso")];
        for seat in seats {
            for (file, slug) in [("/many.html", "Many"), ("/gone.html", "Gone")] {
                let call = |input| {
                    let raw = event("PreToolUse", "s1", input, Value::Null);
                    hook(&e.store, &e.claude, seat, &raw).unwrap().unwrap()["hookSpecificOutput"]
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
    fn editing_an_unknown_shared_link_does_not_make_the_editor_its_owner() {
        let e = two();
        let update = json!({"file_path": "/copy.html", "url": "https://claude.ai/artifact/P"});
        run(
            &e,
            &event("PostToolUse", "s1", update, published("P", "/copy.html")),
        );
        assert!(load(&e.store).owners.is_empty());
        ops::switch(&e.store, &e.claude, "work", false).unwrap();
        let pre = |input| run(&e, &event("PreToolUse", "s1", input, Value::Null));
        let denied = pre(json!({"file_path":"/copy.html"})).unwrap();
        let decision = &denied["hookSpecificOutput"];
        assert_eq!(decision["permissionDecision"], "deny");
        assert!(
            decision["permissionDecisionReason"]
                .as_str()
                .unwrap()
                .contains("https://claude.ai/artifact/P")
        );
        assert!(
            pre(json!({"file_path":"/copy.html","url":"https://claude.ai/artifact/P"})).is_none()
        );
        assert!(pre(json!({"file_path":"/unrelated.html"})).is_none());
        assert_eq!(active(&e), "work");
    }

    #[test]
    fn an_update_through_a_shared_link_keeps_the_owner() {
        let e = two();
        let first = event("PostToolUse", "s1", json!({}), published("P", "/p.html"));
        run(&e, &first);
        let owner = load(&e.store).owners["P"].clone();
        ops::switch(&e.store, &e.claude, "work", false).unwrap();
        let update = json!({"file_path": "/copy.html", "url": "https://claude.ai/artifact/P"});
        let done = event("PostToolUse", "s2", update, published("P", "/copy.html"));
        run(&e, &done);
        let owners = load(&e.store).owners;
        assert_eq!((&owners["P"], &owners["id-P"]), (&owner, &owner));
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
        )
        .unwrap();
        assert!(said.is_none(), "{said:?}");

        ops::switch(&e.store, &e.claude, "work", false).unwrap();
        assert!(run(&e, &event("PreToolUse", "s2", call, Value::Null)).is_none());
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
    fn pending_legacy_restores_survive_hook_writes_without_switching() {
        let e = two();
        let pending = json!({"on":"perso","back":"work","at":1});
        crate::fsx::write_json(
            &path(&e.store),
            &json!({"sessions":{"old":{"seen":1,"restore":pending}}}),
        )
        .unwrap();
        run(
            &e,
            &event("PostToolUse", "new", json!({}), published("P", "/p.html")),
        );
        let raw = crate::fsx::read_json(&path(&e.store)).unwrap().unwrap();
        assert_eq!(raw["sessions"]["old"]["restore"], pending);
        assert_eq!(raw["owners"]["P"], id("u-perso"));
        assert_eq!(active(&e), "perso");
    }

    #[test]
    fn failed_legacy_archive_warns_before_rollback_and_can_be_retried() {
        let e = two();
        let pending = json!({"on":"perso","back":"work","at":1});
        let record = path(&e.store);
        let blocked =
            record.with_file_name(format!("..artifacts.json.remuda-{}", std::process::id()));
        for name in ["PostToolUse", "PostToolUseFailure"] {
            let original = json!({"sessions":{"s":{"restore":pending}}});
            crate::fsx::write_json(&record, &original).unwrap();
            std::fs::create_dir(&blocked).unwrap();
            let input = event(name, "s", json!({}), Value::Null);
            let err = hook(&e.store, &e.claude, Seat::Live, &input).unwrap_err();
            let warning = err.to_string();
            assert!(
                warning.contains("pending") && warning.contains("rollback"),
                "{warning}"
            );
            assert_eq!(crate::fsx::read_json(&record).unwrap(), Some(original));
            std::fs::remove_dir(&blocked).unwrap();
            run(&e, &input);
            let ledger = load(&e.store);
            assert!(ledger.sessions["s"].restore.is_none());
            assert_eq!(
                ledger.sessions["s"].completed_restore.as_ref(),
                Some(&pending)
            );
            assert_eq!(active(&e), "perso");
        }
    }

    #[test]
    fn completed_legacy_restores_cannot_replay_after_rollback() {
        let e = two();
        let pending = json!({"on":"perso","back":"work","at":1});
        crate::fsx::write_json(&path(&e.store), &json!({"sessions":{
            "done":{"restore":pending},"failed":{"restore":pending},"inflight":{"restore":pending}
        }})).unwrap();
        run(
            &e,
            &event("PostToolUse", "done", json!({}), published("P", "/p.html")),
        );
        run(
            &e,
            &event("PostToolUseFailure", "failed", json!({}), Value::Null),
        );
        let raw = crate::fsx::read_json(&path(&e.store)).unwrap().unwrap();
        for session in ["done", "failed"] {
            assert!(raw["sessions"][session].get("restore").is_none());
            assert_eq!(raw["sessions"][session]["completedRestore"], pending);
        }
        assert_eq!(raw["sessions"]["inflight"]["restore"], pending);
        assert_eq!(raw["owners"]["P"], id("u-perso"));
        assert_eq!(active(&e), "perso");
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
