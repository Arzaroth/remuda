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

pub fn forecast(store: &Store, snapshot: &Path) -> Option<Value> {
    let now = fsx::now_ms();
    let mut usage = gauge::read(snapshot)?;
    let mut plans = read(store, now).unwrap_or_default();
    apply(&mut usage, &mut plans, now);
    Some(usage)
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
    w["openedAt"].as_i64().max(estimated())
}

pub fn apply(usage: &mut Value, plans: &mut Vec<Plan>, now: i64) {
    plans.retain(|plan| {
        let Some(provider) = usage
            .get_mut("providers")
            .and_then(|p| p.get_mut(&plan.provider))
        else {
            return true;
        };
        let mut matched = false;
        let mut outstanding = false;
        let mut mark = |account: &mut Value| {
            for w in account["windows"].as_array_mut().into_iter().flatten() {
                if plan.minutes.is_some_and(|m| w["minutes"] != m) {
                    continue;
                }
                matched = true;
                if opening(w).is_some_and(|start| start >= plan.at && start <= now) {
                    continue;
                }
                outstanding = true;
                if w["plannedResets"].is_null() {
                    w["plannedResets"] = json!([]);
                }
                if let Some(times) = w["plannedResets"].as_array_mut() {
                    times.push(plan.at.into());
                }
            }
        };
        if plan.login.is_none() {
            mark(provider)
        }
        if let Some(accounts) = provider["accounts"].as_object_mut() {
            for (name, account) in accounts {
                if plan.login.as_ref().is_none_or(|n| n == name) {
                    mark(account)
                }
            }
        }
        !matched || outstanding
    });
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
                apply(&mut usage, &mut plans, now);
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
