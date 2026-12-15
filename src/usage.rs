//! The page's Usage tab: what was spent, from TokenGauge, and what the proxy
//! answered, from its request log. remuda prices nothing itself: the spend is
//! `tokengauge --usage-json` as TokenGauge printed it, so the page and the
//! panel can never price a token two ways.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use inferfolio::usage::export::{self, UsageExport};
use inferfolio::usage::ledger::{self, Entry as Line};
use inferfolio::usage::requests::{self, Outcome};
use inferfolio::usage::{TokenCounts, account_digest};
use serde::Serialize;
use serde_json::{Value, json};

use crate::provider::Provider;
use crate::store::Store;

/// How long TokenGauge gets to print its export, and how much of it is read.
const WAIT: Duration = Duration::from_secs(10);
const MAX_EXPORT: u64 = 32 << 20;

/// The first local day of a range `days` long that ends today.
fn first_day(days: u32) -> String {
    let today = jiff::Zoned::now().date();
    today
        .checked_sub(jiff::Span::new().days(i64::from(days.max(1)) - 1))
        .unwrap_or(today)
        .to_string()
}

/// The digest a Claude login's spend and weeks were recorded under before
/// logins were keyed on their organization, to the login's own digest, for
/// each account only one stored login holds. None while a stored login
/// cannot be read or its sidecar does not vouch for its credentials, since
/// it may hold the same account.
pub fn aliases(store: &Store, providers: &[&dyn Provider]) -> HashMap<String, String> {
    let mut own = HashSet::new();
    let mut by_account: HashMap<String, Vec<String>> = HashMap::new();
    for p in providers.iter().filter(|p| p.id() == "claude") {
        let entries = store.list(p.id()).unwrap_or_default();
        let Ok(dir) = std::fs::read_dir(store.root().join(p.id())) else {
            return HashMap::new();
        };
        if entries.len() < inferfolio::credentials::names(dir).len()
            || entries.iter().any(|e| !e.verified)
        {
            return HashMap::new();
        }
        for entry in entries {
            let digest = account_digest(&entry.meta.account_id);
            let account = inferfolio::accounts::claude_account(&entry.meta.account_id);
            by_account
                .entry(account_digest(account))
                .or_default()
                .push(digest.clone());
            own.insert(digest);
        }
    }
    by_account
        .into_iter()
        .filter(|(bare, logins)| logins.len() == 1 && !own.contains(bare))
        .map(|(bare, mut logins)| (bare, logins.remove(0)))
        .collect()
}

/// Every stored login by the digest TokenGauge names it with, then a Claude
/// login by the digest of its bare account too when that account is not one
/// of `aliases`, then each removed one by the last name the ledger wrote down
/// for it.
pub fn logins(
    store: &Store,
    providers: &[&dyn Provider],
    aliases: &HashMap<String, String>,
) -> Value {
    let mut out = serde_json::Map::new();
    for p in providers {
        for entry in store.list(p.id()).unwrap_or_default() {
            out.insert(
                account_digest(&entry.meta.account_id),
                json!({"provider": p.id(), "name": entry.name, "label": entry.meta.label}),
            );
        }
    }
    for p in providers.iter().filter(|p| p.id() == "claude") {
        for entry in store.list(p.id()).unwrap_or_default() {
            let account =
                account_digest(inferfolio::accounts::claude_account(&entry.meta.account_id));
            if !aliases.contains_key(&account) {
                out.entry(account).or_insert_with(
                    || json!({"provider": p.id(), "name": entry.name, "label": entry.meta.label}),
                );
            }
        }
    }
    let mut removed = serde_json::Map::new();
    for line in ledger::read(store.root()).unwrap_or_default() {
        let (provider, account_id, name) = match &line {
            Line::Live {
                provider,
                account_id: Some(account_id),
                name: Some(name),
                ..
            }
            | Line::Run {
                provider,
                account_id,
                name: Some(name),
                ..
            } => (provider, account_id, name),
            _ => continue,
        };
        let digest = account_digest(account_id);
        if providers.iter().any(|p| p.id() == provider)
            && !out.contains_key(&digest)
            && !aliases.contains_key(&digest)
        {
            removed.insert(
                digest,
                json!({"provider": provider, "name": name, "removed": true}),
            );
        }
    }
    out.extend(removed);
    Value::Object(out)
}

/// The spend recorded under an alias, moved to the login it names.
pub fn merge_aliases(export: &mut UsageExport, aliases: &HashMap<String, String>) {
    for row in &mut export.rows {
        if let Some(own) = row.login.as_ref().and_then(|l| aliases.get(l)) {
            row.login = Some(own.clone());
        }
    }
}

/// `tokengauge --usage-json --since <first day>`, parsed; with `by_hour`, a
/// row per hour, or per day from a TokenGauge older than `--by-hour`.
pub fn spend(tokengauge: Option<&Path>, days: u32, by_hour: bool) -> Result<UsageExport> {
    let program = tokengauge.context("TokenGauge is not installed")?;
    let since = first_day(days);
    let mut args = vec![export::FLAG, export::SINCE, &since];
    if by_hour {
        args.push(export::BY_HOUR);
    }
    let ran = crate::child::run("TokenGauge", program, &args, WAIT, MAX_EXPORT)?;
    if !ran.ok {
        let said = ran.said();
        if by_hour && said.contains(export::BY_HOUR) {
            return spend(tokengauge, days, false);
        }
        bail!(
            "TokenGauge could not export its usage{}",
            if said.contains("--usage-json") || said.is_empty() {
                ": it needs 0.52.0 or later".to_owned()
            } else {
                format!(": {said}")
            }
        );
    }
    Ok(UsageExport::parse(&ran.out)?)
}

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct Group {
    requests: u64,
    tokens: TokenCounts,
    reasoning: u64,
    latency_ms: u64,
    /// The time from the first byte to the last, over the answers that had
    /// both, and the output tokens those answers wrote.
    generating_ms: u64,
    generated: u64,
}

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Key {
    at: i64,
    provider: String,
    model: String,
    login: Option<String>,
    key: Option<String>,
    outcome: &'static str,
}

/// Every time zone sits a whole number of quarter hours from UTC, so no
/// bucket this wide crosses a local midnight the page splits days at.
const BUCKET_MS: i64 = 900_000;

/// The proxy's requests over the last `days`, summed per quarter hour, provider,
/// model, login, key and outcome: small enough for the page to filter and
/// sum again however it is asked.
pub fn proxied(store: &Store, keys: &BTreeMap<String, String>, days: u32) -> Result<Value> {
    let since = jiff::Zoned::now()
        .start_of_day()?
        .checked_sub(jiff::Span::new().days(i64::from(days.max(1)) - 1))?
        .timestamp()
        .as_millisecond();
    let mut groups: BTreeMap<Key, Group> = BTreeMap::new();
    for r in requests::read(store.root())? {
        if r.at < since {
            continue;
        }
        let key = Key {
            at: r.at - r.at.rem_euclid(BUCKET_MS),
            provider: r.provider.clone(),
            model: r.model.clone(),
            login: r.name.clone(),
            key: r
                .key
                .as_ref()
                .map(|id| keys.get(id).cloned().unwrap_or_else(|| id.clone())),
            outcome: match r.outcome {
                Outcome::Ok => "ok",
                Outcome::Failed => "failed",
                Outcome::Canceled => "canceled",
            },
        };
        let g = groups.entry(key).or_default();
        g.requests += 1;
        g.tokens.add(&r.tokens);
        g.reasoning += r.reasoning;
        g.latency_ms += r.latency_ms;
        if let Some(first) = r.first_byte_ms.filter(|_| r.tokens.output > 0) {
            g.generating_ms += r.latency_ms.saturating_sub(first);
            g.generated += r.tokens.output;
        }
    }
    let rows: Vec<Value> = groups
        .into_iter()
        .map(|(k, g)| {
            let mut row = serde_json::to_value(g).unwrap_or_default();
            row["at"] = json!(k.at);
            row["provider"] = json!(k.provider);
            row["model"] = json!(k.model);
            row["login"] = json!(k.login);
            row["key"] = json!(k.key);
            row["outcome"] = json!(k.outcome);
            row
        })
        .collect();
    Ok(json!({ "since": since, "rows": rows }))
}
