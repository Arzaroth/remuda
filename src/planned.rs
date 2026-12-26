use anyhow::{Context, Result, ensure};
use clap::Subcommand;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::io::Write;
use std::path::Path;

use crate::{commands, fsx, gauge, pkce, provider::Provider, store::Store};

const FILE: &str = ".planned-resets.json";
const GRACE: i64 = 3_600_000;

#[derive(Debug, Subcommand, Deserialize)]
#[serde(tag = "action", rename_all = "lowercase", deny_unknown_fields)]
pub enum Reset {
    /// Forecast an announced refill. All logins and windows unless narrowed.
    Plan {
        provider: String,
        /// ISO timestamp with offset, or "2026-12-26 16:00 PST".
        #[arg(long)]
        at: String,
        #[arg(long)]
        login: Option<String>,
        /// weekly, session (5 hours), or the duration in minutes.
        #[arg(long)]
        window: Option<String>,
    },
    /// Show upcoming and unconfirmed resets.
    List,
    /// Remove a forecast by its ID.
    Cancel { id: String },
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Plan {
    pub id: String,
    pub provider: String,
    pub login: Option<String>,
    pub minutes: Option<u32>,
    pub at: i64,
    pub created: i64,
}

fn instant(text: &str) -> Result<i64> {
    let mut iso = text.trim().to_owned();
    for (zone, offset) in [(" PST", "-08:00"), (" PDT", "-07:00"), (" UTC", "Z")] {
        if let Some(time) = text.trim().strip_suffix(zone) {
            iso = format!("{time}{offset}");
        }
    }
    Ok(iso
        .parse::<Timestamp>()
        .context("use a date and time with a UTC offset, e.g. 2026-12-26T16:00-08:00")?
        .as_millisecond())
}

pub fn read(store: &Store, now: i64) -> Result<Vec<Plan>> {
    let Some(value) = fsx::read_json(&store.root().join(FILE))? else {
        return Ok(vec![]);
    };
    let mut plans: Vec<Plan> = serde_json::from_value(value).context("invalid planned resets")?;
    plans.retain(|p| p.at > now.saturating_sub(GRACE));
    plans.sort_by_key(|p| p.at);
    Ok(plans)
}

pub fn forecast(
    plans: &[Plan],
    usage: &mut Value,
    now: i64,
    provider: &str,
    live: Option<&crate::ops::LiveState>,
    switched_at: Option<i64>,
) {
    let active = active_name(usage, provider, live, switched_at);
    for plan in plans.iter().filter(|plan| plan.provider == provider) {
        plan.apply(usage, now, active);
    }
}

fn active_name<'a>(
    usage: &Value,
    provider: &str,
    live: Option<&'a crate::ops::LiveState>,
    switched_at: Option<i64>,
) -> Option<&'a str> {
    let crate::ops::LiveState::Stored { name, synced: true } = live? else {
        return None;
    };
    switched_at
        .is_none_or(|at| sampled_since(usage, provider, at))
        .then_some(name)
}

fn opening(w: &Value) -> Option<i64> {
    let estimated = || {
        let end = w["resetsAt"]
            .as_str()?
            .parse::<Timestamp>()
            .ok()?
            .as_millisecond();
        end.checked_sub(w["minutes"].as_i64()?.checked_mul(60_000)?)
    };
    w["openedAt"]
        .as_i64()
        .or_else(|| w["elapsedOpenedAt"].as_i64())
        .or_else(estimated)
}

fn sampled_since(usage: &Value, provider: &str, switched: i64) -> bool {
    if usage["updatedAt"].as_i64().is_none_or(|at| at < switched) {
        return false;
    }
    let asked = &usage["providers"][provider]["askedAt"];
    asked.is_null()
        || asked
            .as_str()
            .and_then(|at| at.parse::<Timestamp>().ok())
            .is_some_and(|at| at.as_millisecond() >= switched)
}

pub fn apply(
    store: &Store,
    usage: &mut Value,
    plans: &mut Vec<Plan>,
    now: i64,
    lives: &[commands::Live],
) {
    let switches = remuda_core::switches::switches(store);
    plans.retain(|plan| {
        let live = lives.iter().find(|l| l.provider.id() == plan.provider);
        let active = active_name(
            usage,
            &plan.provider,
            live.map(|l| &l.state),
            switches.get(&plan.provider).copied(),
        );
        if plan.apply(usage, now, active) {
            return true;
        }
        let provider = &usage["providers"][&plan.provider];
        plan.login.is_none()
            && store.list(&plan.provider).map_or(true, |entries| {
                entries.iter().any(|entry| {
                    provider["accounts"].get(&entry.name).is_none()
                        && (active != Some(&entry.name)
                            || !provider["windows"]
                                .as_array()
                                .into_iter()
                                .flatten()
                                .any(|w| plan.matches(w)))
                })
            })
    });
}

impl Plan {
    fn matches(&self, window: &Value) -> bool {
        self.minutes
            .is_none_or(|minutes| window["minutes"] == minutes)
    }

    fn apply(&self, usage: &mut Value, now: i64, active: Option<&str>) -> bool {
        let Some(provider) = usage
            .get_mut("providers")
            .and_then(|p| p.get_mut(&self.provider))
        else {
            return true;
        };
        let mut matched = false;
        let mut outstanding = false;
        let mut mark = |account: &mut Value| {
            let mut observed = false;
            for w in account["windows"].as_array_mut().into_iter().flatten() {
                if !self.matches(w) {
                    continue;
                }
                observed = true;
                matched = true;
                if opening(w).is_some_and(|start| start >= self.at && start <= now) {
                    continue;
                }
                outstanding = true;
                if w["plannedResets"].is_null() {
                    w["plannedResets"] = json!([]);
                }
                if let Some(times) = w["plannedResets"].as_array_mut() {
                    times.push(self.at.into());
                }
            }
            observed
        };
        let fallback = self
            .login
            .as_deref()
            .is_some_and(|name| active == Some(name) && provider["accounts"].get(name).is_none());
        if self.login.is_none() || fallback {
            mark(provider);
        }
        let mut missing = false;
        if let Some(accounts) = provider["accounts"].as_object_mut() {
            for (name, account) in accounts {
                if self.login.as_ref().is_none_or(|n| n == name) {
                    missing |= !mark(account);
                }
            }
        }
        !matched || outstanding || missing
    }
}

pub fn run(
    action: Reset,
    store: &Store,
    providers: &[&dyn Provider],
    snapshot: &Path,
    out: &mut dyn Write,
) -> Result<()> {
    let now = fsx::now_ms();
    let mut plans = read(store, now)?;
    let message = match action {
        Reset::Plan {
            provider,
            at,
            login,
            window,
        } => {
            commands::find(providers, &provider)?;
            if let Some(name) = &login {
                ensure!(
                    store.get(&provider, name)?.is_some(),
                    "no stored login {provider}/{name}"
                );
            }
            let at = instant(&at)?;
            ensure!(at > now, "the planned reset must be in the future");
            let minutes = match window.as_deref() {
                None => None,
                Some("weekly") => Some(10080),
                Some("session") => Some(300),
                Some(n) => Some(
                    n.parse::<u32>()
                        .ok()
                        .filter(|n| *n > 0)
                        .context("use weekly, session or a positive number of minutes")?,
                ),
            };
            ensure!(
                !plans.iter().any(|p| p.provider == provider
                    && p.login == login
                    && p.minutes == minutes
                    && p.at == at),
                "reset already planned"
            );
            let id = pkce::uuid()?[..13].to_owned();
            let message = format!(
                "Planned {provider} reset {} at {}",
                id,
                Timestamp::from_millisecond(at)?
            );
            plans.push(Plan {
                id,
                provider,
                login,
                minutes,
                at,
                created: now,
            });
            message
        }
        Reset::Cancel { id } => {
            let index = plans
                .iter()
                .position(|p| p.id == id)
                .context("no such planned reset")?;
            plans.remove(index);
            format!("Cancelled planned reset {id}")
        }
        Reset::List => {
            if let Some(mut usage) = gauge::read(snapshot) {
                let relevant: Vec<_> = providers
                    .iter()
                    .copied()
                    .filter(|p| {
                        usage["providers"][p.id()]["windows"]
                            .as_array()
                            .is_some_and(|w| !w.is_empty())
                            && plans
                                .iter()
                                .any(|plan| plan.at <= now && plan.provider == p.id())
                    })
                    .collect();
                let lives = commands::sync_all(store, &relevant)?;
                apply(store, &mut usage, &mut plans, now, &lives);
            }
            for p in plans {
                writeln!(
                    out,
                    "{}  {}  {}  {}  {}  {}",
                    p.id,
                    p.provider,
                    p.login.as_deref().unwrap_or("all logins"),
                    p.minutes.map_or("all windows".into(), |m| format!("{m}m")),
                    Timestamp::from_millisecond(p.at)?,
                    if p.at <= now {
                        "awaiting reset confirmation"
                    } else {
                        "planned"
                    }
                )?;
            }
            return Ok(());
        }
    };
    fsx::write_json(&store.root().join(FILE), &serde_json::to_value(plans)?)?;
    gauge::nudge(snapshot);
    writeln!(out, "{message}")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auto::{Figures, figures};

    #[test]
    fn a_reported_opening_wins_over_a_shifted_deadline() {
        let w = json!({"minutes":300, "openedAt":1000, "resetsAt":"1970-01-01T05:10:00Z"});
        assert_eq!(opening(&w), Some(1000));
    }

    #[test]
    fn elapsed_short_windows_keep_confirmation_without_reopening_quota() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::open(tmp.path());
        let snapshot = tmp.path().join("usage.json");
        let now = fsx::now_ms();
        let minute = 60_000;
        let ts = |ago| {
            Timestamp::from_millisecond(now - ago * minute)
                .unwrap()
                .to_string()
        };
        for (opened, pending) in [(Some(18), false), (None, false), (Some(25), true)] {
            fsx::write_json(&snapshot, &json!({
                "meta":{"schemaVersion":2,"updatedAtMs":now},
                "payloads":[{"provider":"claude","credential":"work","usage":{
                    "primary":{"usedPercent":70,"windowMinutes":15,"openedAt":opened.map(ts),"resetsAt":ts(3)}
                }}]
            })).unwrap();
            let mut usage = gauge::read(&snapshot).unwrap();
            let mut plans = vec![Plan {
                id: "short".into(),
                provider: "claude".into(),
                login: Some("work".into()),
                minutes: Some(15),
                at: now - 20 * minute,
                created: now - 30 * minute,
            }];
            apply(&store, &mut usage, &mut plans, now, &[]);
            assert_eq!(!plans.is_empty(), pending);
            let w = &usage["providers"]["claude"]["accounts"]["work"]["windows"][0];
            assert_eq!(w["usedPercent"], 0);
            assert!(w["openedAt"].is_null() && w["resetsAt"].is_null());
        }
    }

    #[test]
    fn only_observed_openings_confirm_a_planned_reset() {
        let now = Timestamp::now();
        let ms = now.as_millisecond();
        let week = 10080 * 60_000;
        let window = |start| json!({"minutes":10080,"usedPercent":100,"resetsAt":Timestamp::from_millisecond(start+week).unwrap().to_string()});
        let mut usage = json!({"providers":{"codex":{"accounts":{
            "work":{"windows":[window(ms-GRACE),{"minutes":300,"usedPercent":15}]},
            "home":{"windows":[window(ms-GRACE)]}}}}});
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::open(tmp.path());
        let plan = |at| json!({"id":"test","provider":"codex","login":"work","minutes":10080,"at":at,"created":ms-2*GRACE});
        fsx::write_json(
            &store.root().join(FILE),
            &json!([plan(ms + GRACE), plan(ms - 1000), plan(ms - GRACE)]),
        )
        .unwrap();
        let mut plans = read(&store, ms).unwrap();
        assert_eq!(plans.len(), 2);
        apply(&store, &mut usage, &mut plans, ms, &[]);
        let accounts = &usage["providers"]["codex"]["accounts"];
        assert_eq!(
            accounts["work"]["windows"][0]["plannedResets"],
            json!([ms - 1000, ms + GRACE])
        );
        assert!(accounts["work"]["windows"][1]["plannedResets"].is_null());
        assert!(accounts["home"]["windows"][0]["plannedResets"].is_null());
        let seen = figures(Some(&usage), "codex", None, None, now).unwrap();
        let Figures::Known(w) = &seen["work"] else {
            panic!()
        };
        assert_eq!(w[0].used, 100);
        assert_eq!(w[0].planned_at.unwrap().as_millisecond(), ms + GRACE);
        usage["providers"]["codex"]["accounts"]["work"]["windows"][0] = window(ms);
        apply(&store, &mut usage, &mut plans, ms, &[]);
        assert_eq!(plans.len(), 1);
        assert_eq!(plans[0].at, ms + GRACE);
    }
}
