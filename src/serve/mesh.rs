use super::App;
use crate::proxy::settings::{Key, registration};
use crate::{fsx, pkce, routing, watch};
use anyhow::{Context, Result, bail, ensure};
use remuda_proxy::{
    Access, Backend, Refusal,
    mesh::{Decline, Mesh, Request},
    route,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet, VecDeque};
use std::io::Write;
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[cfg(test)]
mod tests;
mod transport;

#[derive(Clone, Serialize, Deserialize)]
struct Peer {
    origin: String,
    key: String,
    pin: Option<String>,
    registration: String,
}

#[derive(Serialize, Deserialize)]
struct Settings {
    version: String,
    peers: BTreeMap<String, Peer>,
    order: Vec<String>,
    fallback: Fallback,
    incoming: BTreeMap<String, Grant>,
}

#[derive(Serialize, Deserialize, Clone, Copy)]
struct Fallback {
    connection: bool,
    unavailable: bool,
    quota: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            version: String::new(),
            peers: BTreeMap::new(),
            incoming: BTreeMap::new(),
            order: vec!["local".into()],
            fallback: Fallback {
                connection: true,
                unavailable: false,
                quota: false,
            },
        }
    }
}

#[derive(Serialize, Deserialize)]
struct Grant {
    registration: String,
    share: bool,
}

impl Settings {
    fn permission(&self, key: &Key) -> Option<bool> {
        let grant = self.incoming.get(&key.id)?;
        (!key.relogin && grant.registration == registration(key)).then_some(grant.share)
    }

    fn validate(&self) -> Result<()> {
        ensure!(self.peers.len() <= 16, "pair at most 16 peers");
        for (name, p) in &self.peers {
            watch::valid_name(name)?;
            ensure!(
                name != "local"
                    && p.origin == watch::origin(&p.origin)?
                    && p.key.starts_with("rmd-")
                    && !p.key.contains(char::is_whitespace),
                "invalid peer settings"
            );
            ensure!(self.peers.values().filter(|other| other.origin==p.origin || other.registration==p.registration).count()==1,"duplicate peer");
        }
        ensure!(
            !self.order.is_empty()
                && self
                    .order
                    .iter()
                    .enumerate()
                    .all(|(i, n)| (n == "local" || self.peers.contains_key(n))
                        && !self.order[..i].contains(n)),
            "choose at least one destination and use each only once"
        );
        Ok(())
    }
}

#[derive(Clone, Serialize, Deserialize)]
struct Capabilities {
    protocol: u32,
    version: String,
    providers: Vec<String>,
    models: Vec<(String, String)>,
    aliases: Vec<String>,
    fallback: bool,
    formats: Vec<String>,
    streaming: bool,
    route: Option<Vec<String>>,
}

impl Capabilities {
    fn accepts(&self, model: &str) -> bool {
        self.fallback
            || self.aliases.iter().any(|a| a == model)
            || route::route(
                model,
                &self
                    .providers
                    .iter()
                    .map(String::as_str)
                    .collect::<Vec<_>>(),
            )
            .is_some()
    }
}

struct Sample {
    at: Instant,
    latency: u64,
    result: Result<Capabilities, &'static str>,
}

#[derive(Default)]
pub(super) struct State {
    samples: Mutex<BTreeMap<String, Sample>>,
    log: Mutex<VecDeque<Value>>,
}

impl State {
    fn note(&self, name: &str, outcome: &str) {
        let mut log = self.log.lock().unwrap();
        log.truncate(39);
        log.push_front(json!({"at":fsx::now_ms(),"destination":name,"outcome":outcome}));
    }

    fn remember(&self, p: &Peer, sample: Sample) {
        let mut cache = self.samples.lock().unwrap();
        cache.retain(|_, s| s.at.elapsed() < Duration::from_secs(120));
        cache.insert(p.registration.clone(), sample);
    }

    fn offline(&self, p: &Peer) -> bool {
        self.samples
            .lock()
            .unwrap()
            .get(&p.registration)
            .is_some_and(|s| {
                s.at.elapsed() < Duration::from_secs(10)
                    && matches!(s.result, Err(transport::OFFLINE))
            })
    }

    fn report(&self, p: &Peer) -> Option<Capabilities> {
        let cache = self.samples.lock().unwrap();
        let s = cache.get(&p.registration)?;
        (s.at.elapsed() < Duration::from_secs(60))
            .then(|| s.result.as_ref().ok().cloned())
            .flatten()
    }
}

impl App {
    fn mesh_settings(&self) -> Result<Settings> {
        let Some(raw) = fsx::read_json(&self.store.root().join(".mesh.json"))
            .map_err(|_| anyhow::anyhow!("cannot read mesh settings"))?
        else {
            return Ok(Settings::default());
        };
        let settings: Settings =
            serde_json::from_value(raw).map_err(|_| anyhow::anyhow!("invalid mesh settings"))?;
        settings.validate()?;
        Ok(settings)
    }

    pub(super) fn probe_mesh(&self) {
        if let Ok(cfg) = self.mesh_settings() {
            std::thread::scope(|scope| {
                for p in cfg.peers.values() {
                    scope.spawn(move || self.mesh.remember(p, p.probe()));
                }
            });
        }
    }

    pub(super) fn mesh_api(&self, body: &Value) -> Result<Value> {
        let action = body["action"].as_str().unwrap_or("read");
        let text = |field: &str| body[field].as_str().context("missing mesh field");
        let mut cfg = self.mesh_settings()?;
        if action != "read" {
            ensure!(
                cfg.version == text("version")?,
                "mesh settings changed, reload first"
            );
            let mut granting = None;
            match action {
                "pair" => {
                    let name = text("name")?.to_owned();
                    let peer = Peer {
                        origin: watch::origin(text("url")?)?,
                        key: text("key")?.to_owned(),
                        pin: body["pin"]
                            .as_str()
                            .filter(|s| !s.is_empty())
                            .map(str::to_lowercase),
                        registration: pkce::uuid()?,
                    };
                    if cfg.peers.contains_key(&name) {
                        ensure!(body["replace"] == true, "a peer already has this name");
                    } else {
                        ensure!(body["replace"] != true, "peer no longer exists");
                        cfg.order.insert(0, name.clone());
                    }
                    cfg.peers.insert(name, peer.clone());
                    cfg.validate()?;
                    let sample = peer.probe();
                    if let Err(e) = sample.result {
                        bail!("{e}")
                    }
                    self.mesh.remember(&peer, sample);
                }
                "remove" => {
                    let name = text("name")?;
                    ensure!(cfg.peers.remove(name).is_some(), "unknown peer");
                    cfg.order.retain(|n| n != name);
                }
                "route" => {
                    cfg.order = serde_json::from_value(body["order"].clone())?;
                    cfg.fallback = serde_json::from_value(body["fallback"].clone())?;
                }
                "permission" => {
                    let id = text("id")?;
                    if body["allow"] == true {
                        let proxy = self.proxy_file().read()?;
                        let key = proxy
                            .keys
                            .iter()
                            .find(|k| k.id == id && !k.relogin)
                            .context("choose a proxy key without sign-in permission")?;
                        cfg.incoming
                            .retain(|id, _| proxy.keys.iter().any(|k| k.id == *id));
                        granting = Some(id);
                        cfg.incoming.insert(
                            id.into(),
                            Grant {
                                registration: registration(key),
                                share: body["share"] == true,
                            },
                        );
                    } else {
                        cfg.incoming.remove(id);
                    }
                }
                _ => bail!("unknown mesh action"),
            }
            cfg.validate()?;
            self.save_mesh(&mut cfg, granting)?;
        }
        let incoming: BTreeMap<_, _> = self
            .proxy_file()
            .read()?
            .keys
            .into_iter()
            .filter_map(|k| cfg.permission(&k).map(|share| (k.id, share)))
            .collect();
        let cache = self.mesh.samples.lock().unwrap();
        let peers: Vec<_> = cfg
            .peers
            .iter()
            .map(|(name, p)| {
                let sample = cache
                    .get(&p.registration)
                    .filter(|s| s.at.elapsed() < Duration::from_secs(60));
                json!({
                    "name":name, "url":p.origin, "pinned":p.pin.is_some(),
                    "ms":sample.map(|s|s.latency),
                    "error":sample.and_then(|s|s.result.as_ref().err()),
                    "capabilities":sample.and_then(|s|s.result.as_ref().ok())
                })
            })
            .collect();
        Ok(json!({
            "version":cfg.version,"peers":peers,"order":cfg.order,
            "fallback":cfg.fallback,"incoming":incoming,"log":*self.mesh.log.lock().unwrap()
        }))
    }

    fn save_mesh(&self, cfg: &mut Settings, granting: Option<&str>) -> Result<()> {
        let _guard = self.store.lock()?;
        ensure!(
            self.mesh_settings()?.version == cfg.version,
            "mesh settings changed, reload first"
        );
        if let Some(id) = granting {
            let proxy = self.proxy_file().read()?;
            ensure!(
                proxy
                    .keys
                    .iter()
                    .any(|k| k.id == id && cfg.permission(k).is_some()),
                "proxy key changed, reload first"
            );
        }
        cfg.version = pkce::uuid()?;
        fsx::write_json(
            &self.store.root().join(".mesh.json"),
            &serde_json::to_value(&*cfg)?,
        )
    }

    pub(super) fn peer_permission(&self, id: &str) -> Result<Option<bool>> {
        let cfg = self.mesh_settings()?;
        Ok(self
            .proxy_file()
            .read()?
            .keys
            .iter()
            .find(|k| k.id == id)
            .and_then(|k| cfg.permission(k)))
    }

    fn can_serve(&self, model: &str) -> bool {
        let ids = self.providers.iter().map(|p| p.id()).collect::<Vec<_>>();
        let Some((id, bare)) = route::route(model, &ids) else {
            return false;
        };
        self.providers
            .iter()
            .any(|p| p.id() == id && !p.formats(bare).is_empty() && !matches!(p.live(), Ok(None)))
    }

    fn local_decline(&self, model: &str, quota: bool) -> Option<Decline> {
        let ids = self.providers.iter().map(|p| p.id()).collect::<Vec<_>>();
        let (id, model) = route::route(model, &ids)?;
        let p = self.providers.iter().find(|p| p.id() == id)?;
        if p.formats(model).is_empty() {
            return Some(Decline::Unavailable);
        }
        let Ok(Some(creds)) = p.live() else {
            return Some(Decline::Unavailable);
        };
        if quota
            && let Some((_, name)) = self.whose(p.as_ref(), &creds)
            && let Ok(inputs) =
                routing::Inputs::read(&self.store, &id, &self.places.config, &self.places.snapshot)
            && inputs.exhausted(&name)
        {
            return Some(Decline::Quota);
        }
        None
    }
}

impl Mesh for App {
    fn allowed(&self, key: &Access) -> bool {
        matches!(self.peer_permission(&key.id), Ok(Some(_)))
    }
    fn capabilities(&self, key: &Access) -> Option<Value> {
        let cfg = self.mesh_settings().ok()?;
        let share = self.peer_permission(&key.id).ok()??;
        let mut caps = Capabilities {
            protocol: 1,
            version: env!("CARGO_PKG_VERSION").into(),
            providers: vec![],
            models: vec![],
            aliases: vec![],
            fallback: false,
            formats: ["chat", "responses", "messages", "gemini"]
                .map(String::from)
                .to_vec(),
            streaming: true,
            route: share.then_some(cfg.order),
        };
        if let Some(scope) = &key.scope {
            caps.aliases.clone_from(&scope.aliases);
            caps.fallback = scope.fallback.is_some();
        } else {
            for p in &self.providers {
                let models = route::models(p.id())
                    .iter()
                    .filter(|m| !p.formats(route::bare(m)).is_empty())
                    .map(|m| (p.id().to_owned(), m.to_string()))
                    .collect::<Vec<_>>();
                if !models.is_empty() && matches!(p.live(), Ok(Some(_))) {
                    caps.providers.push(p.id().into());
                    caps.models.extend(models);
                }
            }
        }
        serde_json::to_value(caps).ok()
    }

    fn decline(&self, key: &Access, model: &str, quota: bool) -> Option<Decline> {
        if key.scope.is_some() {
            return None;
        }
        self.local_decline(model, quota)
    }

    fn models(&self, local: &mut Vec<(String, String)>) {
        let Ok(cfg) = self.mesh_settings() else {
            local.clear();
            return;
        };
        if !cfg.order.iter().any(|n| n == "local") {
            local.clear()
        }
        let mut seen: HashSet<_> = local.iter().map(|(_, name)| name.clone()).collect();
        for name in cfg.order {
            if let Some(c) = cfg.peers.get(&name).and_then(|p| self.mesh.report(p)) {
                for (id, m) in c
                    .models
                    .into_iter()
                    .chain(c.aliases.into_iter().map(|a| ("remuda".into(), a)))
                {
                    if seen.insert(m.clone()) {
                        local.push((id, m))
                    }
                }
            }
        }
    }

    fn dispatch(&self, request: Request<'_>, out: &mut dyn Write) -> Option<Result<(), Refusal>> {
        let error = |status, message: &str| {
            Some(Err(Refusal {
                status,
                message: message.into(),
                retry_after_secs: None,
            }))
        };
        let Ok(cfg) = self.mesh_settings() else {
            return error(503, "invalid mesh configuration");
        };
        if cfg.order == ["local"] {
            return None;
        }
        let Some(model) = request.body["model"].as_str().filter(|m| !m.is_empty()) else {
            return error(400, "missing model");
        };
        let f = cfg.fallback;
        for (i, name) in cfg.order.iter().enumerate() {
            let more = i + 1 < cfg.order.len();
            let Some(p) = cfg.peers.get(name) else {
                if more {
                    if !self.can_serve(model) {
                        self.mesh.note(name, "No matching capability");
                        continue;
                    }
                    match self.local_decline(model, f.quota) {
                        Some(Decline::Quota) => {
                            self.mesh.note(name, "Quota exhausted");
                            continue;
                        }
                        Some(Decline::Unavailable) if f.unavailable => {
                            self.mesh.note(name, "Unavailable");
                            continue;
                        }
                        _ => {}
                    }
                }
                self.mesh.note(name, "Local execution");
                return None;
            };
            if more && f.connection && self.mesh.offline(p) {
                self.mesh.note(name, transport::OFFLINE);
                continue;
            }
            if let Some(c) = self.mesh.report(p)
                && !c.accepts(model)
            {
                self.mesh.note(name, "No matching capability");
                continue;
            }
            match p.send(&request, out, f, more) {
                Ok(result) => {
                    self.mesh.note(name, result);
                    return Some(Ok(()));
                }
                Err(transport::Failure::Skip(reason)) => {
                    if reason == transport::OFFLINE {
                        self.mesh.remember(
                            p,
                            Sample {
                                at: Instant::now(),
                                latency: 0,
                                result: Err(transport::OFFLINE),
                            },
                        );
                    }
                    self.mesh.note(name, reason);
                }
                Err(transport::Failure::Stop(reason)) => {
                    self.mesh.note(name, reason);
                    return error(502, reason);
                }
            }
        }
        error(503, "no mesh destination available")
    }
}
