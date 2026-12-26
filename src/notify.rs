use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::{Provider, Store, child, commands, fsx, ops};

const DAY: i64 = 86_400_000;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
enum Stage {
    Week,
    ThreeDays,
    Tomorrow,
    Required,
}

impl Stage {
    fn for_login(required: bool, deadline: Option<i64>, now: i64) -> Option<Self> {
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

    fn reason(self) -> &'static str {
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

pub struct Notices {
    path: PathBuf,
    checked: Vec<String>,
    due: BTreeMap<String, (Sent, String)>,
}

pub fn local(store: &Store, providers: &[&dyn Provider], usable: &[String], now: i64) -> Notices {
    let mut notices = Notices {
        path: store.root().join(".sign-in-notices.json"),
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
    notices
}

impl Notices {
    pub fn send(self) {
        self.deliver(desktop);
    }

    fn deliver(self, show: impl Fn(&str, &str) -> bool) {
        if self.due.is_empty() && !self.path.exists() {
            return;
        }
        let Ok(_lock) = fsx::lock_file(&self.path.with_extension("lock")) else {
            return;
        };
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

fn desktop(title: &str, body: &str) -> bool {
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
