use std::collections::BTreeMap;

use serde_json::{Value, json};

use super::App;
use crate::fsx::now_ms;
use crate::routing::Account;

impl App {
    /// The attempts after the `after`th, by key name, and the logins the
    /// proxy lets rest right now. `since` tells one run of `serve` from
    /// the next, which counts from one again.
    pub(super) fn traffic(&self, after: u64) -> Value {
        let keys: BTreeMap<String, String> = self
            .proxy_file()
            .read()
            .map(|s| s.keys.into_iter().map(|k| (k.id, k.name)).collect())
            .unwrap_or_default();
        let mut tries = self.traffic.after(after);
        for t in &mut tries {
            t.key = t.key.as_ref().and_then(|id| keys.get(id).cloned());
        }
        json!({
            "since": self.traffic.since(),
            "now": now_ms(),
            "tries": tries,
            "rests": self.rests(),
        })
    }

    fn rests(&self) -> Vec<Value> {
        let mut stored = BTreeMap::new();
        self.routes
            .resting()
            .into_iter()
            .filter_map(|(account, target, left)| {
                let (provider, model) = target.split_once('/')?;
                let entry = stored
                    .entry(provider.to_owned())
                    .or_insert_with(|| self.store.list(provider).unwrap_or_default())
                    .iter()
                    .find(|e| Account::from(e).id == account)?;
                Some(json!({
                    "provider": provider,
                    "model": model,
                    "account": entry.meta.account_id,
                    "login": entry.name,
                    "ms": u64::try_from(left.as_millis()).unwrap_or(u64::MAX),
                }))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests;
