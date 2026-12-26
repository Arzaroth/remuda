use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::{Provider, Store, child, commands, fsx, ops};

pub(crate) const DAY: i64 = 86_400_000;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub(crate) enum Stage {
    Week,
    ThreeDays,
    Tomorrow,
    Required,
}

impl Stage {
    pub(crate) fn for_login(required: bool, deadline: Option<i64>, now: i64) -> Option<Self> {
        if required {
            return Some(Self::Required);
        }
        let left = deadline?.saturating_sub(now);
        match left {
            ..=0 => Some(Self::Required),
            n if n <= DAY => Some(Self::Tomorrow),
            n if n <= 3 * DAY => Some(Self::ThreeDays),
            n if n <= 7 * DAY => Some(Self::Week),
            _ => None,
        }
    }

    pub(crate) fn reason(self) -> &'static str {
        match self {
            Self::Week => "sign-in ends within a week",
            Self::ThreeDays => "sign-in ends within 3 days",
            Self::Tomorrow => "sign-in ends within 24 hours",
            Self::Required => "needs sign-in",
        }
    }
}

#[derive(PartialEq, Serialize, Deserialize)]
struct Sent {
    captured: i64,
    stage: Stage,
}

struct Notices {
    path: PathBuf,
    checked: Vec<String>,
    due: BTreeMap<String, (Sent, String)>,
}

pub fn local(store: &Store, providers: &[&dyn Provider], usable: &[String]) {
    deliver_local(store, providers, usable, fsx::now_ms, desktop);
}

fn deliver_local(
    store: &Store,
    providers: &[&dyn Provider],
    usable: &[String],
    clock: impl FnOnce() -> i64,
    show: impl Fn(&str, &str) -> bool,
) {
    let path = store.root().join(".sign-in-notices.json");
    let Ok(_delivery) = fsx::lock_file(&path.with_extension("lock")) else {
        return;
    };
    let Ok(snapshot) = store.lock() else {
        return;
    };
    let now = clock();
    let mut notices = Notices {
        path,
        checked: vec![],
        due: BTreeMap::new(),
    };
    for &p in providers {
        if !usable.iter().any(|id| id == p.id()) {
            continue;
        }
        let Ok(entries) = store.list(p.id()) else {
            continue;
        };
        notices.checked.push(format!("{}/", p.id()));
        for e in entries {
            if let Some(stage) = Stage::for_login(
                ops::needs_sign_in(store, p, &e, now),
                p.refresh_expires_at(&e.creds),
                now,
            ) {
                let sent = Sent {
                    captured: e.meta.captured_at,
                    stage,
                };
                notices
                    .due
                    .insert(e.qualified(), (sent, commands::sign_in_command(p, &e.name)));
            }
        }
    }
    drop(snapshot);
    notices.deliver(show);
}

impl Notices {
    fn deliver(self, show: impl Fn(&str, &str) -> bool) {
        if self.due.is_empty() && !self.path.exists() {
            return;
        }
        let mut sent: BTreeMap<String, Sent> = fsx::read_record(&self.path).unwrap_or_default();
        let count = sent.len();
        sent.retain(|name, _| {
            self.due.contains_key(name)
                || !self.checked.iter().any(|prefix| name.starts_with(prefix))
        });
        let mut changed = sent.len() != count;
        for (name, (next, command)) in self.due {
            if sent
                .get(&name)
                .is_some_and(|last| last.captured == next.captured && last.stage >= next.stage)
            {
                continue;
            }
            if !show(
                &format!("Remuda · {name} {}", next.stage.reason()),
                &command,
            ) {
                break;
            }
            sent.insert(name, next);
            changed = true;
        }
        if changed {
            fsx::write_record(&self.path, &sent, "sign-in notifications");
        }
    }
}

pub(crate) fn desktop(title: &str, body: &str) -> bool {
    #[cfg(target_os = "macos")]
    let (program, args) = (
        "/usr/bin/osascript",
        &[
            "-e",
            "on run argv\ndisplay notification (item 2 of argv) with title (item 1 of argv)\nend run",
            title,
            body,
        ][..],
    );
    #[cfg(not(target_os = "macos"))]
    let (program, args) = ("notify-send", &["--app-name=Remuda", "--", title, body][..]);

    #[cfg(debug_assertions)]
    let program = if std::env::var_os("REMUDA_TEST_CLAUDE_API").is_some() {
        let Some(fake) = std::env::var_os("REMUDA_TEST_NOTIFY") else {
            return false;
        };
        PathBuf::from(fake)
    } else {
        PathBuf::from(program)
    };
    child::run(
        "desktop notification",
        Path::new(&program),
        args,
        Duration::from_secs(3),
        4096,
    )
    .is_ok_and(|result| result.ok)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::testing::{OFFLINE, env};
    use serde_json::json;
    use std::cell::RefCell;

    #[test]
    fn reminders_follow_the_deadline_and_reset_after_sign_in() {
        let e = env(&OFFLINE);
        let now = fsx::now_ms();
        e.stored("work", "u-work", DAY);
        let mut work = e.store.get("claude", "work").unwrap().unwrap();
        work.creds[crate::claude::OAUTH_KEY]["refreshTokenExpiresAt"] = json!(now + 8 * DAY);
        e.store.save(&work).unwrap();
        let delivered = RefCell::new(Vec::new());
        let tick = |day, usable: &[String], success| {
            deliver_local(
                &e.store,
                &[&e.claude],
                usable,
                || now + day * DAY,
                |title, body| {
                    assert_eq!(body, "remuda login work");
                    if success {
                        delivered.borrow_mut().push(title.to_string());
                    }
                    success
                },
            );
        };
        let cli = &["claude".into()];
        tick(0, cli, true);
        tick(1, cli, false);
        assert!(delivered.borrow().is_empty());
        tick(1, cli, true);
        tick(2, &[], true);
        tick(3, cli, true);
        tick(5, cli, true);
        tick(7, cli, true);
        tick(8, cli, true);
        tick(9, cli, true);
        assert_eq!(
            *delivered.borrow(),
            [
                "Remuda · claude/work sign-in ends within a week",
                "Remuda · claude/work sign-in ends within 3 days",
                "Remuda · claude/work sign-in ends within 24 hours",
                "Remuda · claude/work needs sign-in",
            ]
        );
        work.meta.captured_at += 1;
        work.creds[crate::claude::OAUTH_KEY]["refreshTokenExpiresAt"] = json!(now + 10 * DAY);
        e.store.save(&work).unwrap();
        tick(9, cli, true);
        assert_eq!(delivered.borrow().len(), 5);
        assert!(delivered.borrow().last().unwrap().ends_with("24 hours"));
        e.stored("work", "u-work", DAY);
        tick(9, cli, true);
        let path = e.store.root().join(".sign-in-notices.json");
        assert_eq!(fsx::read_json(&path).unwrap().unwrap(), json!({}));
    }

    #[test]
    fn reminder_lock_spans_snapshot_and_delivery_but_store_lock_does_not() {
        let e = env(&OFFLINE);
        let now = fsx::now_ms();
        e.stored("work", "u-work", DAY);
        let mut work = e.store.get("claude", "work").unwrap().unwrap();
        work.creds[crate::claude::OAUTH_KEY]["refreshTokenExpiresAt"] = json!(now - 1);
        e.store.save(&work).unwrap();
        let check_lock = || {
            let lock = std::fs::File::open(e.store.root().join(".sign-in-notices.lock")).unwrap();
            assert!(matches!(
                lock.try_lock(),
                Err(std::fs::TryLockError::WouldBlock)
            ));
        };
        let cli = &["claude".into()];
        deliver_local(
            &e.store,
            &[&e.claude],
            cli,
            || {
                check_lock();
                now
            },
            |_, _| {
                check_lock();
                assert!(
                    fsx::lock_within(e.store.root(), Duration::ZERO)
                        .unwrap()
                        .is_some()
                );
                true
            },
        );
        deliver_local(
            &e.store,
            &[&e.claude],
            cli,
            || now,
            |_, _| panic!("duplicate"),
        );
        assert!(e.store.root().join(".sign-in-notices.json").exists());
    }

    #[test]
    fn a_refusal_needs_no_known_deadline() {
        assert!(Stage::for_login(false, None, 0).is_none());
        assert!(Stage::for_login(true, None, 0) == Some(Stage::Required));
        assert!(Stage::for_login(true, Some(30 * DAY), 0) == Some(Stage::Required));
    }
}
