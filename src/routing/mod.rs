//! Central permissions for launches and scoped proxy requests. Only the
//! adapters read files. Selection never receives a credential or writes state.
pub mod launch;
mod project;
pub use project::Project;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use anyhow::{Context, Result, ensure};
use jiff::Zoned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::auto::{self, Figures};
use crate::config::{self, Config};
use crate::provider::Provider;
use crate::store::{Entry, Store, validate_name};
use crate::{fsx, pins};
use inferfolio::credentials::digest;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Routing {
    pub groups: Vec<Group>,
    pub policies: Vec<Policy>,
    pub projects: Vec<project::Rule>,
    pub aliases: Vec<Alias>,
    pub unmatched: Unmatched,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Unmatched {
    #[default]
    Deny,
    Unmanaged,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Group {
    pub name: String,
    pub accounts: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Policy {
    pub name: String,
    pub accounts: Vec<String>,
    pub groups: Vec<String>,
    pub use_auto: bool,
    pub require_quota: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Alias {
    pub name: String,
    pub policy: String,
    pub models: Vec<String>,
    /// The alias is the model's own name, sent to the provider its prefix
    /// names.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub passthrough: bool,
}

impl Alias {
    /// `provider/model` targets in fallback order.
    pub fn targets(&self) -> Vec<String> {
        if !self.passthrough {
            return self.models.clone();
        }
        remuda_proxy::route::route(&self.name, &crate::PROVIDERS)
            .map(|(provider, model)| vec![format!("{provider}/{model}")])
            .unwrap_or_default()
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Account {
    pub name: String,
    pub provider: String,
    pub id: String,
    pub verified: bool,
}

impl Account {
    pub fn from(entry: &Entry) -> Self {
        let id = &entry.meta.account_id;
        Self {
            name: entry.name.clone(),
            provider: entry.provider.clone(),
            id: format!("{}/{}", entry.provider, digest(id.as_bytes())),
            verified: entry.has_verified_identity(),
        }
    }
}

pub fn configured(store: &Store) -> Result<bool> {
    ensure!(
        !store.root().join(".routing-pending").try_exists()?,
        "routing setup was interrupted; finish saving the rules in Routing"
    );
    match fs::symlink_metadata(store.root().join(".routing")) {
        Ok(meta) => {
            ensure!(meta.is_dir(), "routing directory is invalid");
            Ok(true)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            ensure!(
                !store.root().join(".routing-enabled").try_exists()?,
                "routing is enabled but its directory is missing"
            );
            Ok(false)
        }
        Err(e) => Err(e.into()),
    }
}

// Keep the checksum with the rules in a single atomic write. Even a
// syntactically valid file can have lost a restrictive project mapping.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Document {
    version: String,
    routing: Value,
}

fn read(store: &Store) -> Result<(Routing, String)> {
    let dir = store.root().join(".routing");
    if !configured(store)? {
        return Ok((Routing::default(), String::new()));
    }
    let path = dir.join("rules.json");
    ensure!(
        fs::symlink_metadata(&path)
            .context("routing is configured but its rules are unavailable")?
            .is_file(),
        "invalid routing file"
    );
    let text =
        fs::read_to_string(path).context("routing is configured but its rules are unavailable")?;
    let doc: Document = serde_json::from_str(&text).context("invalid routing rules")?;
    ensure!(
        doc.version == digest(doc.routing.to_string().as_bytes()),
        "routing checksum mismatch; restore the last saved rules"
    );
    let routing = serde_json::from_value(doc.routing).context("invalid routing rules")?;
    Ok((routing, doc.version))
}

pub fn load(store: &Store) -> Result<(Routing, String)> {
    let (mut rules, version) = read(store)?;
    rules.validate(false)?;
    Ok((rules, version))
}

// A pending marker exists only before the first activation. Runtime reads
// always refuse it, even if the rules reached disk before a crash.
pub fn editable(store: &Store) -> Result<(Routing, String)> {
    if store.root().join(".routing-pending").try_exists()?
        && !store.root().join(".routing-enabled").try_exists()?
    {
        return Ok((Routing::default(), String::new()));
    }
    read(store)
}

fn accounts(store: &Store, providers: &[&dyn Provider]) -> Result<Vec<Account>> {
    let mut accounts = Vec::new();
    for p in providers {
        accounts.extend(store.list(p.id())?.iter().map(Account::from));
    }
    Ok(accounts)
}

pub fn state(store: &Store, providers: &[&dyn Provider]) -> Result<Value> {
    let (routing, version) = editable(store)?;
    let accounts = accounts(store, providers)?;
    let pending = store.root().join(".routing-pending").try_exists()?;
    Ok(json!({"routing":routing,"version":version,"accounts":accounts,"pending":pending}))
}

pub fn save(
    store: &Store,
    providers: &[&dyn Provider],
    mut routing: Routing,
    version: &str,
) -> Result<Value> {
    ensure!(
        editable(store)?.1 == version,
        "routing changed since it was read; reload before saving"
    );
    routing.validate(true)?;
    let accounts = accounts(store, providers)?;
    let routing = serde_json::to_value(routing)?;
    let doc = Document {
        version: digest(routing.to_string().as_bytes()),
        routing,
    };
    let response = json!({"routing":doc.routing,"version":doc.version,"accounts":accounts});
    let dir = store.root().join(".routing");
    let pending = store.root().join(".routing-pending");
    let marker = store.root().join(".routing-enabled");
    if version.is_empty() {
        fsx::write_private(&pending, "1\n")?;
    } else if !marker.try_exists()? {
        fsx::write_private(&marker, "1\n")?;
    }
    fsx::create_private_dir(&dir)?;
    fsx::write_json(&dir.join("rules.json"), &serde_json::to_value(doc)?)?;
    if version.is_empty() {
        fs::rename(pending, marker)?;
    }
    Ok(response)
}

impl Routing {
    pub fn removes_names_from(&self, previous: &Self) -> bool {
        previous
            .policies
            .iter()
            .any(|old| !self.policies.iter().any(|p| p.name == old.name))
            || previous
                .aliases
                .iter()
                .any(|old| !self.aliases.iter().any(|a| a.name == old.name))
    }

    pub fn validate(&mut self, saving: bool) -> Result<()> {
        let mut groups = BTreeSet::new();
        for group in &self.groups {
            validate_name(&group.name)?;
            ensure!(groups.insert(&group.name), "duplicate group {}", group.name);
        }
        let mut policies = BTreeSet::new();
        for policy in &self.policies {
            validate_name(&policy.name)?;
            ensure!(
                policies.insert(&policy.name),
                "duplicate policy {}",
                policy.name
            );
            ensure!(
                policy.groups.iter().all(|g| groups.contains(g)),
                "unknown group in policy {}",
                policy.name
            );
        }
        let mut patterns = BTreeSet::new();
        for rule in &mut self.projects {
            ensure!(
                policies.contains(&rule.policy),
                "missing policy for {}",
                rule.pattern
            );
            let before = rule.pattern.clone();
            rule.normalize()?;
            ensure!(
                saving || before == rule.pattern,
                "project path or remote changed; check routing"
            );
            ensure!(
                patterns.insert((rule.kind, rule.pattern.clone())),
                "conflicting rules for {}",
                rule.pattern
            );
        }
        let mut aliases = BTreeSet::new();
        for alias in &self.aliases {
            validate_name(&alias.name)?;
            ensure!(
                aliases.insert(&alias.name) && policies.contains(&alias.policy),
                "duplicate alias or unknown policy for {}",
                alias.name
            );
            if alias.passthrough {
                ensure!(
                    alias.models.is_empty() && !alias.targets().is_empty(),
                    "{} names no provider to pass it to; give it targets instead",
                    alias.name
                );
                continue;
            }
            ensure!(
                !alias.models.is_empty()
                    && alias.models.len() <= 16
                    && alias
                        .models
                        .iter()
                        .all(|m| m
                            .split_once('/')
                            .is_some_and(|(p, m)| crate::PROVIDERS.contains(&p)
                                && !m.is_empty()
                                && !m.contains(char::is_whitespace))),
                "use provider/model for each target of {}",
                alias.name
            );
        }
        Ok(())
    }

    fn members<'a>(&'a self, policy: &'a Policy) -> Vec<&'a str> {
        policy
            .accounts
            .iter()
            .chain(policy.groups.iter().flat_map(|name| {
                self.groups
                    .iter()
                    .filter(move |g| g.name == *name)
                    .flat_map(|g| &g.accounts)
            }))
            .map(String::as_str)
            .collect()
    }
}

#[derive(Debug, Serialize)]
pub struct Decision {
    pub matched: Vec<String>,
    pub policies: Vec<String>,
    pub requested: Option<String>,
    pub selected: Option<String>,
    pub candidates: BTreeMap<String, String>,
    pub reason: String,
    pub managed: bool,
}

impl Decision {
    pub fn selection(&self) -> Result<&str> {
        self.selected.as_deref().with_context(|| {
            format!(
                "routing refused: {} ({})",
                self.reason,
                self.policies.join(", ")
            )
        })
    }
}

pub struct Inputs {
    accounts: Vec<Account>,
    config: Config,
    metered: bool,
    plan_error: Option<String>,
    figures: Result<BTreeMap<String, Figures>, String>,
    now: Zoned,
}

impl Inputs {
    pub fn exhausted(&self, name: &str) -> bool {
        let Some(reading) = self.figures.as_ref().ok().and_then(|map| map.get(name)) else {
            return false;
        };
        matches!(auto::current(reading, self.now.timestamp()), Figures::Known(ws) if auto::counted(&ws).any(|w| w.used >= 100))
    }

    pub fn retain(&mut self, eligible: impl Fn(&Account) -> bool) {
        self.accounts.retain(eligible);
    }

    pub fn login(&self, id: &str) -> Option<&str> {
        self.accounts
            .iter()
            .find(|a| a.id == id)
            .map(|a| a.name.as_str())
    }

    pub fn read(store: &Store, provider: &str, config: &Path, snapshot: &Path) -> Result<Self> {
        Self::from_entries(store, provider, config, snapshot, &store.list(provider)?)
    }

    pub fn from_entries(
        store: &Store,
        provider: &str,
        config: &Path,
        snapshot: &Path,
        entries: &[Entry],
    ) -> Result<Self> {
        let now = Zoned::now();
        let mut usage = crate::gauge::read(snapshot);
        let plan_error = usage.as_mut().and_then(|usage| {
            let at = now.timestamp().as_millisecond();
            crate::planned::read(store, at)
                .map(|plans| crate::planned::forecast(&plans, usage, at, provider, None, None))
                .err()
                .map(|e| format!("{e:#}"))
        });
        let metered = usage
            .as_ref()
            .and_then(|u| u["providers"].get(provider))
            .is_some();
        let switched = remuda_core::switches::switches(store)
            .get(provider)
            .and_then(|ms| jiff::Timestamp::from_millisecond(*ms).ok());
        let mut figures = auto::figures(usage.as_ref(), provider, None, switched, now.timestamp());
        if let (Ok(map), Some(usage)) = (&mut figures, &usage) {
            for entry in entries {
                let name = &entry.name;
                let Some(reading @ Figures::Known(_)) = map.get_mut(name) else {
                    continue;
                };
                let asked = &usage["providers"][provider]["accounts"][name]["askedAt"];
                let at = if asked.is_null() {
                    usage["updatedAt"].as_i64()
                } else {
                    asked
                        .as_str()
                        .and_then(|v| v.parse::<jiff::Timestamp>().ok())
                        .map(|t| t.as_millisecond())
                };
                // TokenGauge identifies a slot by name. A prior occupant's
                // quota cannot be spent by a newly granted replacement.
                if at.is_none_or(|t| {
                    !(0..=auto::STALE_MS)
                        .contains(&now.timestamp().as_millisecond().saturating_sub(t))
                }) {
                    *reading = Figures::Missing("quota reading is stale".into());
                } else if let Some(at) = at
                    && (at < entry.meta.captured_at
                        || store
                            .credential_changed_at(provider, name)
                            .map_or(true, |changed| at < changed))
                {
                    *reading =
                        Figures::Missing("waiting for quota after a credential change".into());
                }
            }
        }
        let accounts = entries.iter().map(Account::from).collect();
        Ok(Self {
            accounts,
            metered,
            plan_error,
            config: config::load(config)?.config,
            figures,
            now,
        })
    }
}

pub(crate) struct Grants<'a> {
    allowed: Vec<&'a str>,
    use_auto: bool,
    require_quota: bool,
}

impl Grants<'_> {
    pub fn permits_account(&self, account: &Account) -> bool {
        account.verified && self.allowed.contains(&account.id.as_str())
    }

    pub fn permits_provider(&self, provider: &str) -> bool {
        self.allowed
            .iter()
            .any(|id| id.split_once('/').is_some_and(|(p, _)| p == provider))
    }
}

impl Routing {
    pub(crate) fn grants(&self, policies: &[&str]) -> Result<Grants<'_>> {
        let mut use_auto = false;
        let mut require_quota = false;
        let mut allowed: Option<Vec<&str>> = None;
        for name in policies {
            let policy = self
                .policies
                .iter()
                .find(|p| p.name == *name)
                .context("unknown routing policy")?;
            let members = self.members(policy);
            if let Some(ids) = &mut allowed {
                ids.retain(|id| members.contains(id));
            } else {
                allowed = Some(members);
            }
            use_auto |= policy.use_auto;
            require_quota |= policy.require_quota;
        }
        let allowed = allowed.context("no policy applies")?;
        Ok(Grants {
            allowed,
            use_auto,
            require_quota,
        })
    }

    pub fn decide(
        &self,
        provider: &str,
        inputs: &Inputs,
        policies: &[&str],
        requested: Option<&str>,
    ) -> Result<Decision> {
        let mut result = Decision {
            matched: vec![],
            policies: policies.iter().map(|s| s.to_string()).collect(),
            requested: requested.map(str::to_owned),
            selected: None,
            candidates: BTreeMap::new(),
            reason: "no eligible login has available quota".into(),
            managed: true,
        };
        let Grants {
            allowed,
            use_auto,
            require_quota,
        } = self.grants(policies)?;
        let mut names = Vec::new();
        let mut figures = BTreeMap::new();
        for account in &inputs.accounts {
            let name = &account.name;
            let note = if account.provider != provider || !allowed.contains(&account.id.as_str()) {
                "outside the allowed accounts"
            } else if !account.verified {
                "unverified account"
            } else if requested.is_some_and(|r| r != name) {
                "another login was requested"
            } else {
                names.push(name.clone());
                let f = match &inputs.figures {
                    Ok(map) => map.get(name).cloned(),
                    Err(_) => None,
                };
                if let Some(f) = f {
                    figures.insert(name.clone(), f);
                }
                "outside the current auto mode order"
            };
            result.candidates.insert(name.clone(), note.into());
        }
        if names.is_empty() {
            result.reason = if requested.is_some() {
                "the requested login is missing, unverified or forbidden"
            } else {
                "no verified account satisfies all policies"
            }
            .into();
            return Ok(result);
        }
        let mut ranking = if use_auto {
            let problems = inputs.config.check(&|id| Some(inputs.config.names(id)));
            if let Some(problem) = problems.iter().find(|p| {
                p.at.starts_with("schedules.") || p.at.starts_with(&format!("auto.{provider}."))
            }) {
                anyhow::bail!("invalid auto mode order: {problem}");
            }
            inputs
                .config
                .auto
                .get(provider)
                .context("set up this provider's auto mode order first")?
                .clone()
        } else {
            names.sort_by_key(|name| {
                inputs
                    .accounts
                    .iter()
                    .find(|a| a.name == *name)
                    .and_then(|a| allowed.iter().position(|id| **id == a.id))
            });
            if !require_quota && !inputs.metered {
                for name in &names {
                    result
                        .candidates
                        .insert(name.clone(), "quota unavailable, allowed by policy".into());
                }
                result.selected = names.first().cloned();
                result.reason = "policy order without quota data".into();
                return Ok(result);
            }
            config::Auto {
                logins: names.clone(),
                ..Default::default()
            }
        };
        if ranking.balance
            && let Some(error) = &inputs.plan_error
        {
            anyhow::bail!("cannot balance logins: {error}");
        }
        // Strip every name outside the intersection before evaluating the
        // schedule. A missing figure alone is never an authorization check.
        ranking.logins.retain(|n| names.contains(n));
        for rule in &mut ranking.rules {
            rule.reserve.retain(|n, _| names.contains(n));
            for tier in &mut rule.order {
                tier.retain(|n| names.contains(n));
            }
        }
        ranking.fallback = None;
        let decision = auto::decide(&auto::Input {
            auto: &ranking,
            schedules: &inputs.config.schedules,
            now: &inputs.now,
            active: None,
            switched_at: None,
            figures: &figures,
        });
        for seen in decision.logins {
            if names.contains(&seen.name) {
                let reason = if seen.note.is_empty() {
                    "available".into()
                } else {
                    seen.note
                };
                result.candidates.insert(seen.name, reason);
            }
        }
        if let auto::Action::Switch { to, .. } = decision.action
            && names.contains(&to)
        {
            result.selected = Some(to);
            result.reason = decision.rule.unwrap_or_else(|| {
                if use_auto {
                    "selected by auto mode".into()
                } else {
                    "first available account in policy order".into()
                }
            });
        } else if let Err(why) = &inputs.figures {
            result.reason = why.clone();
        }
        Ok(result)
    }

    pub fn preview(
        &self,
        store: &Store,
        provider: &str,
        location: &Location,
        config: &Path,
        snapshot: &Path,
    ) -> Result<Decision> {
        let project = match &location.repository {
            _ if self.projects.is_empty() => Project::default(),
            Some(url) => Project::repository(url)?,
            None => Project::discover(
                &location.path,
                self.projects
                    .iter()
                    .any(|r| r.kind != project::Kind::Directory),
            )?,
        };
        let rules = project.matches(&self.projects);
        let requested = location.login.clone().or_else(|| {
            if location.repository.is_none() {
                pins::find(store, &location.path, provider).map(|p| p.name)
            } else {
                None
            }
        });
        if rules.is_empty() {
            let managed = matches!(self.unmatched, Unmatched::Deny);
            return Ok(Decision {
                matched: vec![],
                policies: vec![],
                requested,
                selected: None,
                candidates: BTreeMap::new(),
                managed,
                reason: if managed {
                    "unmatched project in strict mode"
                } else {
                    "unmanaged launch"
                }
                .into(),
            });
        }
        let policies: Vec<_> = rules.iter().map(|r| r.policy.as_str()).collect();
        let inputs = Inputs::read(store, provider, config, snapshot)?;
        let mut decision = self.decide(provider, &inputs, &policies, requested.as_deref())?;
        decision.matched = rules.iter().map(|r| r.pattern.clone()).collect();
        Ok(decision)
    }
}

#[derive(Deserialize)]
pub struct Location {
    pub path: std::path::PathBuf,
    pub repository: Option<String>,
    pub login: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::testing::*;

    #[test]
    fn account_listing_failure_precedes_the_routing_commit() {
        let e = env(&OFFLINE);
        let original = save(&e.store, &[], Routing::default(), "").unwrap();
        let version = original["version"].as_str().unwrap();
        fs::write(e.store.root().join("claude"), "unreadable directory").unwrap();
        let edit = Routing {
            unmatched: Unmatched::Unmanaged,
            ..Default::default()
        };
        assert!(save(&e.store, &[&e.claude], edit, version).is_err());
        assert_eq!(load(&e.store).unwrap().1, version);
    }

    #[test]
    fn first_activation_can_be_retried_but_lost_rules_cannot_be_overwritten() {
        let e = env(&OFFLINE);
        let pending = e.store.root().join(".routing-pending");
        fsx::write_private(&pending, "1\n").unwrap();
        assert!(configured(&e.store).is_err());
        assert!(load(&e.store).is_err());
        let interrupted = state(&e.store, &[]).unwrap();
        assert_eq!(interrupted["version"], "");
        assert_eq!(interrupted["pending"], true);
        fsx::create_private_dir(&e.store.root().join(".routing")).unwrap();
        save(&e.store, &[], Routing::default(), "").unwrap();
        assert!(!pending.exists());
        assert!(load(&e.store).is_ok());
        fs::remove_file(e.store.root().join(".routing/rules.json")).unwrap();
        assert!(editable(&e.store).is_err());
        assert!(save(&e.store, &[], Routing::default(), "").is_err());
    }

    #[test]
    fn git_suffixes_survive_saving_loading_and_editing() {
        let e = env(&OFFLINE);
        let rules: Routing = serde_json::from_value(json!({
            "groups":[], "aliases":[], "unmatched":"deny",
            "policies":[{"name":"work","accounts":[],"groups":[],"useAuto":false,"requireQuota":false}],
            "projects":[
                {"kind":"namespace","pattern":"example.com/platform.git","policy":"work","exception":false},
                {"kind":"repository","pattern":"example.com/team/widget.git.git","policy":"work","exception":false}
            ]
        })).unwrap();
        save(&e.store, &[], rules, "").unwrap();
        let (rules, version) = load(&e.store).unwrap();
        save(&e.store, &[], rules, &version).unwrap();
        let (rules, _) = load(&e.store).unwrap();
        let hits = |url| {
            Project::repository(url)
                .unwrap()
                .matches(&rules.projects)
                .len()
        };
        assert_eq!(hits("example.com/platform.git/lib.git"), 1);
        assert_eq!(hits("example.com/platform/lib.git"), 0);
        assert_eq!(hits("example.com/team/widget.git.git"), 1);
        assert_eq!(hits("example.com/team/widget.git"), 0);
    }

    #[test]
    fn losing_rules_does_not_restore_global_access() {
        let e = env(&OFFLINE);
        assert!(!configured(&e.store).unwrap());
        save(&e.store, &[], Routing::default(), "").unwrap();
        let dir = e.store.root().join(".routing");
        let path = dir.join("rules.json");
        let mut doc = fsx::read_json(&path).unwrap().unwrap();
        doc["routing"]["unmatched"] = json!("unmanaged");
        fsx::write_json(&path, &doc).unwrap();
        assert!(load(&e.store).unwrap_err().to_string().contains("checksum"));
        fs::write(&path, "{").unwrap();
        assert!(load(&e.store).is_err());
        fs::remove_dir_all(dir).unwrap();
        assert!(configured(&e.store).is_err());
        assert!(load(&e.store).is_err());
    }

    #[test]
    fn mesh_quota_uses_extra_limits_only_when_they_stand_alone() {
        let e = env(&OFFLINE);
        let mut inputs = Inputs::read(
            &e.store,
            "claude",
            &e.tmp.path().join("config.toml"),
            &e.tmp.path().join("usage.json"),
        )
        .unwrap();
        let extra = auto::Window {
            title: "monthly".into(),
            minutes: None,
            used: 100,
            resets_at: None,
            planned_at: None,
            extra: true,
        };
        let account = auto::Window {
            extra: false,
            used: 50,
            ..extra.clone()
        };
        inputs.figures = Ok(BTreeMap::from([
            ("only".into(), Figures::Known(vec![extra.clone()])),
            ("mixed".into(), Figures::Known(vec![extra, account])),
        ]));
        assert!(inputs.exhausted("only"));
        assert!(!inputs.exhausted("mixed"));
        assert!(!inputs.exhausted("missing"));
    }

    #[test]
    fn quota_for_a_previous_occupant_is_not_reused_by_a_new_grant() {
        let e = env(&OFFLINE);
        e.stored("team", "replacement", HOUR);
        e.stored("other", "other", HOUR);
        let snapshot = e.tmp.path().join("usage.json");
        let observed = e.store.credential_changed_at("claude", "team").unwrap() - 1000;
        fsx::write_json(&snapshot,&json!({
            "meta":{"updatedAtMs":fsx::now_ms()},
            "payloads":[
                {"provider":"claude","credential":"team","usage":{"updatedAt":fsx::rfc3339(observed),"primary":{"usedPercent":1}}},
                {"provider":"claude","credential":"other","usage":{"primary":{"usedPercent":1}}}
            ]
        })).unwrap();
        let inputs = Inputs::read(
            &e.store,
            "claude",
            &e.tmp.path().join("config.toml"),
            &snapshot,
        )
        .unwrap();
        let figures = inputs.figures.unwrap();
        assert!(matches!(figures["team"], Figures::Missing(_)));
        assert!(matches!(figures["other"], Figures::Known(_)));
    }

    #[test]
    fn auto_fallback_stale_figures_and_exhaustion_cannot_widen_permissions() {
        let e = env(&OFFLINE);
        e.stored("work", "work", HOUR);
        e.stored("home", "home", HOUR);
        let entry = e.store.get("claude", "work").unwrap().unwrap();
        let routing = Routing {
            policies: vec![Policy {
                name: "team".into(),
                accounts: vec![Account::from(&entry).id],
                groups: vec![],
                use_auto: true,
                require_quota: true,
            }],
            ..Default::default()
        };
        let grants = routing.grants(&["team"]).unwrap();
        assert!(grants.permits_provider("claude"));
        assert!(!grants.permits_provider("codex"));
        let config = e.tmp.path().join("config.toml");
        fs::write(
            &config,
            r#"[auto.claude]
logins=["home","work"]
fallback="home"
fallback_when_maxed=true
ceiling=92
"#,
        )
        .unwrap();
        let snapshot = e.tmp.path().join("usage.json");
        let decide = |percent, age, stale| {
            fsx::write_json(&snapshot,&json!({
                "meta":{"updatedAtMs":fsx::now_ms()-age},
                "payloads":[
                    {"provider":"claude","credential":"home","usage":{"primary":{"usedPercent":1}}},
                    {"provider":"claude","credential":"work","stale":stale,"usage":{"primary":{"usedPercent":percent}}}
                ]
            })).unwrap();
            let inputs = Inputs::read(&e.store, "claude", &config, &snapshot).unwrap();
            routing
                .decide("claude", &inputs, &["team"], None)
                .unwrap()
                .selected
        };
        assert_eq!(decide(91, 0_i64, false).as_deref(), Some("work"));
        assert_eq!(decide(92, 0, false), None);
        assert_eq!(decide(100, 0, false), None);
        assert_eq!(decide(1, 0, true), None);
        assert_eq!(decide(1, HOUR, false), None);
        fsx::write_json(&e.store.root().join(".planned-resets.json"), &json!([{}])).unwrap();
        assert_eq!(decide(1, 0, false).as_deref(), Some("work"));
        fs::write(&config, "[auto.claude]\nlogins=[\"work\"]\nbalance=true\n").unwrap();
        let inputs = Inputs::read(&e.store, "claude", &config, &snapshot).unwrap();
        let error = routing
            .decide("claude", &inputs, &["team"], None)
            .err()
            .unwrap();
        assert!(
            error.to_string().contains("invalid planned resets"),
            "{error}"
        );
    }

    #[test]
    fn a_passthrough_alias_routes_its_own_name_by_prefix() {
        let rules = |alias: Value| -> Routing {
            serde_json::from_value(json!({
                "groups":[],"projects":[],"unmatched":"deny",
                "policies":[{"name":"p","accounts":[],"groups":[],"useAuto":false,"requireQuota":false}],
                "aliases":[alias]
            }))
            .unwrap()
        };
        let mut opus =
            rules(json!({"name":"claude-opus-5-5","policy":"p","models":[],"passthrough":true}));
        opus.validate(true).unwrap();
        assert_eq!(opus.aliases[0].targets(), ["claude/claude-opus-5-5"]);
        let mut gpt = rules(json!({"name":"gpt-5","policy":"p","models":[],"passthrough":true}));
        gpt.validate(true).unwrap();
        assert_eq!(gpt.aliases[0].targets(), ["codex/gpt-5"]);

        let explicit =
            rules(json!({"name":"ocr","policy":"p","models":["claude/claude-opus-5-5"]}));
        assert!(!explicit.aliases[0].passthrough);
        assert_eq!(explicit.aliases[0].targets(), ["claude/claude-opus-5-5"]);
        assert!(
            serde_json::to_value(&explicit).unwrap()["aliases"][0]
                .get("passthrough")
                .is_none()
        );

        for refused in [
            json!({"name":"ocr","policy":"p","models":[],"passthrough":true}),
            json!({"name":"claude-opus-5-5","policy":"p","models":["claude/x"],"passthrough":true}),
            json!({"name":"claude-opus-5-5","policy":"p","models":[]}),
        ] {
            assert!(rules(refused.clone()).validate(true).is_err(), "{refused}");
        }
    }

    #[test]
    fn a_mismatched_digest_or_an_ambiguous_claude_identity_never_grants_access() {
        let e = env(&OFFLINE);
        e.stored("work", "work", HOUR);
        let mut entry = e.store.get("claude", "work").unwrap().unwrap();
        assert!(Account::from(&entry).verified);
        entry.verified = false;
        assert!(!Account::from(&entry).verified);
        entry.verified = true;
        entry.meta.account_id = "work".into();
        assert!(!Account::from(&entry).verified);
    }
}
