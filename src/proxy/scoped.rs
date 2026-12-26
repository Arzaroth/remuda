//! A scoped key can only name its alias. Each attempt rechecks the key,
//! both grants and the actual account. It never leases a refresh token.
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use super::{Inference, settings};
use crate::{
    fsx::now_ms,
    routing, session,
    store::{Entry, Store},
};
use remuda_proxy::{Feedback, Format, Refusal, RouteRequest, Selection};

#[derive(Default)]
pub struct Memory {
    until: Mutex<BTreeMap<(String, String), Instant>>,
    preferred: Mutex<BTreeMap<String, (String, String, Instant)>>,
}

pub struct Router<'a> {
    pub store: &'a Store,
    pub config: &'a Path,
    pub snapshot: &'a Path,
    pub memory: &'a Memory,
    pub settings: settings::File,
}

struct Candidate<'a> {
    provider: &'a (dyn Inference + 'static),
    entry: Entry,
    choice: Choice,
}

#[derive(PartialEq)]
struct Choice {
    target: String,
    account: String,
    affinity: Option<String>,
}

fn refuse(status: u16, message: &str) -> Refusal {
    Refusal {
        status,
        message: message.into(),
        retry_after_secs: None,
    }
}

fn unavailable() -> Refusal {
    refuse(503, "no permitted route is available")
}
fn forbidden() -> Refusal {
    refuse(403, "model outside key scope")
}

pub fn visible_logins(
    store: &Store,
    scope: Option<&settings::Scope>,
    providers: &[Box<dyn Inference>],
    selection: Option<&str>,
) -> Result<Vec<Entry>, Refusal> {
    let entries = |provider: &str| -> Result<Vec<Entry>, Refusal> {
        match selection {
            Some(name) => Ok(store
                .get(provider, name)
                .map_err(|_| forbidden())?
                .into_iter()
                .collect()),
            None => store.list_checked(provider).map_err(|_| unavailable()),
        }
    };
    let rules = scope
        .map(|_| routing::load(store).map(|(rules, _)| rules))
        .transpose()
        .map_err(|_| unavailable())?;
    let mut visible = Vec::new();
    for p in providers {
        let Some((rules, scope)) = rules.as_ref().zip(scope) else {
            visible.extend(entries(p.id())?);
            continue;
        };
        let mut grants = Vec::new();
        for name in &scope.aliases {
            let alias = rules
                .aliases
                .iter()
                .find(|a| a.name == *name)
                .ok_or_else(forbidden)?;
            let grant = rules
                .grants(&[&alias.policy, &scope.policy])
                .map_err(|_| forbidden())?;
            if grant.permits_provider(p.id())
                && alias.targets().iter().any(|target| {
                    target
                        .split_once('/')
                        .is_some_and(|(id, model)| id == p.id() && !p.formats(model).is_empty())
                })
            {
                grants.push(grant);
            }
        }
        if grants.is_empty() {
            continue;
        }
        for entry in entries(p.id())? {
            let account = routing::Account::from(&entry);
            if grants.iter().any(|grant| grant.permits_account(&account)) {
                visible.push(entry);
            }
        }
    }
    Ok(visible)
}

impl<'a> Router<'a> {
    pub fn choose(
        self,
        providers: Vec<&'a (dyn Inference + 'static)>,
        request: RouteRequest<'_>,
    ) -> Result<Selection<'a, dyn Inference>, Refusal> {
        let checked = self.candidate(&providers, &request)?;
        // A provider profile request may block. Do not hold up key revocation,
        // refresh or policy edits while it runs.
        checked
            .entry
            .confirm_identity(checked.provider, &checked.entry.creds)
            .map_err(|_| refuse(401, "upstream login expired or unverified"))?;
        let Candidate {
            provider,
            entry,
            choice,
        } = self.candidate(&providers, &request)?;
        if choice != checked.choice
            || entry.name != checked.entry.name
            || entry.creds != checked.entry.creds
        {
            return Err(unavailable());
        }
        let memory = self.memory;
        Ok(Selection {
            provider,
            model: choice
                .target
                .split_once('/')
                .ok_or_else(forbidden)?
                .1
                .into(),
            login: entry.creds,
            account_id: entry.meta.account_id,
            name: entry.name,
            feedback: Box::new(move |feedback| match feedback {
                Feedback::Temporary { retry_after_secs } => {
                    memory.cooldown(&choice, retry_after_secs.unwrap_or(60))
                }
                Feedback::Accepted => memory.remember(&choice),
            }),
        })
    }

    fn candidate(
        &self,
        providers: &[&'a (dyn Inference + 'static)],
        request: &RouteRequest<'_>,
    ) -> Result<Candidate<'a>, Refusal> {
        let _lock = self.store.lock().map_err(|_| unavailable())?;
        let settings = self.settings.read().map_err(|_| forbidden())?;
        let key = settings
            .matching(request.presented().ok_or_else(forbidden)?)
            .ok_or_else(forbidden)?;
        let scope = key.scope.as_ref().ok_or_else(forbidden)?;
        if !settings.enabled
            || key.id != request.key_id
            || !scope.aliases.iter().any(|a| a == request.alias)
        {
            return Err(forbidden());
        }
        let (rules, version) = routing::load(self.store).map_err(|_| unavailable())?;
        let alias = rules
            .aliases
            .iter()
            .find(|a| a.name == request.alias)
            .ok_or_else(forbidden)?;
        let policies = [alias.policy.as_str(), scope.policy.as_str()];
        let grants = rules.grants(&policies).map_err(|_| forbidden())?;
        let affinity = request
            .head
            .header("x-remuda-review")
            .filter(|s| !s.is_empty() && s.len() <= 256)
            .map(|s| {
                inferfolio::credentials::digest(format!("{}/{version}/{s}", key.id).as_bytes())
            });
        let now = Instant::now();
        let preferred = affinity
            .as_ref()
            .and_then(|k| self.memory.preferred.lock().ok()?.get(k).cloned())
            .filter(|(_, _, until)| *until > now);
        let mut order = alias.targets();
        order.sort_by_key(|target| !preferred.as_ref().is_some_and(|(m, _, _)| m == target));
        for target in &order {
            if request.attempted.contains(target) {
                continue;
            }
            let (provider, model) = target.split_once('/').ok_or_else(forbidden)?;
            if !grants.permits_provider(provider) {
                continue;
            }
            let Some(p) = providers.iter().copied().find(|p| p.id() == provider) else {
                continue;
            };
            let formats = p.formats(model);
            if formats.is_empty() || (request.count_tokens && !formats.contains(&Format::Messages))
            {
                continue;
            }
            // Scoped requests never sync or heal a provider. Those operations
            // can rotate unrelated credentials and belong to the store owner.
            let mut entries = self.store.list(provider).map_err(|_| unavailable())?;
            let at = now_ms();
            entries.retain(|entry| p.expires_at(&entry.creds).is_none_or(|t| t > at));
            let mut inputs = routing::Inputs::from_entries(
                self.store,
                provider,
                self.config,
                self.snapshot,
                &entries,
            )
            .map_err(|_| unavailable())?;
            {
                let cooldown = self.memory.until.lock().map_err(|_| unavailable())?;
                inputs.retain(|a| {
                    !session::in_use(self.store, provider, &a.name)
                        && !cooldown
                            .get(&(a.id.clone(), target.clone()))
                            .is_some_and(|t| *t > now)
                });
            }
            let choose = |login| {
                rules
                    .decide(provider, &inputs, &policies, login)
                    .map_err(|_| unavailable())
            };
            let mut decision = choose(None)?;
            if let Some((m, identity, _)) = &preferred
                && m == target
                && let Some(name) = inputs.login(identity)
                && let Some(selected) = choose(Some(name))?.selected
            {
                decision.selected = Some(selected);
            }
            let Some(name) = decision.selected else {
                continue;
            };
            let entry = entries
                .into_iter()
                .find(|e| e.name == name)
                .ok_or_else(unavailable)?;
            let choice = Choice {
                target: target.clone(),
                account: routing::Account::from(&entry).id,
                affinity,
            };
            return Ok(Candidate {
                provider: p,
                entry,
                choice,
            });
        }
        Err(unavailable())
    }
}

impl Memory {
    /// Each account and target still cooling down, and for how much longer.
    pub fn resting(&self) -> Vec<(String, String, Duration)> {
        let now = Instant::now();
        self.until
            .lock()
            .map(|until| {
                until
                    .iter()
                    .filter(|(_, t)| **t > now)
                    .map(|((account, target), t)| (account.clone(), target.clone(), *t - now))
                    .collect()
            })
            .unwrap_or_default()
    }

    #[cfg(test)]
    pub(crate) fn preference_count(&self) -> usize {
        self.preferred.lock().unwrap().len()
    }

    fn cooldown(&self, choice: &Choice, seconds: u64) {
        if let Ok(mut until) = self.until.lock() {
            let now = Instant::now();
            until.retain(|_, t| *t > now);
            let deadline = now + Duration::from_secs(seconds.clamp(1, 86400));
            until
                .entry((choice.account.clone(), choice.target.clone()))
                .and_modify(|t| *t = (*t).max(deadline))
                .or_insert(deadline);
        }
    }

    fn remember(&self, choice: &Choice) {
        if let Some(key) = &choice.affinity
            && let Ok(mut map) = self.preferred.lock()
        {
            let now = Instant::now();
            map.retain(|_, (_, _, until)| *until > now);
            if map.len() < 1024 || map.contains_key(key) {
                map.insert(
                    key.clone(),
                    (
                        choice.target.clone(),
                        choice.account.clone(),
                        now + Duration::from_secs(3600),
                    ),
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn affinity_can_change_at_capacity() {
        let memory = Memory::default();
        let choice = |i: usize, target: &str| Choice {
            target: target.into(),
            account: "seat".into(),
            affinity: Some(i.to_string()),
        };
        for i in 0..=1024 {
            memory.remember(&choice(i, "first"));
        }
        memory.remember(&choice(0, "second"));
        let map = memory.preferred.lock().unwrap();
        assert_eq!(map.len(), 1024);
        assert_eq!(map["0"].0, "second");
        assert!(!map.contains_key("1024"));
    }

    #[test]
    fn concurrent_failures_cannot_shorten_a_cooldown() {
        let memory = Memory::default();
        let choice = Choice {
            target: "claude/model".into(),
            account: "seat".into(),
            affinity: None,
        };
        memory.cooldown(&choice, 3600);
        let before = memory.until.lock().unwrap().clone();
        memory.cooldown(&choice, 1);
        assert_eq!(*memory.until.lock().unwrap(), before);
        let rests = memory.resting();
        assert_eq!((rests.len(), rests[0].1.as_str()), (1, "claude/model"));
        assert!(rests[0].2 > Duration::from_secs(3590) && rests[0].2 <= Duration::from_secs(3600));
    }

    #[test]
    fn a_rest_that_is_over_is_not_told() {
        let memory = Memory::default();
        memory.until.lock().unwrap().insert(
            ("seat".into(), "claude/model".into()),
            Instant::now() - Duration::from_millis(1),
        );
        assert!(memory.resting().is_empty());
    }
}
