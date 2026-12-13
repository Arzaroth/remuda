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
use crate::{fsx, gauge, pins};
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

pub fn state(store: &Store, providers: &[&dyn Provider]) -> Result<Value> {
    let (routing, version) = read(store)?;
    let mut accounts = Vec::new();
    for p in providers {
        accounts.extend(store.list(p.id())?.iter().map(Account::from));
    }
    Ok(json!({"routing":routing,"version":version,"accounts":accounts}))
}

pub fn save(store: &Store, mut routing: Routing, version: &str) -> Result<()> {
    ensure!(
        read(store)?.1 == version,
        "routing changed since it was read; reload before saving"
    );
    routing.validate(true)?;
    let dir = store.root().join(".routing");
    fsx::create_private_dir(&dir)?;
    // Keep an independent indication of opt-in if the rules directory is
    // lost. An interrupted first save must refuse launches as well.
    let marker = store.root().join(".routing-enabled");
    if !marker.try_exists()? {
        fsx::write_private(&marker, "1\n")?;
    }
    let routing = serde_json::to_value(routing)?;
    let doc = Document {
        version: digest(routing.to_string().as_bytes()),
        routing,
    };
    fsx::write_json(&dir.join("rules.json"), &serde_json::to_value(doc)?)
}

impl Routing {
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
    figures: Result<BTreeMap<String, Figures>, String>,
    now: Zoned,
}

impl Inputs {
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
        let usage = gauge::read(snapshot);
        let metered = usage
            .as_ref()
            .and_then(|u| u["providers"].get(provider))
            .is_some();
        let switched = remuda_core::switches::switches(store)
            .get(provider)
            .and_then(|ms| jiff::Timestamp::from_millisecond(*ms).ok());
        let mut figures = auto::figures(usage.as_ref(), provider, None, switched, now.timestamp());
        if let (Ok(map), Some(usage)) = (&mut figures, &usage) {
            for (name, reading) in map {
                let asked = &usage["providers"][provider]["accounts"][name]["askedAt"];
                if !asked.is_null()
                    && asked
                        .as_str()
                        .and_then(|v| v.parse::<jiff::Timestamp>().ok())
                        .is_none_or(|t| {
                            !(0..=auto::STALE_MS)
                                .contains(&(now.timestamp().as_millisecond() - t.as_millisecond()))
                        })
                {
                    *reading = Figures::Missing("quota reading is stale".into());
                }
            }
        }
        let accounts = entries.iter().map(Account::from).collect();
        Ok(Self {
            accounts,
            metered,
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
    fn losing_rules_does_not_restore_global_access() {
        let e = env(&OFFLINE);
        assert!(!configured(&e.store).unwrap());
        save(&e.store, Routing::default(), "").unwrap();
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
