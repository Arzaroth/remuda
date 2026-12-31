use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, anyhow, bail};
use jiff::Zoned;
use serde_json::{Value, json};

use crate::auto;
use crate::browser;
use crate::commands::{self, RefreshScope};
use crate::config;
use crate::doctor;
use crate::fsx;
use crate::gauge;
use crate::interfaces;
use crate::logbook::{self, By, Event, Kind};
use crate::ops;
use crate::paths;
use crate::pkce;
use crate::provider::{PendingLogin, Provider, UsageRateLimited};
use crate::proxy;
use crate::shown;
use crate::store::Store;
use crate::warm;

mod mesh;
mod relogin;
mod remote;
mod traffic;

use remote::Caller;

const PAGE: &str = include_str!(concat!(env!("OUT_DIR"), "/serve.html"));
const ICON: &str = include_str!("../assets/remuda.svg");

/// `login` is taken out while its `finish` runs; `cancel` stays behind so a
/// cancel can still reach it.
struct Pending {
    provider: &'static str,
    name: String,
    url: String,
    target: remuda_core::capture::LoginTarget,
    login: Option<Box<dyn PendingLogin>>,
    cancel: Box<dyn Fn() + Send + Sync>,
}

pub struct Places {
    pub units: crate::units::Manager,
    /// `units::linger_flag`.
    pub linger: Option<PathBuf>,
    pub snapshot: PathBuf,
    pub config: PathBuf,
    /// Claude Code's `settings.json`, for the artifact hook's vital.
    pub claude_settings: PathBuf,
    /// TokenGauge's binary, which the Usage tab asks for the spend.
    pub tokengauge: Option<PathBuf>,
    /// GitHub's API, which the Versions view asks for releases.
    pub github: String,
    /// Where `serve.url` is, for a restart the page asks for.
    pub runtime: PathBuf,
    /// Where the CLIs are looked for, as `$PATH`.
    pub search: Option<std::ffi::OsString>,
    /// Where the firewall's settings are read from.
    pub etc: PathBuf,
    /// The kernel's routing table, which says the interface LAN traffic uses.
    pub route: PathBuf,
    /// The address other machines reach this one at.
    pub lan_address: fn() -> Option<std::net::IpAddr>,
    /// Every address other machines could use, with its interface.
    pub interfaces: fn() -> Vec<(String, std::net::IpAddr)>,
    /// How remote access listens on one of them.
    pub bind: crate::remote::doors::Bind,
}

impl Places {
    pub fn from_env() -> Self {
        Places {
            units: crate::units::Manager::from_env(),
            snapshot: paths::tokengauge_snapshot(),
            config: paths::config_file(),
            linger: crate::units::linger_flag(),
            claude_settings: paths::claude_settings(),
            tokengauge: selvedge::proc::installed("tokengauge"),
            github: crate::versions::GITHUB.to_owned(),
            runtime: paths::runtime_dir(),
            search: std::env::var_os("PATH"),
            etc: PathBuf::from("/etc"),
            route: PathBuf::from("/proc/net/route"),
            lan_address: proxy::lan_address,
            interfaces: interfaces::here,
            bind: crate::remote::doors::bind,
        }
    }
}

/// TokenGauge's export is a process and a read of a year of records, so one
/// answer serves every view of the tab for a minute.
const SPEND_FRESH: Duration = Duration::from_secs(60);

/// GitHub allows 60 unsigned requests an hour, and a check spends two.
const VERSIONS_FRESH: Duration = Duration::from_secs(15 * 60);

/// firewall-cmd is a Python program, too slow to run on every state.
const FIREWALL_FRESH: Duration = Duration::from_secs(10);

/// A port, and the address of this machine others reach it at: none for the
/// one the default route leaves from.
type Facing = (u16, Option<std::net::IpAddr>);

type Renewal = OnceLock<Result<(), remuda_proxy::Refusal>>;

/// The last firewall verdicts, asked on a thread of its own so that no
/// request waits on firewall-cmd under the store's lock.
#[derive(Default)]
struct FirewallSeen {
    verdicts: HashMap<Facing, (Instant, Option<proxy::firewall::Verdict>)>,
    asking: HashSet<Facing>,
    /// Moves when a verdict does, so the page hears of it.
    changes: u64,
}

pub struct App {
    store: Store,
    places: Places,
    providers: Vec<Box<dyn crate::proxy::Inference>>,
    /// Providers this run does not serve, whose stored logins the config
    /// may still name.
    left_out: Vec<String>,
    token: String,
    port: u16,
    open: Box<dyn Opener>,
    pending: Mutex<HashMap<String, Pending>>,
    auto: Mutex<BTreeMap<String, Value>>,
    /// `provider/name` to what keep-warm last did for that login.
    warm: Mutex<BTreeMap<String, Value>>,
    proxy: proxy::Control,
    routes: proxy::scoped::Memory,
    mesh: mesh::State,
    relogins: relogin::Sessions,
    traffic: proxy::traffic::Feed,
    /// Provider to why the proxy last turned its active login down, until
    /// it next spends it.
    refused: Mutex<BTreeMap<String, String>>,
    renewals: Mutex<BTreeMap<&'static str, Weak<Renewal>>>,
    spent: Mutex<BTreeMap<(u32, bool), (Instant, Value)>>,
    versions: Mutex<Option<(Instant, Value)>>,
    firewall: Mutex<FirewallSeen>,
    doors: crate::remote::doors::Doors,
    throttle: Mutex<crate::remote::auth::Throttle>,
    me: OnceLock<Weak<App>>,
}

/// The latest events the page's Log shows; `remuda log` reaches further back.
const LOG_SHOWN: usize = 500;

/// Where the page's sign-ins open.
pub trait Opener: Send + Sync {
    /// Where one opens with these settings; none leaves it to the page.
    fn opens_in(&self, login: &config::Login) -> Option<String>;
    /// False when nothing could open it.
    fn open(&self, url: &str, profile: &Path, login: &config::Login) -> bool;
}

/// The desktop's browsers.
pub struct Desktop;

impl Opener for Desktop {
    fn opens_in(&self, login: &config::Login) -> Option<String> {
        let choice = browser::choose(login.browser.as_deref(), login.window);
        choice.displayed().then(|| choice.describe())
    }

    fn open(&self, url: &str, profile: &Path, login: &config::Login) -> bool {
        browser::choose(login.browser.as_deref(), login.window).open(url, profile)
    }
}

/// `--no-browser`: the page opens sign-ins in a tab of its own.
pub struct Nowhere;

impl Opener for Nowhere {
    fn opens_in(&self, _: &config::Login) -> Option<String> {
        None
    }

    fn open(&self, _: &str, _: &Path, _: &config::Login) -> bool {
        false
    }
}

/// What a round decided, without its reasons, whose figures move every round.
fn gist(seen: &Value) -> (&Value, &Value) {
    let action = &seen["decision"]["action"];
    (&action["kind"], &action["to"])
}

/// Runs auto mode beside the page: when the store, TokenGauge's snapshot or
/// the config changes, and every minute so a schedule takes effect on time.
pub fn watch(app: std::sync::Arc<App>) {
    let probing = Arc::downgrade(&app);
    std::thread::spawn(move || {
        while let Some(app) = probing.upgrade() {
            app.probe_mesh();
            drop(app);
            std::thread::sleep(Duration::from_secs(20));
        }
    });
    std::thread::spawn(move || {
        let mut seen = None;
        let mut last: Option<std::time::Instant> = None;
        loop {
            app.relogins.expire();
            let now = app.fingerprint();
            if seen.as_ref() != Some(&now)
                || last.is_none_or(|l| l.elapsed() >= std::time::Duration::from_secs(60))
            {
                app.apply_proxy();
                app.auto_round(&Zoned::now());
                app.warm_round(jiff::Timestamp::now());
                seen = Some(app.fingerprint());
                last = Some(std::time::Instant::now());
            }
            std::thread::sleep(std::time::Duration::from_secs(5));
        }
    });
}

/// The listener a request came in by.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Door {
    /// 127.0.0.1: this machine's own programs, a front end such as
    /// `tailscale serve` among them.
    #[default]
    Loopback,
    Remote,
}

#[derive(Default)]
pub struct Request<'a> {
    pub method: &'a str,
    pub path: &'a str,
    pub host: Option<&'a str>,
    pub origin: Option<&'a str>,
    pub token: Option<&'a str>,
    pub cookie: Option<&'a str>,
    pub door: Door,
    pub peer: Option<std::net::IpAddr>,
    pub forwarded_for: Option<&'a str>,
    pub forwarded_proto: Option<&'a str>,
    pub body: &'a str,
}

pub use remuda_proxy::http::Response;

fn hostname() -> Option<String> {
    let mut buf = [0u8; 256];
    if unsafe { libc::gethostname(buf.as_mut_ptr().cast(), buf.len()) } != 0 {
        return None;
    }
    let end = buf.iter().position(|&b| b == 0)?;
    let name = std::str::from_utf8(&buf[..end]).ok()?;
    (!name.is_empty()).then(|| name.to_owned())
}

fn sent_config(body: &Value) -> Result<config::Config> {
    serde_json::from_value(body.get("config").cloned().unwrap_or(json!({})))
        .context("config is not a valid config")
}

fn capture(run: impl FnOnce(&mut dyn Write) -> Result<()>) -> Result<Value> {
    let mut out = Vec::new();
    run(&mut out)?;
    Ok(json!({"message": String::from_utf8_lossy(&out).trim()}))
}

impl App {
    pub fn new(
        store: Store,
        places: Places,
        providers: Vec<Box<dyn crate::proxy::Inference>>,
        token: String,
        port: u16,
        open: Box<dyn Opener>,
    ) -> Self {
        App {
            store,
            places,
            providers,
            left_out: Vec::new(),
            token,
            port,
            open,
            pending: Mutex::new(HashMap::new()),
            auto: Mutex::new(BTreeMap::new()),
            warm: Mutex::new(BTreeMap::new()),
            proxy: proxy::Control::default(),
            routes: Default::default(),
            mesh: Default::default(),
            relogins: Default::default(),
            traffic: Default::default(),
            refused: Mutex::new(BTreeMap::new()),
            renewals: Mutex::new(BTreeMap::new()),
            spent: Mutex::new(BTreeMap::new()),
            versions: Mutex::new(None),
            firewall: Mutex::default(),
            doors: Default::default(),
            throttle: Mutex::default(),
            me: OnceLock::new(),
        }
    }

    pub fn leaving_out(mut self, ids: Vec<String>) -> Self {
        self.left_out = ids;
        self
    }

    /// Starts the proxy and remote access when their settings say so. The
    /// listeners hold the app weakly, so they stop answering once it is gone.
    pub fn start(self: &Arc<Self>) {
        let _ = self.me.set(Arc::downgrade(self));
        self.apply_proxy();
        self.keep_remote();
    }

    fn apply_proxy(&self) {
        let Some(me) = self.me.get() else {
            return;
        };
        match self.proxy_file().read() {
            Ok(settings) => self.proxy.apply(me.clone(), settings.bind()),
            Err(e) => eprintln!("warning: the proxy is not running: {e:#}"),
        }
    }

    /// Pings each login named in `[warm]` whose 5-hour window has closed,
    /// one at a time, never holding the store lock across a ping.
    pub fn warm_round(&self, now: jiff::Timestamp) {
        let Ok(loaded) = config::load(&self.places.config) else {
            return;
        };
        let warm = loaded.config.warm;
        let mut memory = self.warm.lock().unwrap().clone();
        memory.retain(|key, _| {
            key.split_once('/').is_some_and(|(p, n)| {
                warm.get(p)
                    .is_some_and(|names| names.iter().any(|x| x == n))
            })
        });
        if warm.is_empty() {
            *self.warm.lock().unwrap() = memory;
            return;
        }
        let usage = gauge::read(&self.places.snapshot);
        let mut actives = BTreeMap::new();
        let switches = {
            let Ok(_lock) = self.store.lock() else {
                return;
            };
            for id in warm.keys() {
                let active = match self.providers().into_iter().find(|p| p.id() == id) {
                    Some(p) => ops::sync_live(&self.store, p)
                        .map_err(|e| format!("{e:#}"))
                        .and_then(|live| warm::active(&live)),
                    None => Err(format!("remuda has no provider {id:?}")),
                };
                actives.insert(id.clone(), active);
            }
            remuda_core::switches::switches(&self.store)
        };
        let last = |p: &str, n: &str| {
            let m = memory.get(&format!("{p}/{n}"))?;
            Some(warm::Last {
                at: m["lastPing"].as_i64()?,
                ok: m["lastOk"].as_bool().unwrap_or(true),
            })
        };
        let active = |id: &str| actives.get(id).cloned().unwrap_or(Ok(None));
        let planned = warm::plan(&warm, usage.as_ref(), &switches, &active, &last, now);
        let mut pinged = false;
        for planned in planned {
            let key = format!("{}/{}", planned.provider, planned.name);
            let before = memory.get(&key).cloned().unwrap_or_else(|| json!({}));
            let due = match planned.due {
                warm::Due::Now
                    if crate::session::in_use(&self.store, &planned.provider, &planned.name) =>
                {
                    warm::Due::Not("in a `remuda run` session".into())
                }
                due => due,
            };
            let mut seen = match due {
                warm::Due::Open { resets_at } => {
                    json!({"state": "open", "resetsAt": resets_at.as_millisecond()})
                }
                warm::Due::Not(_) if before["state"] == "failed" => before.clone(),
                warm::Due::Not(why) => json!({"state": "waiting", "why": why}),
                warm::Due::Now => {
                    let Some(p) = self
                        .providers
                        .iter()
                        .map(|p| p.as_ref())
                        .find(|p| p.id() == planned.provider)
                    else {
                        continue;
                    };
                    let creds = {
                        let Ok(_lock) = self.store.lock() else {
                            continue;
                        };
                        ops::sync_live(&self.store, p).and_then(|live| {
                            if crate::session::in_use(&self.store, p.id(), &planned.name) {
                                bail!("a `remuda run` session started on it");
                            }
                            let active = warm::active(&live).map_err(anyhow::Error::msg)?;
                            warm::creds(&self.store, p, &planned.name, active.as_deref())
                        })
                    };
                    let done = creds.and_then(|c| proxy::ping(p, &c));
                    let at = fsx::now_ms();
                    match done {
                        Ok(model) => {
                            pinged = true;
                            eprintln!("keep warm: opened {key}'s 5-hour window on {model}");
                            logbook::note(
                                &self.store,
                                Event::new(
                                    Kind::Warm,
                                    true,
                                    format!("opened the 5-hour window on {model}"),
                                )
                                .about(&planned.provider, Some(&planned.name)),
                            );
                            json!({"state": "pinged", "at": at, "model": model,
                                   "lastPing": at, "lastOk": true})
                        }
                        Err(e) => {
                            let error = format!("{e:#}");
                            if before["error"].as_str() != Some(error.as_str()) {
                                eprintln!("keep warm: could not ping {key}: {error}");
                                logbook::note(
                                    &self.store,
                                    Event::new(
                                        Kind::Warm,
                                        false,
                                        format!("could not ping: {error}"),
                                    )
                                    .about(&planned.provider, Some(&planned.name)),
                                );
                            }
                            json!({"state": "failed", "at": at, "error": error,
                                   "lastPing": at, "lastOk": false})
                        }
                    }
                }
            };
            for k in ["lastPing", "lastOk"] {
                if seen.get(k).is_none()
                    && let Some(v) = before.get(k)
                {
                    seen[k] = v.clone();
                }
            }
            memory.insert(key, seen);
        }
        *self.warm.lock().unwrap() = memory;
        if pinged {
            gauge::nudge(&self.places.snapshot);
        }
    }

    /// One round of auto mode: decide for every CLI config.toml sets up, and
    /// switch the ones it is on for. What it decided is kept for the page.
    pub fn auto_round(&self, now: &Zoned) {
        let config = match config::load(&self.places.config) {
            Ok(l) => l.config,
            Err(e) => {
                let mut seen = self.auto.lock().unwrap();
                if seen.get("error").and_then(Value::as_str) != Some(&format!("{e:#}")) {
                    eprintln!("auto mode: {e:#}");
                    logbook::note(&self.store, Event::new(Kind::Auto, false, format!("{e:#}")));
                }
                *seen = BTreeMap::from([("error".to_owned(), json!(format!("{e:#}")))]);
                return;
            }
        };
        let mut usage = gauge::read(&self.places.snapshot);
        let Ok(_lock) = self.store.lock() else {
            return;
        };
        let switches = remuda_core::switches::switches(&self.store);
        let plans = crate::planned::read(&self.store, now.timestamp().as_millisecond());
        let before = self.auto.lock().unwrap().clone();
        let mut after = BTreeMap::new();
        let mut switched = false;
        for (id, settings) in &config.auto {
            let Some(p) = self.providers().into_iter().find(|p| p.id() == id) else {
                continue;
            };
            if !settings.enabled {
                after.insert(id.clone(), json!({"enabled": false}));
                continue;
            }
            let synced = ops::sync_live(&self.store, p);
            let switched_at = switches.get(id).copied();
            let at = now.timestamp().as_millisecond();
            if let (Ok(live), Ok(plans), Some(usage)) = (&synced, &plans, &mut usage) {
                crate::planned::forecast(plans, usage, at, id, Some(live), switched_at);
            }
            let in_use = |name: &str| crate::session::in_use(&self.store, p.id(), name);
            let cx = auto::Context {
                schedules: &config.schedules,
                usage: usage.as_ref(),
                switched_at,
                now,
                in_use: &in_use,
            };
            let readable = synced.is_ok() && (!settings.balance || plans.is_ok());
            let decision = match (synced, &plans) {
                (Err(e), _) => auto::Decision::hold(format!("{e:#}")),
                (_, Err(e)) if settings.balance => auto::Decision::hold(format!("{e:#}")),
                (Ok(live), _) => auto::assess(settings, p, &live, &cx),
            };
            let mut seen = json!({"enabled": true, "at": at, "decision": decision});
            let last = before.get(id.as_str());
            if let Some(prev) = last.and_then(|l| l.get("switched")) {
                seen["switched"] = prev.clone();
            }
            let ready = || match remuda_core::process::sessions_open(p) {
                Some(busy) => bail!("{busy}"),
                None => Ok(()),
            };
            if let auto::Action::Switch { to, why } = &decision.action {
                match ops::switch_when(&self.store, p, to, false, By::Auto, Some(why), &ready) {
                    Ok(message) => {
                        eprintln!("auto mode: {message}: {why}");
                        seen["switched"] = json!({"at": at, "to": to, "why": why});
                        switched = true;
                    }
                    Err(e) => {
                        seen["error"] = json!(format!("{e:#}"));
                        if last.map(|l| &l["error"]) != Some(&seen["error"]) {
                            eprintln!("auto mode: could not switch {} to {to}: {e:#}", p.name());
                            logbook::note(
                                &self.store,
                                Event::new(
                                    Kind::Switch,
                                    false,
                                    format!("could not switch to {to}: {e:#}"),
                                )
                                .about(p.id(), None)
                                .by(By::Auto),
                            );
                        }
                    }
                }
            } else if last.map(gist) != Some(gist(&seen)) {
                let action = &seen["decision"]["action"];
                let kind = action["kind"].as_str().unwrap_or_default();
                let why = action["why"].as_str().unwrap_or_default();
                eprintln!("auto mode: {} {kind}: {why}", p.name());
                logbook::note(
                    &self.store,
                    Event::new(Kind::Auto, readable, format!("{kind}: {why}")).about(p.id(), None),
                );
            }
            after.insert(id.clone(), seen);
        }
        drop(_lock);
        if switched {
            gauge::nudge(&self.places.snapshot);
        }
        *self.auto.lock().unwrap() = after;
    }

    fn providers(&self) -> Vec<&(dyn Provider + 'static)> {
        self.providers
            .iter()
            .map(|p| p.as_ref() as &dyn Provider)
            .collect()
    }

    fn proxy_file(&self) -> proxy::settings::File {
        proxy::settings::File::at(self.store.root().join(".proxy.json"))
    }

    /// The firewall in front of the proxy's port, while other machines are
    /// meant to reach it.
    fn proxy_firewall(&self, s: &proxy::settings::Settings) -> Option<proxy::firewall::Verdict> {
        if !(s.enabled && s.lan) {
            return None;
        }
        let port = self.proxy.status().0.map_or(s.port, |a| a.port());
        self.firewall((port, None))
    }

    fn firewall(&self, facing: Facing) -> Option<proxy::firewall::Verdict> {
        let mut seen = self.firewall.lock().ok()?;
        let known = seen.verdicts.get(&facing);
        let fresh = known.is_some_and(|(at, _)| at.elapsed() < FIREWALL_FRESH);
        let verdict = known.and_then(|(_, v)| v.clone());
        if !fresh
            && !seen.asking.contains(&facing)
            && let Some(me) = self.me.get().and_then(Weak::upgrade)
        {
            seen.asking.insert(facing);
            std::thread::spawn(move || me.ask_firewall(facing));
        }
        verdict
    }

    fn ask_firewall(&self, facing: Facing) {
        let (port, address) = facing;
        let interface = match address {
            None => proxy::default_interface(&self.places.route),
            Some(ip) => interfaces::of(&(self.places.interfaces)(), ip).map(str::to_owned),
        };
        let verdict = proxy::firewall::check(
            &self.places.etc,
            self.places.search.as_deref(),
            interface.as_deref(),
            port,
        );
        if let Ok(mut seen) = self.firewall.lock() {
            let before = seen
                .verdicts
                .insert(facing, (Instant::now(), verdict.clone()));
            if before.map(|(_, v)| v) != Some(verdict) {
                seen.changes += 1;
            }
            seen.asking.remove(&facing);
        }
    }

    fn certificate_state(&self, s: &proxy::settings::Settings) -> Value {
        let info = s.https.as_ref().and_then(|c| c.inspect(fsx::now_ms()).ok());
        let fingerprint = info.as_ref().map(|c| &c.fingerprint);
        let pending = self.proxy_file().pending_lan(s).ok().flatten();
        let registration = inferfolio::credentials::digest(
            json!([s.https, s.public_url, s.port, s.lan, fingerprint, pending])
                .to_string()
                .as_bytes(),
        );
        let suggested = pending
            .clone()
            .or_else(|| s.public_url.clone())
            .or_else(|| {
                (self.places.lan_address)()
                    .map(|ip| format!("https://{}", std::net::SocketAddr::new(ip, s.port)))
            });
        json!({
            "registration": registration,
            "suggested": suggested,
            "pendingLan": pending,
            "fingerprint": fingerprint,
            "selfIssued": info.as_ref().is_some_and(|c| c.self_issued),
            "expires": info.as_ref().map(|c| c.expires),
        })
    }

    /// A settings file that cannot be read shows as the proxy's error, not as
    /// a page that cannot load.
    fn proxy_state(&self, local: bool) -> Value {
        let (s, unreadable) = match self.proxy_file().read() {
            Ok(s) => (s, None),
            Err(e) => (proxy::settings::Settings::default(), Some(format!("{e:#}"))),
        };
        let (running, error) = self.proxy.status();
        let error = unreadable.or(error);
        let host = if s.lan {
            (self.places.lan_address)().map(|ip| ip.to_string())
        } else {
            Some("127.0.0.1".to_owned())
        };
        let scheme = if s.https.is_some() { "https" } else { "http" };
        let origin = s.public_url.clone().unwrap_or_else(|| {
            format!(
                "{scheme}://{}:{}",
                host.as_deref().unwrap_or("127.0.0.1"),
                running.map_or(s.port, |a| a.port())
            )
        });
        let providers: Vec<Value> = self
            .providers
            .iter()
            .filter_map(|p| {
                let models = proxy::route::models(p.id());
                let mut formats = Vec::new();
                for m in models {
                    for f in p.formats(proxy::route::bare(m)) {
                        if !formats.contains(&f.name()) {
                            formats.push(f.name());
                        }
                    }
                }
                (!formats.is_empty())
                    .then(|| json!({"provider": p.id(), "models": models, "formats": formats}))
            })
            .collect();
        json!({
            "enabled": s.enabled,
            "port": s.port,
            "lan": s.lan,
            "https": s.https.is_some(),
            "certificate": local.then(|| self.certificate_state(&s)),
            "publicUrl": s.public_url,
            "host": host,
            "firewall": self.proxy_firewall(&s),
            "running": running.map(|a| a.port()),
            "error": error,
            "routes": providers,
            "baseUrls": {"openai": format!("{origin}/v1"), "claude": origin},
            "keys": s.keys,
        })
    }

    fn health(&self, lives: &[commands::Live]) -> Value {
        let vitals = doctor::vitals(&doctor::Checkup {
            store: &self.store,
            lives,
            units: &self.places.units,
            linger: self.places.linger.as_deref(),
            snapshot: &self.places.snapshot,
            config: &self.places.config,
            serving: Some((
                env!("CARGO_PKG_VERSION").to_owned(),
                crate::dirs::is_service(false),
            )),
            search: self.places.search.as_deref(),
            here: None,
            claude_settings: &self.places.claude_settings,
            now: fsx::now_ms(),
        });
        json!({
            "vitals": vitals,
            "tokengauge": self.places.snapshot.exists(),
            "switchedAt": remuda_core::switches::switches(&self.store),
        })
    }

    /// Only the store's JSON files count: the temp files its writes go
    /// through and the redirect pages kept there without `$XDG_RUNTIME_DIR`
    /// would wake every page for nothing. Links are followed, since a write
    /// goes through them to the file they name.
    pub fn fingerprint(&self) -> Vec<(PathBuf, SystemTime, u64)> {
        let stamp = |path: PathBuf| {
            let meta = std::fs::metadata(&path).ok()?;
            Some((path, meta.modified().unwrap_or(UNIX_EPOCH), meta.len()))
        };
        let entries = |dir: &Path| {
            std::fs::read_dir(dir)
                .into_iter()
                .flatten()
                .flatten()
                .map(|e| e.path())
                .collect::<Vec<_>>()
        };
        let is_json = |p: &PathBuf| p.extension().is_some_and(|x| x == "json" || x == "jsonl");
        let mut files = Vec::new();
        for path in entries(self.store.root()) {
            if path.is_dir() {
                files.extend(entries(&path).into_iter().filter(is_json));
            } else if is_json(&path) {
                files.push(path);
            }
        }
        files.push(self.places.snapshot.clone());
        files.extend(crate::value::history_paths(&self.places.snapshot));
        files.push(self.places.config.clone());
        let mut seen: Vec<_> = files.into_iter().filter_map(stamp).collect();
        seen.sort();
        if let Ok(firewall) = self.firewall.lock() {
            seen.push((PathBuf::from("firewall"), UNIX_EPOCH, firewall.changes));
        }
        seen.push((PathBuf::from("doors"), UNIX_EPOCH, self.doors.changes()));
        seen.push((PathBuf::from("traffic"), UNIX_EPOCH, self.traffic.count()));
        seen
    }

    /// A stream outlives one `Response`, so the listener serves it itself.
    pub fn streams(&self, req: &Request) -> bool {
        req.method == "GET" && req.path == "/api/events"
    }

    pub fn handle(&self, req: &Request) -> Response {
        let caller = match self.admit(req) {
            Ok(caller) => caller,
            Err(refused) => return refused,
        };
        if let Some(answer) = self.session_route(req, &caller) {
            return answer;
        }
        match (req.method, req.path) {
            ("GET", "/") => {
                let page = Response::new(200, "text/html; charset=utf-8", PAGE.to_owned());
                // Another port of this host shares the cookie, so a page there
                // could frame this one signed in.
                match caller.remote {
                    true => page.with("X-Frame-Options", "DENY".to_owned()),
                    false => page,
                }
            }
            ("GET", "/favicon.svg") => Response::new(200, "image/svg+xml", ICON.to_owned()),
            (_, path) if path.starts_with("/api/") => {
                match self.api(req.method, path, req.body, &caller) {
                    Ok(v) => Response::json(200, v),
                    Err(e) => Response::json(400, json!({"error": format!("{e:#}")})),
                }
            }
            _ => Response::json(404, json!({"error": "not found"})),
        }
    }

    /// The spend over the last `days`, as TokenGauge exports it (`by_hour`, a
    /// row per hour), with the stored logins its digests name; or why there is
    /// none.
    fn spend(&self, days: u32, by_hour: bool) -> Value {
        if let Ok(spent) = self.spent.lock()
            && let Some((at, answer)) = spent.get(&(days, by_hour))
            && at.elapsed() < SPEND_FRESH
        {
            return answer.clone();
        }
        let answer = match crate::usage::spend(self.places.tokengauge.as_deref(), days, by_hour) {
            Ok(mut export) => {
                let providers = self.providers();
                let aliases = crate::usage::aliases(&self.store, &providers);
                crate::usage::merge_aliases(&mut export, &aliases);
                json!({
                    "export": export,
                    "logins": crate::usage::logins(&self.store, &providers, &aliases),
                    "aliases": aliases,
                })
            }
            Err(e) => json!({ "unavailable": format!("{e:#}") }),
        };
        if let Ok(mut spent) = self.spent.lock() {
            spent.insert((days, by_hour), (Instant::now(), answer.clone()));
        }
        answer
    }

    /// What a week of each login bought: its weekly windows, from
    /// TokenGauge's history, against the spend of the last 400 days by the
    /// hour.
    fn value(&self) -> Value {
        let spent = self.spend(logbook::VALUE_DAYS, true);
        let Some(export) = spent.get("export").and_then(|e| {
            serde_json::from_value::<inferfolio::usage::export::UsageExport>(e.clone()).ok()
        }) else {
            return json!({ "unavailable": spent.get("unavailable") });
        };
        let logins = spent.get("logins").cloned().unwrap_or(Value::Null);
        let named = logins.as_object().into_iter().flatten();
        let mut known: std::collections::HashMap<String, String> = named
            .clone()
            .map(|(digest, _)| (digest.clone(), digest.clone()))
            .collect();
        if let Some(aliases) = spent.get("aliases").and_then(Value::as_object) {
            known.extend(
                aliases
                    .iter()
                    .filter_map(|(bare, own)| Some((bare.clone(), own.as_str()?.to_owned()))),
            );
        }
        let mut digests = std::collections::HashMap::new();
        for removed in [false, true] {
            for (digest, l) in named.clone() {
                let gone = l.get("removed").and_then(Value::as_bool).unwrap_or(false);
                let (Some(provider), Some(name)) = (
                    l.get("provider").and_then(Value::as_str),
                    l.get("name").and_then(Value::as_str),
                ) else {
                    continue;
                };
                if gone == removed {
                    digests
                        .entry((provider.to_owned(), name.to_owned()))
                        .or_insert_with(|| digest.clone());
                }
            }
        }
        let history = match crate::value::history(&self.places.snapshot) {
            Ok(history) => history,
            Err(e) => return json!({ "unavailable": format!("{e:#}") }),
        };
        let resets = match logbook::resets(&self.store) {
            Ok(resets) => resets,
            Err(e) => return json!({ "unavailable": format!("Cannot read reset history: {e:#}") }),
        };
        let now = crate::fsx::now_ms();
        let weeks = crate::value::weeks(
            &history,
            &resets,
            &export,
            &digests,
            &known,
            &jiff::tz::TimeZone::system(),
            now,
        );
        json!({
            "weeks": weeks,
            "logins": logins,
            "matchedUntil": crate::value::matched_until(&export, now),
        })
    }

    fn versions(&self, force: bool) -> Result<Value> {
        if !force
            && let Ok(versions) = self.versions.lock()
            && let Some((at, answer)) = versions.as_ref()
            && at.elapsed() < VERSIONS_FRESH
        {
            return Ok(answer.clone());
        }
        let answer = crate::versions::check(
            &crate::oauth::client()?,
            &self.places.github,
            self.places.tokengauge.as_deref(),
        );
        if let Ok(mut versions) = self.versions.lock() {
            *versions = Some((Instant::now(), answer.clone()));
        }
        Ok(answer)
    }

    fn update(&self, tool: &str) -> Result<Value> {
        let done = match tool {
            "remuda" => crate::versions::update_remuda(&self.places.runtime, self.port),
            "tokengauge" => crate::versions::update_tokengauge(self.places.tokengauge.as_deref()),
            _ => bail!("no such tool"),
        };
        if let Ok(mut versions) = self.versions.lock() {
            *versions = None;
        }
        done
    }

    fn logins(&self, provider: &str) -> Option<Vec<String>> {
        let known = self.providers().iter().any(|p| p.id() == provider)
            || self.left_out.iter().any(|id| id == provider);
        if !known {
            return None;
        }
        let entries = self.store.list(provider).ok()?;
        Some(entries.into_iter().map(|e| e.name).collect())
    }

    fn check_save(&self, config: &config::Config) -> Vec<config::Problem> {
        let here = config::load(&self.places.config)
            .map(|l| l.config)
            .unwrap_or_default();
        config.check(&|id| {
            let mut names = self.logins(id)?;
            names.extend(here.names(id));
            Some(names)
        })
    }

    fn login_settings(&self) -> config::Login {
        config::load(&self.places.config)
            .map(|l| l.config.login)
            .unwrap_or_default()
    }

    /// `opensIn` is a browser of the machine remuda runs on, which is no use
    /// to a page opened from another.
    fn sign_in_settings(&self, caller: &Caller) -> Result<Value> {
        let login = self.login_settings();
        let browsers: Vec<Value> = browser::installed()
            .iter()
            .map(|b| json!({"id": b.id, "name": b.name}))
            .collect();
        Ok(json!({
            "browsers": browsers,
            "browser": login.browser,
            "window": login.window,
            "paste": login.paste,
            "opensIn": self.opens_in(&login, caller),
            "remote": caller.remote,
        }))
    }

    fn opens_in(&self, login: &config::Login, caller: &Caller) -> Option<String> {
        (!caller.remote).then(|| self.open.opens_in(login))?
    }

    fn config(&self) -> Result<Value> {
        let loaded = config::load(&self.places.config)?;
        let problems = loaded.config.check(&|id| self.logins(id));
        Ok(json!({
            "config": loaded.config,
            "version": loaded.version,
            "problems": problems,
            "path": self.places.config,
        }))
    }

    fn api(&self, method: &str, path: &str, body: &str, caller: &Caller) -> Result<Value> {
        let body: Value = if body.trim().is_empty() {
            json!({})
        } else {
            serde_json::from_str(body).context("the request body is not JSON")?
        };
        let text = |k: &str| body.get(k).and_then(Value::as_str);
        let flag = |k: &str| body.get(k).and_then(Value::as_bool).unwrap_or(false);
        let spec = || text("name").context("name is required");
        let providers = self.providers();
        let store = &self.store;
        if let Some(view) = path.strip_prefix("/api/usage/") {
            let days = body
                .get("days")
                .and_then(Value::as_u64)
                .map_or(30, |d| d.clamp(1, 400)) as u32;
            return match view {
                "spend" => Ok(self.spend(days, false)),
                "value" => Ok(self.value()),
                "requests" => {
                    let keys = self
                        .proxy_file()
                        .read()
                        .map(|s| s.keys.into_iter().map(|k| (k.id, k.name)).collect())
                        .unwrap_or_default();
                    crate::usage::proxied(store, &keys, days)
                }
                _ => bail!("no such usage view"),
            };
        }
        match (method, path) {
            ("POST", "/api/mesh") => {
                if caller.remote {
                    bail!("open the local page to manage mesh peers")
                }
                return self.mesh_api(&body);
            }
            ("GET", "/api/token") => return Ok(json!({})),
            ("POST", "/api/watch/add" | "/api/watch/remove") => {
                if caller.remote {
                    bail!("open the local page to manage watched machines");
                }
                if path == "/api/watch/remove" {
                    crate::watch::remove(
                        store,
                        spec()?,
                        Some(
                            text("registration")
                                .context("reload Status before removing a watch")?,
                        ),
                    )?;
                    return Ok(json!({"message":"Stopped watching this machine"}));
                }
                let fingerprint = match body.get("fingerprint") {
                    Some(Value::String(pin)) => Some(pin.as_str()),
                    Some(Value::Null) => None,
                    _ => bail!("choose the certificate verification method"),
                };
                let name = crate::watch::add(
                    store,
                    text("url").context("proxy URL is required")?,
                    text("name").filter(|n| !n.is_empty()),
                    text("key").context("proxy key is required")?.to_owned(),
                    fingerprint,
                )?;
                return Ok(json!({"message": format!("Watching {name}")}));
            }
            ("POST", "/api/watch/login" | "/api/watch/login/finish") => {
                if caller.remote {
                    bail!("open the local page to renew a watched login");
                }
                let machine = text("machine").context("machine is required")?;
                if path == "/api/watch/login" {
                    return crate::watch::login::begin(
                        store,
                        machine,
                        text("provider").context("provider is required")?,
                        spec()?,
                        Some(text("registration").context("reload Status before signing in")?),
                    );
                }
                crate::watch::login::finish(
                    store,
                    machine,
                    text("id").context("id is required")?,
                    text("binding").context("binding is required")?,
                    text("code"),
                )?;
                return Ok(json!({"renewed": true}));
            }
            ("POST", "/api/proxy/traffic") => {
                return Ok(self.traffic(body["after"].as_u64().unwrap_or(0)));
            }
            ("GET", "/api/versions") => return self.versions(false),
            ("POST", "/api/versions") => return self.versions(flag("force")),
            ("POST", "/api/versions/update") => {
                return self.update(text("tool").context("tool is required")?);
            }
            _ => {}
        }
        // A sign-in waits on the browser, so only it runs without the lock.
        let _lock = if path.starts_with("/api/login") {
            None
        } else {
            let lock = store.lock()?;
            self.recheck(caller)?;
            Some(lock)
        };

        match (method, path) {
            ("GET", "/api/state") => {
                let lives = commands::sync_all(store, &providers)?;
                let mut state = commands::list_json(store, &lives)?;
                state["providers"] = providers
                    .iter()
                    .map(|p| {
                        let warm = crate::proxy::route::cheapest(p.id()).is_some();
                        json!({"id": p.id(), "name": p.name(), "warm": warm, "signsOut": p.signs_out()})
                    })
                    .collect();
                state["health"] = self.health(&lives);
                if !caller.remote {
                    match crate::watch::summaries(store) {
                        Ok(machines) => state["watched"] = machines,
                        Err(_) => {
                            state["watchError"] =
                                json!("Cannot read watched machines. Check remuda watch.")
                        }
                    }
                }
                state["usage"] = gauge::read(&self.places.snapshot).unwrap_or(Value::Null);
                match crate::planned::read(store, fsx::now_ms()) {
                    Ok(mut plans) => {
                        crate::planned::apply(
                            store,
                            &mut state["usage"],
                            &mut plans,
                            fsx::now_ms(),
                            &lives,
                        );
                        state["plannedResets"] = json!(plans);
                    }
                    Err(e) => state["planError"] = json!(format!("{e:#}")),
                }
                state["shown"] = shown::shown(&state);
                state["auto"] = json!(*self.auto.lock().unwrap());
                state["warm"] = json!(*self.warm.lock().unwrap());
                state["proxy"] = self.proxy_state(!caller.remote);
                state["remote"] = self.remote_state(caller);
                Ok(state)
            }
            ("POST", "/api/planned-resets") => {
                let mut out = Vec::new();
                crate::planned::run(
                    serde_json::from_value(body)?,
                    store,
                    &providers,
                    &self.places.snapshot,
                    &mut out,
                )?;
                Ok(json!({"message": String::from_utf8(out)?.trim()}))
            }
            ("GET", "/api/routing") => crate::routing::state(store, &providers),
            ("POST", "/api/routing") => {
                let rules: crate::routing::Routing =
                    serde_json::from_value(body["routing"].clone())?;
                let (previous, _) = crate::routing::editable(store)?;
                if rules.removes_names_from(&previous) {
                    for key in self.proxy_file().read()?.keys {
                        if let Some(scope) = key.scope
                            && !scope.fits(&rules)
                        {
                            bail!(
                                "revoke the scoped key {} before removing or renaming its policy or one of its aliases",
                                key.name
                            );
                        }
                    }
                }
                crate::routing::save(
                    store,
                    &providers,
                    rules,
                    text("version").context("missing routing version")?,
                )
            }
            ("POST", "/api/routing/preview") => {
                let provider =
                    commands::find(&providers, text("provider").context("missing provider")?)?.id();
                let mut rules: crate::routing::Routing =
                    serde_json::from_value(body["routing"].clone())?;
                rules.validate(true)?;
                let mut location: crate::routing::Location =
                    serde_json::from_value(body["location"].clone())?;
                if location.repository.is_none() {
                    if !location.path.is_absolute() {
                        bail!("enter an absolute path");
                    }
                    location.path = location.path.canonicalize()?;
                }
                Ok(serde_json::to_value(rules.preview(
                    store,
                    provider,
                    &location,
                    &self.places.config,
                    &self.places.snapshot,
                )?)?)
            }
            ("GET", "/api/config") => self.config(),
            ("GET", "/api/log") => Ok(json!({ "events": logbook::recent(store, None, LOG_SHOWN) })),
            ("POST", "/api/config/check") => {
                let problems = match sent_config(&body) {
                    Ok(config) => self.check_save(&config),
                    Err(e) => vec![config::Problem {
                        at: "config".into(),
                        message: format!("{e:#}"),
                    }],
                };
                Ok(json!({ "problems": problems }))
            }
            ("POST", "/api/config") => {
                let config = sent_config(&body)?;
                let version = text("version").context("version is required")?;
                let problems = self.check_save(&config);
                if !problems.is_empty() {
                    let list: Vec<String> = problems.iter().map(ToString::to_string).collect();
                    bail!("the config was not saved: {}", list.join("; "));
                }
                config::save(&self.places.config, &config, version)?;
                self.config()
            }
            ("POST", "/api/remote") => self.set_remote(&body),
            ("POST", "/api/proxy/https") => {
                if caller.remote {
                    bail!("open the local page to manage proxy HTTPS");
                }
                let file = self.proxy_file();
                let current = file.read()?;
                if self.certificate_state(&current)["registration"] != body["registration"] {
                    bail!("proxy settings changed, reload the page");
                }
                let message = match text("action") {
                    Some("generate") => {
                        file.self_signed(
                            Some(text("url").context("proxy URL is required")?),
                            flag("replace"),
                        )?;
                        "Certificate saved. Use its fingerprint when pairing a desktop."
                    }
                    Some("off") => {
                        file.disable_https()?;
                        "HTTPS cleared. Remuda listens only on loopback. External forwarding and proxy keys are unchanged."
                    }
                    _ => bail!("unknown proxy HTTPS action"),
                };
                self.apply_proxy();
                if let (_, Some(e)) = self.proxy.status() {
                    bail!("saved, but the proxy is not running: {e}");
                }
                Ok(json!({"message":message}))
            }
            ("POST", "/api/proxy/settings") => {
                let enabled = body.get("enabled").and_then(Value::as_bool);
                let lan = body.get("lan").and_then(Value::as_bool);
                let port = match body.get("port") {
                    None | Some(Value::Null) => None,
                    Some(v) => Some(
                        v.as_u64()
                            .and_then(|p| u16::try_from(p).ok())
                            .filter(|p| *p > 0)
                            .context("port must be a number from 1 to 65535")?,
                    ),
                };
                let settings = self.proxy_file().edit(|s| {
                    if let Some(enabled) = enabled {
                        s.enabled = enabled;
                    }
                    if let Some(port) = port {
                        s.port = port;
                    }
                    if let Some(lan) = lan {
                        s.lan = lan;
                    }
                    Ok(())
                })?;
                self.apply_proxy();
                let (running, error) = self.proxy.status();
                let message = match (running, error, settings.public_url) {
                    (Some(addr), _, Some(url)) => {
                        format!("the proxy listens on {addr}. Clients use {url}")
                    }
                    (Some(addr), _, _) if addr.ip().is_unspecified() => {
                        let every =
                            format!("the proxy listens on every interface, port {}", addr.port());
                        match (self.places.lan_address)() {
                            Some(ip) => format!("{every}; other machines use {ip}"),
                            None => format!("{every}; this machine's LAN address was not found"),
                        }
                    }
                    (Some(addr), _, _) => format!("the proxy listens on {addr}"),
                    (None, Some(e), _) => bail!("saved, but the proxy is not running: {e}"),
                    (None, None, _) => "the proxy is off".to_owned(),
                };
                Ok(json!({"message": message}))
            }
            ("POST", "/api/proxy/keys") => {
                let scope = body
                    .get("scope")
                    .map(|v| serde_json::from_value::<proxy::settings::Scope>(v.clone()))
                    .transpose()?;
                if let Some(scope) = &scope {
                    let (rules, _) = crate::routing::load(store)?;
                    if !scope.fits(&rules) {
                        bail!("save the key's policy and aliases first");
                    }
                }
                let key = self.proxy_file().add_key(spec()?, scope)?;
                Ok(json!({"message": format!("added the key {}", key.name), "id": key.id}))
            }
            ("POST", "/api/proxy/keys/relogin") => {
                let id = text("id").context("id is required")?;
                let allow = body["allow"].as_bool().context("allow must be a boolean")?;
                if allow && self.peer_permission(id)?.is_some() {
                    bail!("remove incoming mesh access before allowing remote sign-in");
                }
                self.proxy_file().edit(|settings| {
                    let key = settings
                        .keys
                        .iter_mut()
                        .find(|k| k.id == id)
                        .context("key no longer exists")?;
                    key.relogin = allow;
                    Ok(())
                })?;
                if !allow {
                    self.relogins.forget(id);
                }
                Ok(
                    json!({"message": if allow { "Remote sign-in allowed for this key" } else { "Remote sign-in disabled for this key" }}),
                )
            }
            ("POST", "/api/proxy/keys/remove") => {
                let id = text("id").context("id is required")?;
                self.proxy_file().remove_key(id)?;
                self.relogins.forget(id);
                Ok(json!({"message": "key removed"}))
            }
            ("POST", "/api/use") => {
                let (p, name) = commands::resolve(store, &providers, spec()?)?;
                let message = ops::switch_by(store, p, &name, flag("discard"), By::Page)?;
                gauge::nudge(&self.places.snapshot);
                Ok(json!({ "message": message }))
            }
            ("POST", "/api/signout") => {
                let p = commands::find(
                    &providers,
                    text("provider").context("provider is required")?,
                )?;
                let message =
                    commands::sign_out(store, &self.places.config, p, flag("discard"), By::Page)?;
                gauge::nudge(&self.places.snapshot);
                Ok(json!({ "message": message }))
            }
            ("POST", "/api/import") => {
                let p = commands::find(
                    &providers,
                    text("provider").unwrap_or(commands::DEFAULT_PROVIDER),
                )?;
                let state = ops::sync_live(store, p)?;
                capture(|out| commands::import(store, p, &state, spec()?, flag("force"), out))
            }
            ("POST", "/api/label") => {
                let (p, name) = commands::resolve(store, &providers, spec()?)?;
                capture(|out| commands::label(store, p, &name, text("text"), out))
            }
            ("POST", "/api/rename") => {
                let (p, name) = commands::resolve(store, &providers, spec()?)?;
                let to = text("to").context("to is required")?;
                capture(|out| commands::rename(store, &self.places.config, p, &name, to, out))
            }
            ("POST", "/api/remove") => {
                let (p, name) = commands::resolve(store, &providers, spec()?)?;
                let state = ops::sync_live(store, p)?;
                capture(|out| commands::remove(store, &self.places.config, p, &state, &name, out))
            }
            ("POST", "/api/reset") => {
                let (p, name) = commands::resolve(store, &providers, spec()?)?;
                ops::sync_live(store, p)?;
                let entry = store
                    .get(p.id(), &name)?
                    .with_context(|| format!("no credential named {}/{name}", p.id()))?;
                let kind = match body.get("kind") {
                    None => None,
                    Some(Value::String(k)) if crate::claude::RESET_KINDS.contains(&k.as_str()) => {
                        Some(k.as_str())
                    }
                    Some(other) => bail!("unknown reset kind {other}"),
                };
                let spent = p.redeem_reset_with_details(&entry, kind).or_else(|e| {
                    let known = kind
                        .filter(|_| e.is::<UsageRateLimited>())
                        .and_then(|k| gauge::known_grant(&self.places.snapshot, store, &entry, k));
                    match known {
                        Some(grant) => p.redeem_grant(&entry, &grant),
                        None => Err(e),
                    }
                });
                let (message, reset) = spent.inspect_err(|e| {
                    logbook::note(
                        store,
                        Event::new(Kind::Reset, false, format!("{e:#}"))
                            .about(p.id(), Some(&name))
                            .by(By::Page),
                    );
                })?;
                let mut event = Event::new(Kind::Reset, true, &message)
                    .about(p.id(), Some(&name))
                    .by(By::Page);
                event.reset = reset;
                logbook::note(store, event);
                gauge::nudge(&self.places.snapshot);
                Ok(json!({ "message": message }))
            }
            ("POST", "/api/refresh") => {
                let only = text("name")
                    .map(|s| commands::resolve(store, &providers, s))
                    .transpose()?;
                let lives = commands::sync_all(store, &providers)?;
                let scope = RefreshScope {
                    only: only.as_ref().map(|(p, name)| (*p, name.as_str())),
                    force: flag("force"),
                    within_min: 60,
                    snapshot: &self.places.snapshot,
                    active_after_ms: config::load(&self.places.config)
                        .map(|l| l.config.refresh)
                        .unwrap_or_default()
                        .active_after_ms(),
                };
                let (mut out, mut err) = (Vec::new(), Vec::new());
                let result = commands::refresh(
                    store,
                    &lives,
                    scope,
                    &mut out,
                    &mut err,
                    &mut commands::Report::default(),
                );
                gauge::nudge(&self.places.snapshot);
                let err = String::from_utf8_lossy(&err).trim().to_owned();
                if let Err(e) = result {
                    bail!("{e}: {err}");
                }
                let out = String::from_utf8_lossy(&out).trim().to_owned();
                Ok(
                    json!({"message": if out.is_empty() { "nothing was due".to_owned() } else { out }}),
                )
            }
            ("GET", "/api/login/settings") => self.sign_in_settings(caller),
            ("POST", "/api/login/settings") => {
                let window = match text("window") {
                    Some(w) => w.parse().map_err(|e: String| anyhow!(e))?,
                    None => browser::Window::default(),
                };
                let login = config::Login {
                    browser: text("browser").filter(|b| !b.is_empty()).map(str::to_owned),
                    window,
                    paste: flag("paste"),
                };
                if let Some(id) = &login.browser
                    && !browser::BROWSERS.iter().any(|b| b.id == id)
                {
                    bail!("remuda does not know a browser called {id}");
                }
                config::set_login(&self.places.config, login)?;
                self.sign_in_settings(caller)
            }
            ("POST", "/api/login") => {
                let p = commands::find(
                    &providers,
                    text("provider").unwrap_or(commands::DEFAULT_PROVIDER),
                )?;
                let name = spec()?;
                let force = flag("force");
                let target = remuda_core::capture::LoginTarget::read(store, p, name, force)?;
                if flag("again") && !target.exists() {
                    bail!("that login no longer exists");
                }
                if !flag("again") && !force && target.exists() {
                    bail!("{}/{name} already exists", p.id());
                }
                let mut pending = self.pending.lock().map_err(|_| anyhow!("poisoned"))?;
                pending.retain(|_, l| {
                    let keep = l.provider != p.id();
                    if !keep {
                        (l.cancel)();
                    }
                    keep
                });
                let paste = match body.get("paste").and_then(Value::as_bool) {
                    Some(paste) => paste,
                    None => caller.remote || self.login_settings().paste,
                };
                let login = p.begin_login(paste)?;
                let id = pkce::random()?;
                let url = login.url().to_owned();
                let needs_code = login.needs_code();
                let asks_for = login.asks_for();
                let fields = login.fields();
                let local_only = login.local_only();
                let user_code = login.user_code().map(str::to_owned);
                pending.insert(
                    id.clone(),
                    Pending {
                        provider: p.id(),
                        name: name.to_owned(),
                        url: url.clone(),
                        target,
                        cancel: login.canceller(),
                        login: Some(login),
                    },
                );
                drop(pending);
                let opens_in = self.opens_in(&self.login_settings(), caller);
                Ok(
                    json!({"id": id, "url": url, "needsCode": needs_code, "asksFor": asks_for, "fields": fields, "localOnly": local_only, "userCode": user_code, "machine": hostname(), "opensIn": opens_in}),
                )
            }
            ("POST", "/api/login/open") => {
                let id = text("id").context("id is required")?;
                let (url, provider, name) = {
                    let all = self.pending.lock().map_err(|_| anyhow!("poisoned"))?;
                    let pending = all
                        .get(id)
                        .context("that sign-in is no longer open; start it again")?;
                    (pending.url.clone(), pending.provider, pending.name.clone())
                };
                let profile = browser::profile_dir(store.root(), provider, &name);
                let opened =
                    !caller.remote && self.open.open(&url, &profile, &self.login_settings());
                Ok(json!({ "opened": opened }))
            }
            ("POST", "/api/login/finish") => {
                let id = text("id").context("id is required")?;
                let (provider, target, login) = {
                    let mut all = self.pending.lock().map_err(|_| anyhow!("poisoned"))?;
                    let pending = all
                        .get_mut(id)
                        .context("that sign-in is no longer open; start it again")?;
                    let login = pending
                        .login
                        .take()
                        .context("that sign-in is already finishing")?;
                    (pending.provider, pending.target.clone(), login)
                };
                let answers = body
                    .get("fields")
                    .and_then(Value::as_object)
                    .cloned()
                    .unwrap_or_default();
                let done = login.finish_with(text("code"), &answers);
                let claimed = self
                    .pending
                    .lock()
                    .map_err(|_| anyhow!("poisoned"))?
                    .remove(id)
                    .is_some();
                let done = done?;
                if !claimed {
                    bail!("the sign-in was cancelled");
                }
                let p = commands::find(&providers, provider)?;
                let may = || self.recheck(caller);
                let entry = target.save(store, p, done, may)?;
                Ok(json!({"message": remuda_core::capture::stored_message(p, &entry)}))
            }
            ("POST", "/api/login/cancel") => {
                if let Some(id) = text("id")
                    && let Some(pending) = self
                        .pending
                        .lock()
                        .map_err(|_| anyhow!("poisoned"))?
                        .remove(id)
                {
                    (pending.cancel)();
                }
                Ok(json!({}))
            }
            _ => bail!("no such endpoint: {method} {path}"),
        }
    }

    fn renew_proxy_login(&self, p: &dyn proxy::Inference) -> Result<(), remuda_proxy::Refusal> {
        let refuse = |status, message| remuda_proxy::Refusal {
            status,
            message,
            retry_after_secs: None,
        };
        let unavailable = || {
            refuse(
                503,
                format!(
                    "Cannot renew the {} login. Check remuda doctor on the proxy server",
                    p.name()
                ),
            )
        };
        let _lock = self.store.lock().map_err(|_| unavailable())?;
        let current = p
            .live()
            .map_err(|_| unavailable())?
            .ok_or_else(unavailable)?;
        if p.expires_at(&current).is_none_or(|at| at > fsx::now_ms()) {
            return Ok(());
        }
        let state = ops::sync_live(&self.store, p).map_err(|_| unavailable())?;
        let ops::LiveState::Stored { name, synced: true } = state else {
            return Err(refuse(
                401,
                format!(
                    "The active {} login expired. Verify it with remuda doctor on the proxy server",
                    p.name()
                ),
            ));
        };
        let entry = self
            .store
            .get(p.id(), &name)
            .map_err(|_| unavailable())?
            .ok_or_else(unavailable)?;
        let sign_in = || {
            refuse(
                401,
                format!(
                    "{} needs sign-in. Run `{}` on the proxy server",
                    entry.qualified(),
                    commands::sign_in_command(p, &name)
                ),
            )
        };
        if ops::needs_sign_in(&self.store, p, &entry, fsx::now_ms()) {
            return Err(sign_in());
        }
        if !config::load(&self.places.config)
            .map_err(|_| unavailable())?
            .config
            .refresh
            .active
        {
            return Err(refuse(
                401,
                format!(
                    "{} expired and active refresh is disabled. Start {} on the proxy server",
                    entry.qualified(),
                    p.name()
                ),
            ));
        }
        match ops::refresh_active(&self.store, p, &name, 0) {
            Ok(true) => Ok(()),
            Ok(false)
                if p.live()
                    .ok()
                    .flatten()
                    .is_some_and(|c| p.expires_at(&c).is_none_or(|t| t > fsx::now_ms())) =>
            {
                Ok(())
            }
            Ok(false) => Err(refuse(
                503,
                format!(
                    "{} expired. Close any open {} or remuda run sessions on the proxy server and retry",
                    entry.qualified(),
                    p.name()
                ),
            )),
            Err(error)
                if error.is::<remuda_core::oauth::Rejected>()
                    || ops::needs_sign_in(&self.store, p, &entry, fsx::now_ms()) =>
            {
                Err(sign_in())
            }
            Err(_) => Err(unavailable()),
        }
    }
}

impl proxy::Backend for App {
    fn mesh(&self) -> Option<&dyn remuda_proxy::mesh::Mesh> {
        Some(self)
    }
    type Provider = dyn proxy::Inference;

    fn tls(&self, peer: std::net::IpAddr) -> Result<Option<remuda_proxy::tls::Files>> {
        let settings = self.proxy_file().read()?;
        anyhow::ensure!(
            settings.enabled && (settings.lan || peer.is_loopback()),
            "proxy disabled"
        );
        Ok(settings.https.map(|h| h.files()))
    }

    fn relogin(&self, presented: &str, body: Value) -> Result<Value, remuda_proxy::Refusal> {
        self.remote_login(presented, body)
    }

    fn login_status(&self, presented: &str) -> Result<Value, remuda_proxy::Refusal> {
        let unavailable = || remuda_proxy::Refusal {
            status: 503,
            message: "login status unavailable".into(),
            retry_after_secs: None,
        };
        let _lock = fsx::lock_within(self.store.root(), Duration::from_secs(2))
            .map_err(|_| unavailable())?
            .ok_or_else(unavailable)?;
        let settings = self.proxy_file().read().map_err(|_| unavailable())?;
        let key = settings
            .matching(presented)
            .filter(|_| settings.enabled)
            .ok_or_else(|| remuda_proxy::Refusal {
                status: 401,
                message: self.authentication_hint().into(),
                retry_after_secs: None,
            })?;
        let entries =
            proxy::scoped::visible_logins(&self.store, key.scope.as_ref(), &self.providers, None)?;
        let now = fsx::now_ms();
        let mut logins = Vec::new();
        for entry in entries {
            let p = self
                .providers
                .iter()
                .find(|p| p.id() == entry.provider)
                .ok_or_else(unavailable)?;
            let deadline = p.refresh_expires_at(&entry.creds);
            let state = if ops::needs_sign_in(&self.store, p.as_ref(), &entry, now) {
                "needsSignIn"
            } else if !entry.verified {
                "unverified"
            } else if deadline.is_some_and(|end| end <= now + 7 * 86_400_000) {
                "expiring"
            } else {
                "ok"
            };
            logins.push(json!({
                "provider": p.id(), "name": entry.name, "state": state,
                "refreshTokenExpiresAt": deadline,
                "canRelogin": key.relogin && p.signs_out() && entry.has_verified_identity(),
            }));
        }
        Ok(json!({"logins": logins}))
    }

    fn authentication_hint(&self) -> &'static str {
        "send a remuda proxy key as a bearer token or x-api-key; the remuda page makes one"
    }

    fn authorize(&self, presented: &str) -> Option<remuda_proxy::Access> {
        let settings = self.proxy_file().read().ok()?;
        let key = settings.matching(presented)?;
        Some(remuda_proxy::Access {
            id: key.id.clone(),
            scope: key.scope.as_ref().map(|s| remuda_proxy::Scope {
                aliases: s.aliases.clone(),
                fallback: s.fallback.clone(),
            }),
        })
    }

    fn select(
        &self,
        request: remuda_proxy::RouteRequest<'_>,
    ) -> Result<remuda_proxy::Selection<'_, Self::Provider>, remuda_proxy::Refusal> {
        proxy::scoped::Router {
            store: &self.store,
            config: &self.places.config,
            snapshot: &self.places.snapshot,
            memory: &self.routes,
            settings: self.proxy_file(),
        }
        .choose(proxy::Backend::providers(self), request)
    }

    fn providers(&self) -> Vec<&Self::Provider> {
        self.providers.iter().map(|p| p.as_ref()).collect()
    }

    fn renew_expired(&self, p: &Self::Provider) -> Result<(), remuda_proxy::Refusal> {
        let renewal = {
            let mut active = self.renewals.lock().unwrap_or_else(|e| e.into_inner());
            let slot = active.entry(p.id()).or_default();
            if let Some(current) = slot.upgrade() {
                current
            } else {
                let current = Arc::new(Renewal::new());
                *slot = Arc::downgrade(&current);
                current
            }
        };
        renewal.get_or_init(|| self.renew_proxy_login(p)).clone()
    }

    fn spent(&self, provider: &str, refused: Option<&str>) {
        let Ok(mut all) = self.refused.lock() else {
            return;
        };
        let event = match refused {
            Some(why) if all.get(provider).map(String::as_str) != Some(why) => {
                all.insert(provider.to_owned(), why.to_owned());
                Event::new(Kind::Proxy, false, why)
            }
            None if all.remove(provider).is_some() => {
                Event::new(Kind::Proxy, true, "spending the active login again")
            }
            _ => return,
        };
        logbook::note(&self.store, event.about(provider, None));
    }

    fn whose(&self, p: &Self::Provider, creds: &Value) -> Option<(String, String)> {
        let refresh = p.refresh_token(creds);
        let access = p.access_token(creds);
        self.store
            .list(p.id())
            .ok()?
            .into_iter()
            .filter(|e| e.verified)
            .find(|e| {
                (refresh.is_some() && p.refresh_token(&e.creds) == refresh)
                    || (access.is_some() && p.access_token(&e.creds) == access)
            })
            .map(|e| (e.meta.account_id, e.name))
    }

    fn record(&self, request: inferfolio::usage::requests::Request) {
        let _ = inferfolio::usage::requests::append(self.store.root(), &request);
    }

    fn attempted(&self, attempt: proxy::Attempt, request: inferfolio::usage::requests::Request) {
        self.traffic.note(attempt, &request);
        self.record(request);
    }

    fn journal(&self, attempt: proxy::Attempt, entry: inferfolio::usage::requests::Entry) {
        self.traffic.note(attempt, &entry.request);
        let _ = inferfolio::usage::requests::append_entry(self.store.root(), &entry);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::claude::{Api, Claude};
    use crate::ops::testing::*;
    use std::sync::Arc;

    const PORT: u16 = 7429;
    const TOKEN: &str = "t0ken";

    fn places(e: &Env) -> Places {
        Places {
            units: crate::units::Manager::Systemd(vec![
                e.tmp.path().join("units"),
                e.tmp.path().join("global"),
            ]),
            snapshot: e.tmp.path().join("tokengauge-usage.json"),
            config: e.tmp.path().join("config.toml"),
            linger: None,
            claude_settings: e.tmp.path().join("settings.json"),
            tokengauge: None,
            github: "http://127.0.0.1:1".into(),
            runtime: e.tmp.path().join("run"),
            search: None,
            etc: e.tmp.path().join("etc"),
            route: e.tmp.path().join("route"),
            lan_address: || None,
            interfaces: Vec::new,
            bind: |_, _| std::net::TcpListener::bind(("127.0.0.1", 0)),
        }
    }

    /// Opens nothing, and notes what it was asked to open and where.
    struct Recording(Arc<Mutex<Vec<(String, PathBuf)>>>);

    impl Opener for Recording {
        fn opens_in(&self, login: &config::Login) -> Option<String> {
            Some(match login.window {
                browser::Window::Private => "a private window of a test browser".into(),
                browser::Window::Profile => "a test browser, in this login's own profile".into(),
                browser::Window::Normal => "a test browser".into(),
            })
        }

        fn open(&self, url: &str, profile: &Path, _: &config::Login) -> bool {
            self.0
                .lock()
                .unwrap()
                .push((url.to_owned(), profile.to_owned()));
            true
        }
    }

    pub(super) fn app(e: &Env, api_base: &str) -> App {
        app_opening(e, api_base, Box::new(Nowhere))
    }

    fn app_opening(e: &Env, api_base: &str, open: Box<dyn Opener>) -> App {
        let providers: Vec<Box<dyn crate::proxy::Inference>> =
            vec![Box::new(Claude::at(e.tmp.path(), Api::local(api_base)))];
        App::new(
            Store::open(e.store.root()),
            places(e),
            providers,
            TOKEN.into(),
            PORT,
            open,
        )
    }

    /// A TokenGauge daemon beside the test snapshot that acks every command,
    /// and the next command it read, waited for a few seconds at most.
    fn gauge_daemon(e: &Env) -> impl Fn() -> String {
        use std::io::{BufRead, BufReader};
        let daemon =
            std::os::unix::net::UnixListener::bind(e.tmp.path().join("tokengauge.sock")).unwrap();
        let (heard, commands) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for s in daemon.incoming() {
                let s = s.unwrap();
                let mut line = String::new();
                BufReader::new(&s).read_line(&mut line).unwrap();
                if heard.send(line).is_err() {
                    return;
                }
                (&s).write_all(b"{\"type\":\"ack\"}\n").unwrap();
            }
        });
        move || {
            commands
                .recv_timeout(std::time::Duration::from_secs(5))
                .expect("remuda never nudged TokenGauge")
        }
    }

    pub(super) fn call(app: &App, method: &str, path: &str, body: Value) -> (u16, Value) {
        let body = body.to_string();
        let resp = app.handle(&Request {
            method,
            path,
            host: Some("127.0.0.1:7429"),
            origin: Some("http://127.0.0.1:7429"),
            token: Some(TOKEN),
            body: &body,
            ..Request::default()
        });
        (
            resp.status,
            serde_json::from_str(&resp.body).unwrap_or(Value::Null),
        )
    }

    #[test]
    fn the_page_plans_and_cancels_without_redeeming_a_reset() {
        let e = env(&OFFLINE);
        let app = app(&e, &OFFLINE);
        let daemon = gauge_daemon(&e);
        let post = |body| call(&app, "POST", "/api/planned-resets", body);
        let state = || call(&app, "GET", "/api/state", Value::Null).1;
        let plan = json!({"action":"plan","provider":"claude","at":"2099-01-01T00:00:00Z","window":"session"});
        assert_eq!(post(plan.clone()).0, 200);
        assert!(daemon().contains("refresh"));
        let saved = state()["plannedResets"][0].clone();
        assert_eq!(saved["minutes"], 300);
        assert_ne!(post(plan).0, 200);
        assert_eq!(post(json!({"action":"cancel","id":saved["id"]})).0, 200);
        assert!(daemon().contains("refresh"));
        assert_eq!(state()["plannedResets"], json!([]));
    }

    #[test]
    fn the_page_manages_the_proxy() {
        let e = env(&OFFLINE);
        let app = app(&e, &OFFLINE);
        let proxy = || call(&app, "GET", "/api/state", Value::Null).1["proxy"].clone();
        assert_eq!(proxy()["enabled"], false);
        assert_eq!(proxy()["baseUrls"]["openai"], "http://127.0.0.1:8317/v1");
        assert_eq!(proxy()["baseUrls"]["claude"], "http://127.0.0.1:8317");
        assert_eq!(proxy()["routes"][0]["provider"], "claude");
        assert_eq!(
            proxy()["routes"][0]["formats"],
            json!(["Anthropic messages"])
        );

        let (status, _) = call(
            &app,
            "POST",
            "/api/proxy/settings",
            json!({"enabled": true, "port": 9000}),
        );
        assert_eq!(status, 200);
        assert_eq!(proxy()["enabled"], true);
        assert_eq!(proxy()["baseUrls"]["claude"], "http://127.0.0.1:9000");
        let (status, _) = call(&app, "POST", "/api/proxy/settings", json!({"port": 0}));
        assert_eq!(status, 400);
        let (status, _) = call(&app, "POST", "/api/proxy/settings", json!({"port": 70000}));
        assert_eq!(status, 400);

        let (status, r) = call(&app, "POST", "/api/proxy/keys", json!({"name": "laptop"}));
        assert_eq!(status, 200);
        let keys = proxy()["keys"].clone();
        assert_eq!(keys[0]["name"], "laptop");
        assert_eq!(keys[0]["id"], r["id"]);
        assert!(keys[0]["key"].as_str().unwrap().starts_with("rmd-"));

        let (status, _) = call(
            &app,
            "POST",
            "/api/proxy/keys/remove",
            json!({"id": r["id"]}),
        );
        assert_eq!(status, 200);
        assert_eq!(proxy()["keys"], json!([]));
    }

    #[test]
    fn project_edits_survive_broken_proxy_settings_but_cannot_orphan_keys() {
        let e = env(&OFFLINE);
        let app = app(&e, &OFFLINE);
        let mut rules = json!({"aliases":[],"projects":[],"groups":[],"unmatched":"deny",
            "policies":[{"name":"work","accounts":[],"groups":[],"useAuto":false,"requireQuota":false}]});
        let save = |r: &Value, v: &str| {
            call(
                &app,
                "POST",
                "/api/routing",
                json!({"routing":r,"version":v}),
            )
        };
        let (status, saved) = save(&rules, "");
        assert_eq!(status, 200);
        std::fs::write(e.store.root().join(".proxy.json"), "{").unwrap();
        rules["projects"] =
            json!([{"kind":"directory","pattern":e.tmp.path(),"policy":"work","exception":false}]);
        let (status, saved) = save(&rules, saved["version"].as_str().unwrap());
        assert_eq!(status, 200);
        rules["projects"] = json!([]);
        rules["policies"] = json!([]);
        assert_ne!(save(&rules, saved["version"].as_str().unwrap()).0, 200);
    }

    #[test]
    fn a_fallback_passthrough_alias_answers_every_model_a_key_does_not_list() {
        let mut server = mockito::Server::new();
        let e = env(&server.url());
        e.stored("team", "company", HOUR);
        let app = Arc::new(app(&e, &server.url()));
        let (_, state) = call(&app, "GET", "/api/routing", Value::Null);
        let team = state["accounts"].as_array().unwrap()[0]["id"].clone();
        let rules = json!({
            "groups":[],"projects":[],"unmatched":"unmanaged",
            "policies":[{"name":"opus","accounts":[team],"groups":[],"useAuto":false,"requireQuota":false}],
            "aliases":[
                {"name":"claude-opus-5-5","policy":"opus","models":[],"passthrough":true},
                {"name":"ocr","policy":"opus","models":["claude/review"]}
            ]
        });
        let (status, saved) = call(
            &app,
            "POST",
            "/api/routing",
            json!({"routing":rules,"version":""}),
        );
        assert_eq!(status, 200, "{saved}");
        let create = |scope: Value| {
            call(
                &app,
                "POST",
                "/api/proxy/keys",
                json!({"name":"opus-only","scope":scope}),
            )
        };
        assert_ne!(
            create(json!({"policy":"opus","aliases":["claude-opus-5-5","gone"]})).0,
            200
        );
        assert_ne!(
            create(json!({"policy":"opus","aliases":["claude-opus-5-5"],"fallback":"ocr"})).0,
            200
        );
        let (status, created) = create(
            json!({"policy":"opus","aliases":["claude-opus-5-5","ocr"],"fallback":"claude-opus-5-5"}),
        );
        assert_eq!(status, 200, "{created}");
        let key = app.proxy_file().read().unwrap().keys[0].key.clone();

        let mut narrowed = rules.clone();
        narrowed["aliases"] = json!([rules["aliases"][0]]);
        let version = saved["version"].as_str().unwrap();
        assert_ne!(
            call(
                &app,
                "POST",
                "/api/routing",
                json!({"routing":narrowed,"version":version}),
            )
            .0,
            200
        );

        app.proxy_file()
            .edit(|s| {
                s.port = 0;
                s.enabled = true;
                Ok(())
            })
            .unwrap();
        app.start();
        let url = format!("http://{}", app.proxy.status().0.unwrap());
        let client = reqwest::blocking::Client::builder()
            .no_proxy()
            .build()
            .unwrap();
        server
            .mock("GET", "/api/oauth/profile")
            .match_header("authorization", "Bearer a-team")
            .with_body(profile_body("company"))
            .create();
        let opus = server
            .mock("POST", "/v1/messages")
            .match_query(mockito::Matcher::Any)
            .match_header("authorization", "Bearer a-team")
            .match_body(mockito::Matcher::PartialJson(
                json!({"model":"claude-opus-5-5"}),
            ))
            .with_body("ok")
            .expect(2)
            .create();
        for model in ["claude-opus-5-5", "claude-haiku-4-5"] {
            let response = client
                .post(format!("{url}/v1/messages"))
                .header("x-api-key", &key)
                .json(&json!({"model":model,"messages":[]}))
                .send()
                .unwrap();
            assert_eq!(response.status(), 200, "{model}");
        }
        opus.assert();
        let listed = client
            .get(format!("{url}/v1/models"))
            .bearer_auth(&key)
            .send()
            .unwrap()
            .json::<Value>()
            .unwrap();
        let ids: Vec<&str> = listed["data"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["id"].as_str().unwrap())
            .collect();
        assert_eq!(ids, ["claude-opus-5-5", "ocr"]);
    }

    #[test]
    fn proxy_login_status_exposes_only_permitted_names_and_deadlines() {
        let e = env(&OFFLINE);
        let now = fsx::now_ms();
        for name in ["team", "personal", "excluded", "other"] {
            e.stored(name, name, -HOUR);
        }
        let mut team = e.store.get("claude", "team").unwrap().unwrap();
        team.creds[crate::claude::OAUTH_KEY]["refreshTokenExpiresAt"] = json!(now - 1);
        e.store.save(&team).unwrap();
        let mut personal = e.store.get("claude", "personal").unwrap().unwrap();
        personal.creds[crate::claude::OAUTH_KEY]["refreshTokenExpiresAt"] = json!(now + HOUR);
        e.store.save(&personal).unwrap();
        let app = Arc::new(app(&e, &OFFLINE));
        let grant =
            |name| crate::routing::Account::from(&e.store.get("claude", name).unwrap().unwrap()).id;
        let rules = json!({
            "groups":[],"projects":[],"unmatched":"deny",
            "policies":[
                {"name":"alias","accounts":[grant("team"),grant("personal")],"groups":[],"useAuto":false,"requireQuota":false},
                {"name":"client","accounts":[grant("team"),grant("excluded")],"groups":[],"useAuto":false,"requireQuota":false}
            ],
            "aliases":[{"name":"work","policy":"alias","models":["claude/first"]}]
        });
        let (status, saved) = call(
            &app,
            "POST",
            "/api/routing",
            json!({"routing":rules,"version":""}),
        );
        assert_eq!(status, 200, "{saved}");
        let file = app.proxy_file();
        let limited = file
            .add_key(
                "client",
                Some(proxy::settings::Scope {
                    policy: "client".into(),
                    aliases: vec!["work".into()],
                    fallback: None,
                }),
            )
            .unwrap();
        let full = file.add_key("personal", None).unwrap();
        file.edit(|s| {
            s.port = 0;
            s.enabled = true;
            Ok(())
        })
        .unwrap();
        app.start();
        let url = format!("http://{}/remuda/v1/logins", app.proxy.status().0.unwrap());
        let client = reqwest::blocking::Client::builder()
            .no_proxy()
            .build()
            .unwrap();
        let get = |key: &str| client.get(&url).bearer_auth(key).send().unwrap();
        assert_eq!(client.get(&url).send().unwrap().status(), 401);
        let reply = get(&limited.key);
        assert_eq!(reply.status(), 200);
        assert_eq!(reply.headers()["cache-control"], "no-store");
        let permitted = json!({"logins":[{"provider":"claude","name":"team","state":"needsSignIn","refreshTokenExpiresAt":now-1,"canRelogin":false}]});
        assert_eq!(reply.json::<Value>().unwrap(), permitted);
        file.edit(|s| {
            for k in &mut s.keys {
                k.relogin = true;
            }
            Ok(())
        })
        .unwrap();
        let scoped = get(&limited.key).json::<Value>().unwrap();
        assert_eq!(scoped["logins"].as_array().unwrap().len(), 1);
        assert_eq!(scoped["logins"][0]["canRelogin"], true);
        let all = get(&full.key).json::<Value>().unwrap();
        let rows = all["logins"].as_array().unwrap();
        assert_eq!(rows.len(), 4);
        assert!(rows.iter().all(|r| r.as_object().unwrap().len() == 5));
        assert!(
            rows.iter()
                .any(|r| r["name"] == "personal" && r["state"] == "expiring")
        );
        assert!(
            rows.iter()
                .any(|r| r["name"] == "other" && r["state"] == "ok")
        );
        assert_eq!(e.stored_refresh_token("team").as_deref(), Some("r-team"));
        let path = e.store.root().join("claude/team.json");
        let mut changed = team.creds;
        changed[crate::claude::OAUTH_KEY]["refreshTokenExpiresAt"] = json!(now + HOUR);
        crate::fsx::write_json(&path, &changed).unwrap();
        assert_eq!(
            get(&limited.key).json::<Value>().unwrap(),
            json!({"logins":[]})
        );
        assert!(
            get(&full.key).json::<Value>().unwrap()["logins"]
                .as_array()
                .unwrap()
                .iter()
                .any(|r| r["name"] == "team"
                    && r["state"] == "unverified"
                    && r["canRelogin"] == false)
        );
        std::fs::remove_file(e.store.root().join("claude/team.meta.json")).unwrap();
        for key in [&limited.key, &full.key] {
            let response = get(key);
            assert_eq!(response.status(), 503);
            let error = response.text().unwrap();
            assert!(!error.contains("team") && !error.contains("personal"));
        }
        e.stored("team", "replacement", HOUR);
        assert_eq!(
            get(&limited.key).json::<Value>().unwrap(),
            json!({"logins":[]})
        );
        file.remove_key(&limited.id).unwrap();
        assert_eq!(get(&limited.key).status(), 401);
        assert_eq!(
            proxy::Backend::login_status(app.as_ref(), &limited.key)
                .unwrap_err()
                .status,
            401
        );
    }

    #[test]
    fn scoped_routing_checks_both_policies_on_every_attempt_and_never_uses_the_live_login() {
        let mut server = mockito::Server::new();
        let e = env(&server.url());
        e.stored("team", "company", HOUR);
        e.stored("expired", "expired", -HOUR);
        e.stored("other", "personal", HOUR);
        e.sign_in(oauth("a-other", "r-other", HOUR), account("personal"));
        let app = Arc::new(app(&e, &server.url()));
        let (_, state) = call(&app, "GET", "/api/routing", Value::Null);
        let accounts = state["accounts"].as_array().unwrap();
        let grant = |name: &str| accounts.iter().find(|a| a["name"] == name).unwrap()["id"].clone();
        let mut rules = json!({
            "groups":[],"projects":[],"unmatched":"deny",
            "policies":[
                {"name":"all","accounts":[grant("other"),grant("expired"),grant("team")],"groups":[],"useAuto":false,"requireQuota":false},
                {"name":"ci","accounts":[grant("expired"),grant("team")],"groups":[],"useAuto":false,"requireQuota":false}
            ],
            "aliases":[{"name":"ocr","policy":"all","models":["claude/first","claude/second"]}]
        });
        let save = |rules: &Value, version: &str| {
            call(
                &app,
                "POST",
                "/api/routing",
                json!({"routing":rules,"version":version}),
            )
        };
        let (status, saved) = save(&rules, "");
        assert_eq!(status, 200, "{saved}");
        assert_ne!(save(&rules, "").0, 200);
        let version = saved["version"].as_str().unwrap();
        let key = app
            .proxy_file()
            .add_key(
                "runner",
                Some(proxy::settings::Scope {
                    aliases: vec!["ocr".into()],
                    fallback: None,
                    policy: "ci".into(),
                }),
            )
            .unwrap();
        app.proxy_file()
            .edit(|s| {
                s.port = 0;
                s.enabled = true;
                Ok(())
            })
            .unwrap();
        app.start();
        let url = format!("http://{}", app.proxy.status().0.unwrap());
        let client = reqwest::blocking::Client::builder()
            .no_proxy()
            .build()
            .unwrap();
        let request = |model: &str| {
            client
                .post(format!("{url}/v1/messages"))
                .header("x-api-key", &key.key)
                .header("x-remuda-project", "other")
                .header("x-remuda-review", "test-review")
                .json(&json!({"model":model,"messages":[]}))
                .send()
                .unwrap()
        };
        let list = client
            .get(format!("{url}/v1/models"))
            .bearer_auth(&key.key)
            .send()
            .unwrap()
            .json::<Value>()
            .unwrap();
        assert_eq!(list["data"].as_array().unwrap().len(), 1);
        assert_eq!(list["data"][0]["id"], "ocr");
        assert_eq!(request("claude/first").status(), 403);
        let override_model = client
            .post(format!("{url}/v1/messages"))
            .bearer_auth(&key.key)
            .json(&json!({"model":"ocr","models":["claude/other"],"messages":[]}))
            .send()
            .unwrap();
        assert_eq!(override_model.status(), 403);
        let mut removed = rules.clone();
        removed["aliases"] = json!([]);
        assert_ne!(save(&removed, version).0, 200);
        // An unrelated interrupted write must never trigger healing here.
        e.stored("broken", "broken", HOUR);
        let broken = e.store.root().join("claude/broken.json");
        let mut data = crate::fsx::read_json(&broken).unwrap().unwrap();
        data["changed"] = json!(true);
        crate::fsx::write_json(&broken, &data).unwrap();
        let unrelated = server
            .mock("GET", "/api/oauth/profile")
            .match_header("authorization", "Bearer a-broken")
            .expect(0)
            .create();
        let profile = server
            .mock("GET", "/api/oauth/profile")
            .match_header("authorization", "Bearer a-team")
            .with_body(profile_body("company"))
            .create();
        let first = server
            .mock("POST", "/v1/messages")
            .match_query(mockito::Matcher::Any)
            .match_header("authorization", "Bearer a-team")
            .match_body(mockito::Matcher::PartialJson(json!({"model":"first"})))
            .with_status(429)
            .with_header("retry-after", "300")
            .expect(1)
            .create();
        let second = server
            .mock("POST", "/v1/messages")
            .match_query(mockito::Matcher::Any)
            .match_header("authorization", "Bearer a-team")
            .match_body(mockito::Matcher::PartialJson(json!({"model":"second"})))
            .with_body("ok")
            .expect(2)
            .create();
        for _ in 0..2 {
            let response = request("ocr");
            assert_eq!(response.status(), 200);
            assert!(!response.headers().contains_key("retry-after"));
            assert_eq!(response.text().unwrap(), "ok");
        }
        first.assert();
        second.assert();
        unrelated.assert();
        assert_eq!(app.routes.preference_count(), 1);
        let denied = server
            .mock("POST", "/v1/messages")
            .match_query(mockito::Matcher::Any)
            .match_body(mockito::Matcher::PartialJson(json!({"model":"denied"})))
            .with_status(401)
            .with_body("sensitive provider details")
            .expect(1)
            .create();
        let streamed = server.mock("POST", "/v1/messages")
            .match_query(mockito::Matcher::Any)
            .match_body(mockito::Matcher::PartialJson(json!({"model":"partial"})))
            .with_header("content-type", "text/event-stream")
            .with_body("event: message_start\ndata: {}\n\nevent: error\ndata: {\"type\":\"error\",\"error\":{\"type\":\"overloaded_error\"}}\n\n")
            .expect(1).create();
        let limited = server
            .mock("POST", "/v1/messages")
            .match_query(mockito::Matcher::Any)
            .match_body(mockito::Matcher::PartialJson(json!({"model":"limited"})))
            .with_status(429)
            .with_header("retry-after", "300")
            .with_body("sensitive provider details")
            .expect(1)
            .create();
        rules["aliases"][0]["models"] = json!(["claude/limited"]);
        let (status, only) = save(&rules, version);
        assert_eq!(status, 200);
        let response = request("ocr");
        assert_eq!(response.status(), 429);
        assert_eq!(response.headers()["retry-after"], "300");
        assert!(!response.text().unwrap().contains("sensitive"));
        limited.assert();
        rules["aliases"][0]["models"] = json!(["claude/denied", "claude/second"]);
        let (status, changed) = save(&rules, only["version"].as_str().unwrap());
        assert_eq!(status, 200);
        let response = request("ocr");
        assert_eq!(response.status(), 401);
        assert!(!response.text().unwrap().contains("sensitive"));
        denied.assert();
        rules["aliases"][0]["models"] = json!(["claude/partial", "claude/second"]);
        let (status, updated) = save(&rules, changed["version"].as_str().unwrap());
        assert_eq!(status, 200);
        let response = request("ocr");
        assert_eq!(response.status(), 200);
        assert!(response.text().unwrap().contains("message_start"));
        streamed.assert();
        assert_eq!(
            app.routes.preference_count(),
            1,
            "failed stream saved affinity"
        );
        second.assert();
        rules["policies"][0]["accounts"] = json!([grant("other")]);
        let (status, restricted) = save(&rules, updated["version"].as_str().unwrap());
        assert_eq!(status, 200);
        let refusal = request("ocr");
        assert_eq!(refusal.status(), 503);
        assert!(!refusal.text().unwrap().contains("other"));

        // Revocation during a slow profile lookup must win, without waiting
        // for the lookup or sending the request to inference.
        rules["policies"][0]["accounts"] = json!([grant("team")]);
        assert_eq!(save(&rules, restricted["version"].as_str().unwrap()).0, 200);
        profile.remove();
        let root = e.store.root().to_owned();
        let file = app.proxy_file();
        let id = key.id.clone();
        let revoke = server
            .mock("GET", "/api/oauth/profile")
            .match_header("authorization", "Bearer a-team")
            .with_body_from_request(move |_| {
                let _lock = crate::fsx::lock_within(&root, std::time::Duration::ZERO)
                    .unwrap()
                    .expect("profile lookup must not hold the store lock");
                file.remove_key(&id).unwrap();
                profile_body("company").into_bytes()
            })
            .expect(1)
            .create();
        assert_eq!(request("ocr").status(), 403);
        revoke.assert();
        streamed.assert();
        assert_eq!(e.live_refresh_token().as_deref(), Some("r-other"));
    }

    #[test]
    fn the_page_opens_the_proxy_to_other_machines() {
        let e = env(&OFFLINE);
        let mut on_lan = places(&e);
        on_lan.lan_address = || Some(std::net::IpAddr::from([10, 0, 0, 7]));
        let providers: Vec<Box<dyn crate::proxy::Inference>> =
            vec![Box::new(Claude::at(e.tmp.path(), Api::local(&OFFLINE)))];
        let app = Arc::new(App::new(
            Store::open(e.store.root()),
            on_lan,
            providers,
            TOKEN.into(),
            PORT,
            Box::new(Nowhere),
        ));
        app.start();
        let proxy = || call(&app, "GET", "/api/state", Value::Null).1["proxy"].clone();
        assert_eq!(proxy()["lan"], false);
        assert_eq!(proxy()["host"], "127.0.0.1");
        let etc = e.tmp.path().join("etc");
        std::fs::create_dir_all(etc.join("ufw")).unwrap();
        std::fs::write(etc.join("ufw/ufw.conf"), "ENABLED=yes\n").unwrap();

        let (status, r) = call(
            &app,
            "POST",
            "/api/proxy/settings",
            json!({"enabled": true, "port": free_port(), "lan": true}),
        );
        assert_eq!(status, 200, "{r}");
        let message = r["message"].as_str().unwrap();
        assert!(message.contains("every interface"), "{r}");
        assert!(message.contains("other machines use 10.0.0.7"), "{r}");
        let before = app.fingerprint();
        let state = (0..100)
            .map(|_| {
                std::thread::sleep(Duration::from_millis(50));
                proxy()
            })
            .find(|s| !s["firewall"].is_null())
            .expect("the firewall was never asked");
        assert_ne!(app.fingerprint(), before);
        assert_eq!(state["lan"], true);
        assert_eq!(state["host"], "10.0.0.7");
        assert_eq!(state["firewall"]["name"], "ufw");
        assert_eq!(state["firewall"]["open"], Value::Null);
        let port = state["running"].as_u64().unwrap();
        assert_eq!(
            state["firewall"]["commands"],
            json!([
                "sudo ufw status numbered  # a DENY for some machines listed here still refuses them",
                format!(
                    "sudo ufw allow in on IFACE to any port {port} proto tcp  # IFACE: the interface of the LAN, from ip -br addr"
                )
            ])
        );
        assert_eq!(
            state["baseUrls"]["claude"],
            format!("http://10.0.0.7:{port}")
        );

        let (status, r) = call(&app, "POST", "/api/proxy/settings", json!({"lan": false}));
        assert_eq!(status, 200, "{r}");
        assert!(r["message"].as_str().unwrap().contains("127.0.0.1"), "{r}");
        assert_eq!(proxy()["host"], "127.0.0.1");
        assert_eq!(proxy()["firewall"], Value::Null);
    }

    #[test]
    fn a_lan_proxy_without_a_lan_address_says_so() {
        let e = env(&OFFLINE);
        let app = Arc::new(app(&e, &OFFLINE));
        app.start();
        let (status, r) = call(
            &app,
            "POST",
            "/api/proxy/settings",
            json!({"enabled": true, "port": free_port(), "lan": true}),
        );
        assert_eq!(status, 200, "{r}");
        assert!(
            r["message"]
                .as_str()
                .unwrap()
                .contains("LAN address was not found"),
            "{r}"
        );
        let state = call(&app, "GET", "/api/state", Value::Null).1["proxy"].clone();
        assert_eq!(state["host"], Value::Null);
        assert_eq!(
            state["baseUrls"]["claude"],
            format!("http://127.0.0.1:{}", state["running"])
        );
    }

    #[test]
    fn a_slow_firewall_holds_up_no_request() {
        use std::os::unix::fs::PermissionsExt;
        let e = env(&OFFLINE);
        let bin = e.tmp.path().join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let started = e.tmp.path().join("started");
        let release = e.tmp.path().join("release");
        let finished = e.tmp.path().join("finished");
        let stub = bin.join("firewall-cmd");
        std::fs::write(
            &stub,
            format!(
                "#!/bin/sh\n\
                 [ \"$1\" = --get-active-zones ] && {{ echo public; exit 0; }}\n\
                 [ \"$1\" = --list-all ] && {{ echo '  target: default'; exit 0; }}\n\
                 [ \"$1\" = --state ] || {{ echo no; exit 1; }}\n\
                 touch '{}'\n\
                 i=0\n\
                 while [ ! -e '{}' ] && [ $i -lt 45 ]; do sleep 0.1; i=$((i+1)); done\n\
                 touch '{}'\n\
                 echo running\n",
                started.display(),
                release.display(),
                finished.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&stub, std::fs::Permissions::from_mode(0o755)).unwrap();
        let mut slow = places(&e);
        slow.search = Some(bin.into_os_string());
        let providers: Vec<Box<dyn crate::proxy::Inference>> =
            vec![Box::new(Claude::at(e.tmp.path(), Api::local(&OFFLINE)))];
        let app = Arc::new(App::new(
            Store::open(e.store.root()),
            slow,
            providers,
            TOKEN.into(),
            PORT,
            Box::new(Nowhere),
        ));
        app.start();
        let (status, _) = call(
            &app,
            "POST",
            "/api/proxy/settings",
            json!({"enabled": true, "port": free_port(), "lan": true}),
        );
        assert_eq!(status, 200);
        call(&app, "GET", "/api/state", Value::Null);
        let until = Instant::now() + Duration::from_secs(3);
        while !started.exists() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(started.exists(), "the firewall was never asked");

        let (status, state) = call(&app, "GET", "/api/state", Value::Null);
        assert_eq!(status, 200);
        assert_eq!(state["proxy"]["firewall"], Value::Null);
        let (status, _) = call(&app, "POST", "/api/proxy/keys", json!({"name": "laptop"}));
        assert_eq!(status, 200);
        assert!(!finished.exists(), "the requests waited on firewall-cmd");
        std::fs::write(&release, "").unwrap();

        let firewall = (0..100)
            .map(|_| {
                std::thread::sleep(Duration::from_millis(50));
                call(&app, "GET", "/api/state", Value::Null).1["proxy"]["firewall"].clone()
            })
            .find(|f| !f.is_null())
            .expect("no verdict came back");
        assert_eq!(firewall["name"], "firewalld");
        assert_eq!(firewall["open"], false);
    }

    fn free_port() -> u16 {
        let l = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        l.local_addr().unwrap().port()
    }

    #[test]
    fn a_broken_proxy_file_breaks_only_the_proxy() {
        let e = env(&OFFLINE);
        let app = app(&e, &OFFLINE);
        std::fs::create_dir_all(e.store.root()).unwrap();
        std::fs::write(
            e.store.root().join(".proxy.json"),
            r#"{"keys": "rmd-secret"}"#,
        )
        .unwrap();
        let (status, state) = call(&app, "GET", "/api/state", Value::Null);
        assert_eq!(status, 200);
        let error = state["proxy"]["error"].as_str().unwrap();
        assert!(error.contains("is not proxy settings"), "{error}");
        assert!(!error.contains("rmd-secret"), "{error}");
        assert!(state["providers"].is_array());
    }

    #[test]
    fn a_started_page_runs_the_proxy_its_settings_ask_for() {
        let e = env(&OFFLINE);
        let app = Arc::new(app(&e, &OFFLINE));
        std::fs::create_dir_all(e.store.root()).unwrap();
        std::fs::write(
            e.store.root().join(".proxy.json"),
            r#"{"enabled": true, "port": 0}"#,
        )
        .unwrap();
        app.start();
        let state = call(&app, "GET", "/api/state", Value::Null).1;
        let port = state["proxy"]["running"].as_u64().expect("not running") as u16;
        assert_eq!(
            state["proxy"]["baseUrls"]["claude"],
            format!("http://127.0.0.1:{port}")
        );
        assert!(std::net::TcpStream::connect(("127.0.0.1", port)).is_ok());

        let taken = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let busy = taken.local_addr().unwrap().port();
        let (status, r) = call(&app, "POST", "/api/proxy/settings", json!({"port": busy}));
        assert_eq!(status, 400);
        assert!(r["error"].as_str().unwrap().contains("not running"), "{r}");

        let (status, r) = call(
            &app,
            "POST",
            "/api/proxy/settings",
            json!({"enabled": false}),
        );
        assert_eq!(status, 200);
        assert_eq!(r["message"], "the proxy is off");
        assert_eq!(
            call(&app, "GET", "/api/state", Value::Null).1["proxy"]["running"],
            Value::Null
        );
    }

    #[test]
    fn a_proxy_settings_change_wakes_the_page() {
        let e = env(&OFFLINE);
        let app = app(&e, &OFFLINE);
        let before = app.fingerprint();
        call(&app, "POST", "/api/proxy/keys", json!({"name": "a"}));
        assert_ne!(app.fingerprint(), before);
    }

    #[test]
    fn only_a_local_request_carrying_the_token_is_served() {
        let e = env(&OFFLINE);
        let app = app(&e, &OFFLINE);
        let status = |host: Option<&str>, origin: Option<&str>, token: Option<&str>, path: &str| {
            app.handle(&Request {
                method: "GET",
                path,
                host,
                origin,
                token,
                ..Request::default()
            })
            .status
        };
        let local = Some("localhost:7429");
        assert_eq!(status(local, None, None, "/"), 200);
        assert_eq!(status(local, None, None, "/api/state"), 401);
        assert_eq!(status(local, None, Some("nope"), "/api/state"), 401);
        assert_eq!(status(local, None, Some(TOKEN), "/api/state"), 200);
        assert_eq!(status(local, None, Some("nope"), "/api/token"), 401);
        assert_eq!(status(local, None, Some(TOKEN), "/api/token"), 200);
        assert_eq!(
            status(
                Some("rebound.example:7429"),
                None,
                Some(TOKEN),
                "/api/state"
            ),
            403
        );
        assert_eq!(
            status(Some("127.0.0.1:1"), None, Some(TOKEN), "/api/state"),
            403
        );
        assert_eq!(status(None, None, Some(TOKEN), "/api/state"), 403);
        assert_eq!(
            status(
                local,
                Some("https://evil.example"),
                Some(TOKEN),
                "/api/state"
            ),
            403
        );
        assert_eq!(status(local, None, Some(TOKEN), "/elsewhere"), 404);
    }

    #[test]
    fn the_page_is_self_contained() {
        let e = env(&OFFLINE);
        let app = app(&e, &OFFLINE);
        let get = |path| {
            app.handle(&Request {
                method: "GET",
                path,
                host: Some("127.0.0.1:7429"),
                origin: None,
                ..Request::default()
            })
        };
        let resp = get("/");
        assert!(resp.content_type.starts_with("text/html"));
        assert!(resp.body.contains("X-Remuda-Token"));
        assert!(!resp.body.contains("<script src"));
        assert_eq!(resp.body.matches("<link").count(), 1);
        assert!(
            resp.body
                .contains(r#"<link rel="icon" href="/favicon.svg""#)
        );

        let icon = get("/favicon.svg");
        assert_eq!((icon.status, icon.content_type), (200, "image/svg+xml"));
        assert!(icon.body.starts_with("<svg"));
    }

    #[test]
    fn watched_logins_are_local_and_never_include_keys() {
        let e = env(&OFFLINE);
        let app = app(&e, &OFFLINE);
        fsx::write_json(
            &e.store.root().join(".watch.json"),
            &json!({
                "box":{"origin":"https://box.example","key":"rmd-private","updated":1,
                "logins":[],"problem":null,"delivered":{},"offline":false}
            }),
        )
        .unwrap();
        let state = |remote| {
            app.api(
                "GET",
                "/api/state",
                "{}",
                &Caller {
                    remote,
                    who: super::remote::Who::Token,
                },
            )
            .unwrap()
        };
        let here = state(false);
        assert_eq!(here["watched"][0]["name"], "box");
        assert!(!here.to_string().contains("rmd-private"));
        assert!(state(true).get("watched").is_none());
        assert!(state(true)["proxy"]["certificate"].is_null());
        for path in [
            "/api/watch/login",
            "/api/watch/login/finish",
            "/api/watch/add",
            "/api/watch/remove",
            "/api/proxy/https",
        ] {
            let error = app
                .api(
                    "POST",
                    path,
                    "{}",
                    &Caller {
                        remote: true,
                        who: super::remote::Who::Token,
                    },
                )
                .unwrap_err();
            assert!(error.to_string().contains("local page"));
        }
    }

    #[test]
    fn the_state_reports_the_vitals_and_tokengauge_usage() {
        let e = env(&OFFLINE);
        let app = app(&e, &OFFLINE);
        let vital = |id: &str| {
            let (_, state) = call(&app, "GET", "/api/state", Value::Null);
            let vitals = state["health"]["vitals"].as_array().unwrap().clone();
            vitals.into_iter().find(|v| v["id"] == id).unwrap()
        };
        let (_, state) = call(&app, "GET", "/api/state", Value::Null);
        assert_eq!(vital("timer")["level"], "warn");
        assert_eq!(vital("refresh")["detail"], "the timer has not run yet");
        assert_eq!(
            vital("serve")["detail"],
            "running, but not as remuda-serve.service: it stops with its terminal or at logout"
        );
        assert_eq!(state["health"]["tokengauge"], false);
        assert_eq!(state["usage"], Value::Null);

        let units = e.tmp.path().join("units");
        let global = e.tmp.path().join("global");
        std::fs::create_dir_all(global.join("timers.target.wants")).unwrap();
        std::fs::create_dir_all(&units).unwrap();
        std::fs::write(units.join("remuda-refresh.timer"), "").unwrap();
        assert_eq!(vital("timer")["detail"], "installed but off");
        std::os::unix::fs::symlink(
            units.join("remuda-refresh.timer"),
            global.join("timers.target.wants/remuda-refresh.timer"),
        )
        .unwrap();
        remuda_core::switches::switched(&e.store, "claude", 9);
        crate::runs::record(
            &e.store,
            &crate::runs::Run {
                at: 7,
                refreshed: vec!["claude/work".into()],
                problems: vec![],
            },
        );
        std::fs::write(
            e.tmp.path().join("tokengauge-usage.json"),
            json!({"payloads": [{"provider": "claude", "usage": {
                "primary": {"usedPercent": 40, "windowMinutes": 300}
            }}]})
            .to_string(),
        )
        .unwrap();
        let (_, state) = call(&app, "GET", "/api/state", Value::Null);
        assert_eq!(vital("timer")["level"], "ok");
        assert_eq!(vital("refresh")["since"], 7);
        assert_eq!(state["health"]["tokengauge"], true);
        assert_eq!(state["health"]["switchedAt"]["claude"], 9);
        assert_eq!(
            state["usage"]["providers"]["claude"]["windows"][0]["usedPercent"],
            40
        );
        // With no stored login there is nothing to add up, but the CLI's own
        // figures still reach the page through `shown`.
        assert_eq!(
            state["shown"]["claude"]["usage"]["windows"][0]["usedPercent"],
            40
        );
        assert_eq!(state["shown"]["claude"]["weighted"], json!([]));

        let timer = || vital("timer")["detail"].clone();
        std::fs::remove_file(units.join("remuda-refresh.timer")).unwrap();
        std::os::unix::fs::symlink("/dev/null", units.join("remuda-refresh.timer")).unwrap();
        assert_eq!(timer(), "masked");
        std::fs::remove_file(units.join("remuda-refresh.timer")).unwrap();
        assert!(timer().as_str().unwrap().starts_with("not installed"));
        std::fs::write(global.join("remuda-refresh.timer"), "").unwrap();
        assert_eq!(timer(), "installed but off");
    }

    #[test]
    fn the_page_signs_a_cli_out_and_says_when_auto_mode_will_undo_it() {
        let e = env(&OFFLINE);
        e.stored("work", "u-work", HOUR);
        let work = e.store.get("claude", "work").unwrap().unwrap();
        e.sign_in(work.creds, account("u-work"));
        std::fs::write(
            e.tmp.path().join("config.toml"),
            "[auto.claude]\nenabled = true\nlogins = [\"work\"]\n",
        )
        .unwrap();
        let app = app(&e, &OFFLINE);

        let (_, state) = call(&app, "GET", "/api/state", Value::Null);
        assert_eq!(state["providers"][0]["signsOut"], true);

        let (status, r) = call(&app, "POST", "/api/signout", json!({"provider": "claude"}));

        assert_eq!(status, 200, "{r}");
        assert_eq!(
            r["message"],
            "signed Claude Code out of work; auto mode is on for Claude Code and will put a login back"
        );
        assert_eq!(e.live_refresh_token(), None);
        let logged = logbook::read(&e.store);
        assert_eq!(
            (logged[0].kind, logged[0].subject().as_str(), logged[0].by),
            (Kind::Switch, "claude/work", Some(By::Page))
        );
    }

    #[test]
    fn credentials_are_listed_switched_labelled_renamed_and_removed() {
        let e = env(&OFFLINE);
        e.stored("work", "u-work", HOUR);
        e.stored("perso", "u-perso", HOUR);
        let work = e.store.get("claude", "work").unwrap().unwrap();
        e.sign_in(work.creds, account("u-work"));
        let app = app(&e, &OFFLINE);

        let (status, state) = call(&app, "GET", "/api/state", Value::Null);
        assert_eq!(status, 200);
        assert_eq!(state["providers"][0]["id"], "claude");
        assert_eq!(state["credentials"].as_array().unwrap().len(), 2);

        let (_, r) = call(&app, "POST", "/api/use", json!({"name": "perso"}));
        assert_eq!(
            r["message"],
            "switched Claude Code to perso (u-perso@example.com)"
        );
        assert_eq!(e.live_refresh_token().as_deref(), Some("r-perso"));
        let logged = logbook::read(&e.store);
        assert_eq!(
            (logged[0].kind, logged[0].subject().as_str(), logged[0].by),
            (Kind::Switch, "claude/perso", Some(By::Page))
        );

        let (_, r) = call(
            &app,
            "POST",
            "/api/label",
            json!({"name": "work", "text": "Job"}),
        );
        assert_eq!(r["message"], "labelled claude/work \"Job\"");
        let (_, r) = call(
            &app,
            "POST",
            "/api/rename",
            json!({"name": "work", "to": "job"}),
        );
        assert_eq!(r["message"], "renamed claude/work to claude/job");
        let (status, r) = call(&app, "POST", "/api/remove", json!({"name": "perso"}));
        assert_eq!(
            (status, r["error"].as_str().unwrap().contains("is active")),
            (400, true)
        );
        let (_, r) = call(&app, "POST", "/api/remove", json!({"name": "job"}));
        assert_eq!(r["message"], "removed claude/job");
        let (_, log) = call(&app, "GET", "/api/log", Value::Null);
        let kinds: Vec<&str> = log["events"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["kind"].as_str().unwrap())
            .collect();
        assert_eq!(kinds, ["switch", "store", "store"]);
        assert_eq!(log["events"][0]["by"], "page");

        let (_, r) = call(&app, "POST", "/api/refresh", json!({}));
        assert_eq!(r["message"], "nothing was due");
        let (status, r) = call(&app, "POST", "/api/use", json!({}));
        assert_eq!(
            (status, r["error"].as_str()),
            (400, Some("name is required"))
        );
        let (status, _) = call(&app, "POST", "/api/nothing", json!({}));
        assert_eq!(status, 400);
    }

    #[test]
    fn the_page_reads_and_saves_the_config() {
        let e = env(&OFFLINE);
        e.stored("work", "u-work", HOUR);
        e.stored("perso", "u-perso", HOUR);
        let app = app(&e, &OFFLINE);
        let path = places(&e).config;

        let (status, r) = call(&app, "GET", "/api/config", Value::Null);
        assert_eq!((status, &r["config"]), (200, &json!({})));
        assert_eq!(r["problems"], json!([]));
        let empty = r["version"].clone();

        let config = json!({
            "auto": {"claude": {"enabled": true, "logins": ["work", "perso"]}}
        });
        let (status, r) = call(
            &app,
            "POST",
            "/api/config",
            json!({"config": config, "version": empty}),
        );
        assert_eq!((status, &r["config"]), (200, &config));
        assert_ne!(r["version"], empty);
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("logins = [\"work\", \"perso\"]"));

        let (status, r) = call(
            &app,
            "POST",
            "/api/config",
            json!({"config": {}, "version": empty}),
        );
        assert_eq!(status, 400);
        assert!(
            r["error"]
                .as_str()
                .unwrap()
                .contains("changed since it was read")
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
    }

    #[test]
    fn a_config_naming_a_provider_left_out_still_saves() {
        let e = env(&OFFLINE);
        e.stored("work", "u-work", HOUR);
        let app = App::new(
            Store::open(e.store.root()),
            places(&e),
            Vec::new(),
            TOKEN.into(),
            PORT,
            Box::new(Nowhere),
        )
        .leaving_out(vec!["claude".into()]);
        let (_, r) = call(&app, "GET", "/api/config", Value::Null);

        let config = json!({
            "auto": {"claude": {"enabled": true, "logins": ["work"]}},
            "warm": {"claude": ["work"]}
        });
        let (status, saved) = call(
            &app,
            "POST",
            "/api/config",
            json!({"config": config, "version": r["version"]}),
        );
        assert_eq!(status, 200, "{saved}");
        let (_, r) = call(&app, "GET", "/api/config", Value::Null);
        assert_eq!(r["problems"], json!([]));

        let (status, _) = call(
            &app,
            "POST",
            "/api/config",
            json!({"config": {"auto": {"claude": {"logins": ["ghost"]}}}, "version": r["version"]}),
        );
        assert_eq!(status, 400);
    }

    #[test]
    fn the_page_cannot_save_a_config_auto_mode_cannot_act_on() {
        let e = env(&OFFLINE);
        e.stored("work", "u-work", HOUR);
        let app = app(&e, &OFFLINE);
        let (_, r) = call(&app, "GET", "/api/config", Value::Null);

        let (status, r) = call(
            &app,
            "POST",
            "/api/config",
            json!({
                "config": {"auto": {"claude": {"logins": ["ghost"]}}},
                "version": r["version"],
            }),
        );

        assert_eq!(
            (status, r["error"].as_str()),
            (
                400,
                Some("the config was not saved: auto.claude.logins: no stored login claude/ghost")
            )
        );
        assert!(!places(&e).config.exists());
    }

    #[test]
    fn the_page_saves_a_config_naming_a_login_still_to_sign_in_but_adds_none() {
        let e = env(&OFFLINE);
        e.stored("work", "u-work", HOUR);
        let app = app(&e, &OFFLINE);
        let path = places(&e).config;
        std::fs::write(
            &path,
            "[auto.claude]\nlogins = [\"work\", \"later\"]\nfallback = \"later\"\n",
        )
        .unwrap();
        let (_, r) = call(&app, "GET", "/api/config", Value::Null);
        assert_eq!(r["problems"][0]["message"], "no stored login claude/later");

        let kept = json!({"auto": {"claude": {"enabled": true, "logins": ["work", "later"], "fallback": "later"}}});
        let (_, checked) = call(&app, "POST", "/api/config/check", json!({"config": kept}));
        assert_eq!(checked["problems"], json!([]));
        let (status, saved) = call(
            &app,
            "POST",
            "/api/config",
            json!({"config": kept, "version": r["version"]}),
        );
        assert_eq!((status, &saved["config"]), (200, &kept));

        let added = json!({"auto": {"claude": {"logins": ["work", "later", "ghost"]}}});
        let (_, checked) = call(&app, "POST", "/api/config/check", json!({"config": added}));
        assert_eq!(
            checked["problems"],
            json!([{"at": "auto.claude.logins", "message": "no stored login claude/ghost"}])
        );
        let text = std::fs::read_to_string(&path).unwrap();
        let (status, r) = call(
            &app,
            "POST",
            "/api/config",
            json!({"config": added, "version": saved["version"]}),
        );
        assert_eq!(
            (status, r["error"].as_str()),
            (
                400,
                Some("the config was not saved: auto.claude.logins: no stored login claude/ghost")
            )
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
    }

    #[test]
    fn the_page_checks_a_config_without_saving_it() {
        let e = env(&OFFLINE);
        e.stored("work", "u-work", HOUR);
        let app = app(&e, &OFFLINE);

        let (_, r) = call(
            &app,
            "POST",
            "/api/config/check",
            json!({"config": {"auto": {"claude": {"logins": ["work", "ghost"]}}}}),
        );
        assert_eq!(
            r["problems"],
            json!([{"at": "auto.claude.logins", "message": "no stored login claude/ghost"}])
        );
        let (_, r) = call(
            &app,
            "POST",
            "/api/config/check",
            json!({"config": {"schedules": {"x": {"hours": "09:00-09:00"}}}}),
        );
        assert_eq!(r["problems"][0]["at"], "config");
        assert!(!places(&e).config.exists());
    }

    fn snapshot(e: &Env, updated: i64, perso: u64, work: u64) {
        let window = |used: u64| json!({"primary": {"usedPercent": used, "windowMinutes": 300}});
        std::fs::write(
            places(e).snapshot,
            json!({
                "meta": {"schemaVersion": 2, "updatedAtMs": updated},
                "payloads": [
                    {"provider": "claude", "credential": "perso", "usage": window(perso)},
                    {"provider": "claude", "credential": "work", "usage": window(work)},
                ],
            })
            .to_string(),
        )
        .unwrap();
    }

    fn on_perso(e: &Env, enabled: bool) -> App {
        e.stored("work", "u-work", HOUR);
        e.stored("perso", "u-perso", HOUR);
        let perso = e.store.get("claude", "perso").unwrap().unwrap();
        e.sign_in(perso.creds, account("u-perso"));
        std::fs::write(
            places(e).config,
            format!("[auto.claude]\nenabled = {enabled}\nlogins = [\"work\", \"perso\"]\n"),
        )
        .unwrap();
        app(e, &OFFLINE)
    }

    #[test]
    fn planned_resets_need_all_logins_and_invalid_plans_hold_balancing() {
        let e = env(&OFFLINE);
        let app = on_perso(&e, true);
        let now = crate::fsx::now_ms();
        let file = e.store.root().join(".planned-resets.json");
        let plan = json!({"id":"first","provider":"claude","at":now-6000,"created":now-7000});
        fsx::write_json(&file, &json!([plan])).unwrap();
        let seen = |login: &str| {
            json!({"provider":"claude","credential":login,
            "usage":{"primary":{"usedPercent":1,"windowMinutes":300,"openedAt":fsx::rfc3339(now)}}})
        };
        let check = |payloads: Value| {
            fsx::write_json(
                &places(&e).snapshot,
                &json!({
                    "meta":{"schemaVersion":2,"updatedAtMs":now}, "payloads":payloads
                }),
            )
            .unwrap();
            call(&app, "GET", "/api/state", Value::Null).1["plannedResets"].clone()
        };
        assert_eq!(check(json!([seen("perso")]))[0]["id"], "first");
        assert_eq!(
            check(json!([seen("perso"),{"provider":"claude","credential":"work","usage":{}}]))[0]["id"],
            "first"
        );
        assert_eq!(check(json!([seen("perso"), seen("work")])), json!([]));
        remuda_core::switches::switched(&e.store, "claude", now - 200);
        let mut unnamed = seen("perso");
        unnamed["credential"] = Value::Null;
        unnamed["usage"]["primary"]["openedAt"] = fsx::rfc3339(now - 4000).into();
        unnamed["usage"]["updatedAt"] = fsx::rfc3339(now - 3000).into();
        assert_eq!(check(json!([seen("work"), unnamed]))[0]["id"], "first");
        unnamed["usage"]["updatedAt"] = jiff::Timestamp::from_millisecond(now)
            .unwrap()
            .to_string()
            .into();
        assert_eq!(check(json!([seen("work"), unnamed])), json!([]));
        fsx::write_json(&file, &json!([plan, {}])).unwrap();
        std::fs::write(
            places(&e).config,
            "[auto.claude]\nenabled = true\nbalance = true\nlogins = [\"work\", \"perso\"]\n",
        )
        .unwrap();
        app.auto_round(&Zoned::now());
        let state = call(&app, "GET", "/api/state", Value::Null).1;
        let action = &state["auto"]["claude"]["decision"]["action"];
        assert_eq!(action["kind"], "hold");
        assert!(
            action["why"]
                .as_str()
                .unwrap()
                .contains("invalid planned resets")
        );
        assert!(state["planError"].is_string());
    }

    #[test]
    fn planned_reset_follows_only_the_active_unnamed_reading() {
        let e = env(&OFFLINE);
        let app = on_perso(&e, true);
        let now = crate::fsx::now_ms();
        let at = |hours: i64| {
            jiff::Timestamp::from_millisecond(now + hours * 3_600_000)
                .unwrap()
                .to_string()
        };
        let week = |hours| json!({"secondary":{"usedPercent":40,"windowMinutes":10080,"resetsAt":at(hours)}});
        std::fs::write(
            places(&e).config,
            "[auto.claude]\nenabled = true\nbalance = true\nlogins = [\"work\", \"perso\"]\n",
        )
        .unwrap();
        fsx::write_json(
            &places(&e).snapshot,
            &json!({
                "meta":{"schemaVersion":2,"updatedAtMs":now},
                "payloads":[{"provider":"claude","usage":week(144)},
                            {"provider":"claude","credential":"work","usage":week(24)}]
            }),
        )
        .unwrap();
        let plan = |login: &str| json!({"id":"first","login":login,"provider":"claude","at":now+7_200_000,"created":now});
        let file = e.store.root().join(".planned-resets.json");
        fsx::write_json(&file, &json!([plan("perso")])).unwrap();
        app.auto_round(&Zoned::now());
        let state = || call(&app, "GET", "/api/state", Value::Null).1;
        let s = state();
        assert_eq!(
            s["auto"]["claude"]["decision"]["action"]["kind"], "stay",
            "{:?}",
            s["auto"]
        );
        assert_eq!(
            s["usage"]["providers"]["claude"]["windows"][0]["plannedResets"],
            json!([now + 7_200_000])
        );
        fsx::write_json(&file, &json!([plan("work")])).unwrap();
        let s = state();
        let p = &s["usage"]["providers"]["claude"];
        assert!(p["windows"][0]["plannedResets"].is_null());
        assert_eq!(
            p["accounts"]["work"]["windows"][0]["plannedResets"],
            json!([now + 7_200_000])
        );
    }

    #[test]
    fn planned_reset_auto_scores_use_the_provider_sample_after_a_switch() {
        let e = env(&OFFLINE);
        let app = on_perso(&e, true);
        let now = fsx::now_ms();
        let switched = now - 60_000;
        remuda_core::switches::switched(&e.store, "claude", switched);
        std::fs::write(
            places(&e).config,
            "[auto.claude]\nenabled = true\nbalance = true\nlogins = [\"work\", \"perso\"]\n",
        )
        .unwrap();
        let plan = |login: &str| json!({"id":login,"login":login,"provider":"claude","at":now+2*HOUR,"created":now});
        fsx::write_json(
            &e.store.root().join(".planned-resets.json"),
            &json!([plan("perso"), plan("work")]),
        )
        .unwrap();
        let ts = |at| jiff::Timestamp::from_millisecond(at).unwrap().to_string();
        let week = json!({"usedPercent":40,"windowMinutes":10080,"resetsAt":ts(now+144*HOUR)});
        for (sample, expected) in [(switched - 1, 0.4), (switched, 30.0)] {
            fsx::write_json(&places(&e).snapshot, &json!({
                "meta":{"schemaVersion":2,"updatedAtMs":now},
                "payloads":[
                    {"provider":"claude","usage":{"updatedAt":ts(sample),"secondary":week}},
                    {"provider":"claude","credential":"work","usage":{"updatedAt":ts(now),"secondary":week}}
                ]
            })).unwrap();
            let lives = commands::sync_all(&e.store, &app.providers()).unwrap();
            let mut preview = Vec::new();
            commands::auto(
                &e.store,
                &lives,
                &places(&e).config,
                &places(&e).snapshot,
                &mut preview,
            )
            .unwrap();
            let preview = String::from_utf8(preview).unwrap();
            app.auto_round(&Zoned::now());
            let state = call(&app, "GET", "/api/state", Value::Null).1;
            let scores = state["auto"]["claude"]["decision"]["logins"]
                .as_array()
                .unwrap();
            for (login, score) in [("perso", expected), ("work", 30.0)] {
                let actual = scores.iter().find(|row| row["name"] == login).unwrap()["score"]
                    .as_f64()
                    .unwrap();
                let line = preview.lines().find(|line| line.contains(login)).unwrap();
                assert!(
                    line.contains(&format!("{score:.1}%/h")) && (actual - score).abs() < 0.05,
                    "{line}, daemon score {actual}"
                );
            }
        }
    }

    #[test]
    fn auto_mode_moves_a_cli_off_a_maxed_login_then_waits_for_new_figures() {
        let e = env(&OFFLINE);
        let app = on_perso(&e, true);
        snapshot(&e, crate::fsx::now_ms() - 1000, 100, 10);

        app.auto_round(&Zoned::now());

        assert_eq!(e.live_refresh_token().as_deref(), Some("r-work"));
        let (_, state) = call(&app, "GET", "/api/state", Value::Null);
        let claude = &state["auto"]["claude"];
        assert_eq!(claude["switched"]["to"], "work");
        assert_eq!(claude["switched"]["why"], "perso's 5 hours limit maxed");

        app.auto_round(&Zoned::now());
        app.auto_round(&Zoned::now());
        let logged = logbook::read(&e.store);
        assert_eq!(logged.len(), 2, "{logged:?}");
        assert_eq!(
            (logged[0].kind, logged[0].subject().as_str(), logged[0].by),
            (Kind::Switch, "claude/work", Some(By::Auto))
        );
        assert!(logged[0].message.ends_with(": perso's 5 hours limit maxed"));
        assert_eq!(
            (logged[1].kind, logged[1].message.as_str()),
            (
                Kind::Auto,
                "hold: waiting for TokenGauge to fetch after the last switch"
            )
        );

        let (_, state) = call(&app, "GET", "/api/state", Value::Null);
        let claude = &state["auto"]["claude"];
        assert_eq!(
            claude["decision"]["action"],
            json!({"kind": "hold", "why": "waiting for TokenGauge to fetch after the last switch"})
        );
        assert_eq!(claude["switched"]["to"], "work", "the last switch is kept");
        assert_eq!(e.live_refresh_token().as_deref(), Some("r-work"));
    }

    #[test]
    fn auto_mode_and_keep_warm_leave_a_login_in_a_run_session_alone() {
        let mut server = mockito::Server::new();
        let pinged = server.mock("POST", "/v1/messages").expect(0).create();
        let e = env(&server.url());
        let app = on_perso(&e, true);
        std::fs::write(
            places(&e).config,
            "[auto.claude]\nenabled = true\nlogins = [\"work\", \"perso\"]\n[warm]\nclaude = [\"work\"]\n",
        )
        .unwrap();
        let _held = crate::session::start(&e.store, &e.claude, "work").unwrap();
        snapshot(&e, crate::fsx::now_ms() - 1000, 100, 10);

        app.auto_round(&Zoned::now());
        app.warm_round(jiff::Timestamp::now());

        assert_eq!(e.live_refresh_token().as_deref(), Some("r-perso"));
        let (_, state) = call(&app, "GET", "/api/state", Value::Null);
        assert_ne!(
            state["auto"]["claude"]["decision"]["action"]["kind"],
            "switch"
        );
        assert_eq!(
            state["warm"]["claude/work"],
            json!({"state": "waiting", "why": "in a `remuda run` session"})
        );
        pinged.assert();
    }

    #[test]
    fn keep_warm_opens_a_closed_window_once_per_snapshot() {
        let mut server = mockito::Server::new();
        let work = server
            .mock("POST", "/v1/messages")
            .match_query(mockito::Matcher::Any)
            .match_header("authorization", "Bearer a-work")
            .match_body(mockito::Matcher::PartialJson(json!({"max_tokens": 1})))
            .with_body("event: message_delta\ndata: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"max_tokens\"}}\n\n")
            .expect(2)
            .create();
        let perso = server
            .mock("POST", "/v1/messages")
            .match_query(mockito::Matcher::Any)
            .match_header("authorization", "Bearer a-perso")
            .with_body("event: message_delta\ndata: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"max_tokens\"}}\n\n")
            .expect(1)
            .create();
        let e = env(&server.url());
        e.stored("work", "u-work", HOUR);
        e.stored("perso", "u-perso", HOUR);
        let live = e.store.get("claude", "perso").unwrap().unwrap();
        e.sign_in(live.creds, account("u-perso"));
        std::fs::write(
            places(&e).config,
            "[warm]\nclaude = [\"work\", \"perso\", \"ghost\"]\n",
        )
        .unwrap();
        let app = app(&e, &server.url());
        let heard = gauge_daemon(&e);
        snapshot(&e, crate::fsx::now_ms() - 1000, 3, 3);

        app.warm_round(jiff::Timestamp::now());
        assert!(heard().contains("refresh"));
        let warm = || call(&app, "GET", "/api/state", Value::Null).1["warm"].clone();
        assert_eq!(warm()["claude/work"]["state"], "pinged");
        assert_eq!(warm()["claude/work"]["model"], "claude-haiku-4-5");
        let pinged: Vec<String> = logbook::read(&e.store)
            .into_iter()
            .filter(|e| e.kind == Kind::Warm && e.ok)
            .map(|e| e.subject())
            .collect();
        assert_eq!(pinged, ["claude/work", "claude/perso"]);
        assert_eq!(warm()["claude/perso"]["state"], "pinged");
        assert_eq!(warm()["claude/ghost"]["state"], "waiting");
        assert_eq!(e.live_refresh_token().as_deref(), Some("r-perso"));

        app.warm_round(jiff::Timestamp::now());
        assert_eq!(warm()["claude/work"]["state"], "waiting");
        assert!(warm()["claude/work"]["lastPing"].is_i64());

        std::thread::sleep(std::time::Duration::from_millis(5));
        let asked = |ms: i64| jiff::Timestamp::from_millisecond(ms).unwrap().to_string();
        let usage = |at: String| json!({"updatedAt": at, "primary": {"usedPercent": 0, "windowMinutes": 300}});
        std::fs::write(
            places(&e).snapshot,
            json!({
                "meta": {"schemaVersion": 2, "updatedAtMs": crate::fsx::now_ms()},
                "payloads": [
                    {"provider": "claude", "credential": "perso", "usage": usage(asked(crate::fsx::now_ms() - HOUR))},
                    {"provider": "claude", "credential": "work", "usage": usage(asked(crate::fsx::now_ms()))},
                ],
            })
            .to_string(),
        )
        .unwrap();
        let later = jiff::Timestamp::now() + jiff::SignedDuration::from_mins(6);
        app.warm_round(later);
        assert_eq!(warm()["claude/work"]["state"], "pinged");
        assert_eq!(
            warm()["claude/perso"]["state"],
            "waiting",
            "TokenGauge carried perso's figures from before its ping"
        );
        assert!(heard().contains("refresh"));

        std::fs::write(places(&e).config, "[warm]\nclaude = [\"work\"]\n").unwrap();
        app.warm_round(later);
        assert_eq!(warm()["claude/work"]["state"], "waiting");
        assert!(
            warm().get("claude/perso").is_none(),
            "a login taken off the list is forgotten"
        );
        work.assert();
        perso.assert();
    }

    #[test]
    fn keep_warm_backs_off_after_a_failed_ping_and_keeps_its_error() {
        let mut server = mockito::Server::new();
        let refused = server
            .mock("POST", "/v1/messages")
            .match_query(mockito::Matcher::Any)
            .with_status(429)
            .with_body(
                r#"{"type":"error","error":{"type":"rate_limit_error","message":"slow down"}}"#,
            )
            .expect(2)
            .create();
        let e = env(&server.url());
        e.stored("work", "u-work", HOUR);
        std::fs::write(places(&e).config, "[warm]\nclaude = [\"work\"]\n").unwrap();
        let app = app(&e, &server.url());
        let daemon =
            std::os::unix::net::UnixListener::bind(e.tmp.path().join("tokengauge.sock")).unwrap();
        daemon.set_nonblocking(true).unwrap();
        let warm = || call(&app, "GET", "/api/state", Value::Null).1["warm"]["claude/work"].clone();

        snapshot(&e, crate::fsx::now_ms(), 3, 3);
        app.warm_round(jiff::Timestamp::now());
        assert_eq!(warm()["state"], "failed");
        assert!(warm()["error"].as_str().unwrap().contains("slow down"));
        assert!(daemon.accept().is_err(), "a failed ping nudges nothing");

        snapshot(&e, crate::fsx::now_ms() + 1, 3, 3);
        app.warm_round(jiff::Timestamp::now() + jiff::SignedDuration::from_mins(5));
        assert_eq!(
            warm()["state"],
            "failed",
            "the error stays shown until a retry"
        );
        app.warm_round(jiff::Timestamp::now() + jiff::SignedDuration::from_mins(11));
        assert_eq!(warm()["state"], "failed");
        refused.assert();
        let logged = logbook::read(&e.store);
        assert_eq!(logged.len(), 1, "the same failure twice is one line");
        assert_eq!(
            (logged[0].kind, logged[0].subject().as_str(), logged[0].ok),
            (Kind::Warm, "claude/work", false)
        );
    }

    #[test]
    fn keep_warm_leaves_an_open_window_alone() {
        let e = env(&OFFLINE);
        e.stored("work", "u-work", HOUR);
        std::fs::write(places(&e).config, "[warm]\nclaude = [\"work\"]\n").unwrap();
        let app = app(&e, &OFFLINE);
        let resets = jiff::Timestamp::now() + jiff::SignedDuration::from_hours(2);
        std::fs::write(
            places(&e).snapshot,
            json!({
                "meta": {"schemaVersion": 2, "updatedAtMs": crate::fsx::now_ms()},
                "payloads": [{"provider": "claude", "credential": "work", "usage":
                    {"primary": {"usedPercent": 5, "windowMinutes": 300, "resetsAt": resets.to_string()}}}],
            })
            .to_string(),
        )
        .unwrap();
        app.warm_round(jiff::Timestamp::now());
        let warm = call(&app, "GET", "/api/state", Value::Null).1["warm"].clone();
        assert_eq!(warm["claude/work"]["state"], "open");
    }

    #[test]
    fn auto_mode_off_leaves_the_cli_alone() {
        let e = env(&OFFLINE);
        let app = on_perso(&e, false);
        snapshot(&e, crate::fsx::now_ms(), 100, 10);

        app.auto_round(&Zoned::now());

        assert_eq!(e.live_refresh_token().as_deref(), Some("r-perso"));
        let (_, state) = call(&app, "GET", "/api/state", Value::Null);
        assert_eq!(state["auto"]["claude"], json!({"enabled": false}));
    }

    #[test]
    fn auto_mode_never_drops_a_login_nobody_stored() {
        let e = env(&OFFLINE);
        let app = on_perso(&e, true);
        e.sign_in(oauth("a-new", "r-new", HOUR), account("u-new"));
        snapshot(&e, crate::fsx::now_ms(), 100, 10);

        app.auto_round(&Zoned::now());

        assert_eq!(e.live_refresh_token().as_deref(), Some("r-new"));
        let (_, state) = call(&app, "GET", "/api/state", Value::Null);
        assert_eq!(
            state["auto"]["claude"]["decision"]["action"]["kind"],
            "hold"
        );
    }

    #[test]
    fn a_switch_that_fails_is_reported_and_the_cli_left_as_it_was() {
        let e = env(&OFFLINE);
        let app = on_perso(&e, true);
        e.stored("work", "u-work", 60_000);
        std::fs::write(
            places(&e).config,
            "[auto.nope]\n[auto.claude]\nenabled = true\nlogins = [\"work\", \"perso\"]\n",
        )
        .unwrap();
        snapshot(&e, crate::fsx::now_ms() - 1000, 100, 10);

        app.auto_round(&Zoned::now());
        app.auto_round(&Zoned::now());

        assert_eq!(e.live_refresh_token().as_deref(), Some("r-perso"));
        let logged = logbook::read(&e.store);
        let seen: Vec<(Kind, String, bool)> =
            logged.iter().map(|e| (e.kind, e.subject(), e.ok)).collect();
        assert_eq!(
            seen,
            [
                (Kind::Refresh, "claude/work".to_owned(), false),
                (Kind::Switch, "claude".to_owned(), false),
            ],
            "the refresh before the switch and the switch fail once each"
        );
        assert!(logged[1].message.starts_with("could not switch to work: "));
        let (_, state) = call(&app, "GET", "/api/state", Value::Null);
        let claude = &state["auto"]["claude"];
        assert_eq!(claude["decision"]["action"]["to"], "work");
        assert!(claude["error"].is_string(), "{claude}");
        assert!(claude.get("switched").is_none());
        assert!(state["auto"].get("nope").is_none());
    }

    fn app_with_tokengauge(e: &Env, script: &str) -> App {
        use std::os::unix::fs::PermissionsExt;
        let program = e.tmp.path().join("tokengauge");
        std::fs::write(&program, format!("#!/bin/sh\n{script}\n")).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        let mut places = places(e);
        places.tokengauge = Some(program);
        App::new(
            Store::open(e.store.root()),
            places,
            vec![Box::new(Claude::at(e.tmp.path(), Api::local(&OFFLINE)))],
            TOKEN.into(),
            PORT,
            Box::new(Nowhere),
        )
    }

    #[test]
    fn the_spend_is_tokengauge_s_export_with_the_logins_it_names() {
        let e = env(&OFFLINE);
        e.stored("work", "u-work", HOUR);
        let export = json!({
            "schemaVersion": 1, "generatedAt": 5, "currency": "USD",
            "rows": [{"date": "2026-10-30", "provider": "claude", "model": "claude-x",
                      "login": inferfolio::usage::account_digest(&crate::ops::testing::id("u-work")), "source": "cli",
                      "tokens": {"o": 3}, "usd": {"input": 0.0, "output": 1.5, "cacheWrite": 0.0, "cacheRead": 0.0}}],
        });
        let app = app_with_tokengauge(
            &e,
            &format!("[ \"$1 $2\" = \"--usage-json --since\" ] || exit 2\necho '{export}'"),
        );

        let (status, body) = call(&app, "POST", "/api/usage/spend", json!({"days": 7}));

        assert_eq!(status, 200, "{body}");
        assert_eq!(body["export"]["rows"][0]["usd"]["output"], 1.5);
        let digest = inferfolio::usage::account_digest(&crate::ops::testing::id("u-work"));
        assert_eq!(body["logins"][&digest]["name"], "work");
        assert_eq!(body["logins"][&digest]["provider"], "claude");
    }

    #[test]
    fn the_value_is_each_login_s_weeks_against_its_spend() {
        let e = env(&OFFLINE);
        e.stored("work", "u-work", HOUR);
        let digest = inferfolio::usage::account_digest(&crate::ops::testing::id("u-work"));
        let export = json!({
            "schemaVersion": 1, "generatedAt": crate::fsx::now_ms(), "currency": "USD", "coversFrom": "2026-01-01",
            "rows": [{"date": "2026-10-06", "provider": "claude", "model": "claude-x",
                      "login": digest, "source": "cli",
                      "tokens": {"o": 3}, "usd": {"input": 0.0, "output": 20.0, "cacheWrite": 0.0, "cacheRead": 0.0}}],
        });
        std::fs::write(
            e.tmp.path().join("tokengauge-window-history.json"),
            json!({"closed": [{"provider": "claude", "credential": "work", "window": "secondary",
                "windowMinutes": 10080, "openedAt": "2026-10-04T12:00:00Z",
                "resetsAt": "2026-10-11T12:00:00Z", "used": 40, "seenAt": "2026-10-11T11:00:00Z"}]})
            .to_string(),
        )
        .unwrap();
        let app = app_with_tokengauge(
            &e,
            &format!("[ \"$4\" = --by-hour ] || exit 2\necho '{export}'"),
        );

        let (status, body) = call(&app, "POST", "/api/usage/value", json!({}));

        assert_eq!(status, 200, "{body}");
        let week = &body["weeks"][0];
        assert_eq!(week["login"], "work");
        assert_eq!(week["used"], 40);
        assert_eq!(week["usd"], 20.0);
        assert_eq!(week["usdPerPercent"], 0.5);
        assert!(week.get("intervals").is_none());
        assert_eq!(body["logins"][&digest]["name"], "work");
    }

    #[test]
    fn the_value_carries_a_claude_week_s_matched_hours_by_model() {
        const MON: i64 = 1_791_158_400_000;
        let e = env(&OFFLINE);
        e.stored("work", "u-work", HOUR);
        let digest = inferfolio::usage::account_digest(&crate::ops::testing::id("u-work"));
        let export = json!({
            "schemaVersion": 1, "generatedAt": crate::fsx::now_ms(), "currency": "USD", "coversFrom": "2026-01-01",
            "rows": [{"date": "2026-10-05", "provider": "claude", "model": "claude-x",
                      "login": digest, "source": "cli", "from": MON, "until": MON + 3_600_000,
                      "tokens": {"o": 3}, "usd": {"input": 0.0, "output": 20.0, "cacheWrite": 0.0, "cacheRead": 0.0}}],
        });
        std::fs::write(
            e.tmp.path().join("tokengauge-window-history.json"),
            json!({"closed": [{"provider": "claude", "credential": "work", "accountDigest": digest,
                "window": "secondary", "windowMinutes": 10080, "openedAt": "2026-10-04T12:00:00Z",
                "resetsAt": "2026-10-11T12:00:00Z", "used": 40, "seenAt": "2026-10-11T11:00:00Z",
                "samples": [[MON, 10], [MON + 3_600_000, 14]]}]})
            .to_string(),
        )
        .unwrap();
        let app = app_with_tokengauge(
            &e,
            &format!("[ \"$4\" = --by-hour ] || exit 2\necho '{export}'"),
        );

        let (status, body) = call(&app, "POST", "/api/usage/value", json!({}));

        assert_eq!(status, 200, "{body}");
        assert_eq!(
            body["weeks"][0]["intervals"],
            json!([{"from": MON, "until": MON + 3_600_000, "used": 4, "usd": {"claude-x": 20.0}}])
        );
        assert!(body["matchedUntil"].is_null(), "{body}");
    }

    #[test]
    fn the_value_says_where_a_silent_device_ends_the_matched_hours() {
        let e = env(&OFFLINE);
        e.stored("work", "u-work", HOUR);
        let now = crate::fsx::now_ms();
        let export = json!({
            "schemaVersion": 1, "generatedAt": now, "currency": "USD", "coversFrom": "2026-01-01",
            "devices": [{"reportedAt": now - 3 * 3_600_000}, {"reportedAt": now}],
            "rows": [],
        });
        std::fs::write(
            e.tmp.path().join("tokengauge-window-history.json"),
            json!({"closed": []}).to_string(),
        )
        .unwrap();
        let app = app_with_tokengauge(&e, &format!("echo '{export}'"));

        let (status, body) = call(&app, "POST", "/api/usage/value", json!({}));

        assert_eq!(status, 200, "{body}");
        assert_eq!(body["matchedUntil"], json!(now - 3 * 3_600_000));
    }

    #[test]
    fn a_tokengauge_without_hours_gives_the_value_its_days() {
        let e = env(&OFFLINE);
        e.stored("work", "u-work", HOUR);
        let export = json!({
            "schemaVersion": 1, "generatedAt": crate::fsx::now_ms(), "currency": "USD", "coversFrom": "2026-01-01",
            "rows": [{"date": "2026-10-06", "provider": "claude", "model": "claude-x",
                      "login": inferfolio::usage::account_digest(&crate::ops::testing::id("u-work")), "source": "cli",
                      "tokens": {"o": 3}, "usd": {"input": 0.0, "output": 20.0, "cacheWrite": 0.0, "cacheRead": 0.0}}],
        });
        std::fs::write(
            e.tmp.path().join("tokengauge-window-history.json"),
            json!({"closed": [{"provider": "claude", "credential": "work", "window": "secondary",
                "windowMinutes": 10080, "openedAt": "2026-10-04T12:00:00Z",
                "resetsAt": "2026-10-11T12:00:00Z", "used": 40, "seenAt": "2026-10-11T11:00:00Z"}]})
            .to_string(),
        )
        .unwrap();
        let app = app_with_tokengauge(
            &e,
            &format!(
                "[ -z \"$4\" ] || {{ echo \"error: unexpected argument '$4' found\" >&2; exit 2; }}\necho '{export}'"
            ),
        );

        let (status, body) = call(&app, "POST", "/api/usage/value", json!({}));

        assert_eq!(status, 200, "{body}");
        assert_eq!(body["weeks"][0]["usd"], 20.0);
    }

    #[test]
    fn spend_and_weeks_under_a_bare_account_count_under_its_only_login() {
        let e = env(&OFFLINE);
        e.stored("work", "u-work", HOUR);
        let own = inferfolio::usage::account_digest(&crate::ops::testing::id("u-work"));
        let bare = inferfolio::usage::account_digest("u-work");
        let row = |login: &str, usd: f64| {
            json!({"date": "2026-10-06", "provider": "claude", "model": "claude-x", "login": login,
                   "source": "cli", "tokens": {"o": 3},
                   "usd": {"input": 0.0, "output": usd, "cacheWrite": 0.0, "cacheRead": 0.0}})
        };
        let export = json!({
            "schemaVersion": 1, "generatedAt": crate::fsx::now_ms(), "currency": "USD", "coversFrom": "2026-01-01",
            "rows": [row(&bare, 20.0), row(&own, 4.0)],
        });
        std::fs::write(
            e.tmp.path().join("tokengauge-window-history.json"),
            json!({"closed": [{"provider": "claude", "credential": "renamed", "accountDigest": bare,
                "window": "secondary", "windowMinutes": 10080, "openedAt": "2026-10-04T12:00:00Z",
                "resetsAt": "2026-10-11T12:00:00Z", "used": 40, "seenAt": "2026-10-11T11:00:00Z"}]})
            .to_string(),
        )
        .unwrap();
        let app = app_with_tokengauge(&e, &format!("echo '{export}'"));

        let (status, spend) = call(&app, "POST", "/api/usage/spend", json!({"days": 7}));
        assert_eq!(status, 200, "{spend}");
        let logins: Vec<_> = spend["export"]["rows"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["login"].clone())
            .collect();
        assert_eq!(logins, [json!(own), json!(own)]);
        assert!(spend["logins"][&bare].is_null());

        let (status, value) = call(&app, "POST", "/api/usage/value", json!({}));
        assert_eq!(status, 200, "{value}");
        assert_eq!(value["weeks"][0]["account"], json!(own));
        assert_eq!(value["weeks"][0]["usd"], 24.0);
    }

    #[test]
    fn a_bare_account_two_logins_or_an_unreadable_or_unvouched_one_may_hold_stays_its_own() {
        let e = env(&OFFLINE);
        e.stored("work", "u-work", HOUR);
        let bare = inferfolio::usage::account_digest("u-work");
        let claude = Claude::at(e.tmp.path(), Api::local(&OFFLINE));
        let providers: [&dyn Provider; 1] = [&claude];
        assert!(crate::usage::aliases(&e.store, &providers).contains_key(&bare));
        let mut identity = identity("u-work");
        identity.account_id = "u-work__o-2".into();
        e.store
            .save(&crate::store::Entry::new(
                "claude",
                "other",
                oauth("a-other", "r-other", HOUR),
                identity,
                1,
            ))
            .unwrap();

        let aliases = crate::usage::aliases(&e.store, &providers);

        assert!(aliases.is_empty());
        e.store.remove("claude", "other").unwrap();
        std::fs::write(e.store.root().join("claude/broken.json"), "{").unwrap();
        std::fs::write(e.store.root().join("claude/broken.meta.json"), "{}").unwrap();
        assert!(crate::usage::aliases(&e.store, &providers).is_empty());
        e.store.remove("claude", "broken").unwrap();
        assert!(crate::usage::aliases(&e.store, &providers).contains_key(&bare));
        let creds = e.store.root().join("claude/work.json");
        let mut text = std::fs::read_to_string(&creds).unwrap();
        text.push('\n');
        std::fs::write(&creds, text).unwrap();
        assert!(crate::usage::aliases(&e.store, &providers).is_empty());
        assert_eq!(
            crate::usage::logins(&e.store, &providers, &aliases)[&bare]["provider"],
            "claude"
        );
    }

    #[test]
    fn a_removed_login_keeps_the_last_name_the_ledger_gave_it() {
        use inferfolio::usage::ledger::{self, Entry as Line};
        let e = env(&OFFLINE);
        e.stored("work", "u-work", HOUR);
        let live = |at, account: &str, name: &str| Line::Live {
            at,
            provider: "claude".into(),
            account_id: Some(account.into()),
            name: Some(name.into()),
        };
        for line in [
            live(1, "u-gone", "axeo"),
            live(2, "u-work", "old-work"),
            live(3, "u-gone", "Axeo"),
        ] {
            ledger::append(e.store.root(), &line).unwrap();
        }
        let export = json!({"schemaVersion": 1, "generatedAt": 5, "currency": "USD", "rows": []});
        let app = app_with_tokengauge(&e, &format!("echo '{export}'"));

        let (status, body) = call(&app, "POST", "/api/usage/spend", json!({"days": 7}));

        assert_eq!(status, 200, "{body}");
        let gone = &body["logins"][inferfolio::usage::account_digest("u-gone")];
        assert_eq!(gone["name"], "Axeo");
        assert_eq!(gone["removed"], true);
        let work =
            &body["logins"][inferfolio::usage::account_digest(&crate::ops::testing::id("u-work"))];
        assert_eq!(work["name"], "work");
        assert!(work.get("removed").is_none());
        assert!(body["logins"][inferfolio::usage::account_digest("u-work")].is_null());
    }

    #[test]
    fn versions_ask_github_once_per_tool_until_forced() {
        let e = env(&OFFLINE);
        let mut github = mockito::Server::new();
        let release = |repo: &str, tag: &str| {
            json!([{
                "tag_name": tag,
                "published_at": "2026-11-02T11:13:16Z",
                "html_url": format!("https://github.com/{repo}/releases/tag/{tag}"),
                "body": "### Added\n\n- something",
            }])
            .to_string()
        };
        let remuda = github
            .mock("GET", "/repos/Arzaroth/remuda/releases?per_page=30")
            .with_body(release("Arzaroth/remuda", "v99.0.0"))
            .expect(2)
            .create();
        let tokengauge = github
            .mock("GET", "/repos/Arzaroth/TokenGauge/releases?per_page=30")
            .with_status(500)
            .expect(2)
            .create();
        let mut places = places(&e);
        places.github = github.url();
        let app = App::new(
            Store::open(e.store.root()),
            places,
            vec![Box::new(Claude::at(e.tmp.path(), Api::local(&OFFLINE)))],
            TOKEN.into(),
            PORT,
            Box::new(Nowhere),
        );

        let (status, body) = call(&app, "GET", "/api/versions", Value::Null);
        assert_eq!(status, 200, "{body}");
        let ours = &body["tools"][0];
        assert_eq!(ours["current"], env!("CARGO_PKG_VERSION"));
        assert_eq!(ours["latest"], "99.0.0");
        assert_eq!(ours["available"], true);
        assert_eq!(ours["releases"][0]["notes"], "### Added\n\n- something");
        let theirs = &body["tools"][1];
        assert_eq!(theirs["held"], "TokenGauge is not installed");
        assert!(theirs["error"].as_str().unwrap().contains("500"), "{body}");

        call(&app, "GET", "/api/versions", Value::Null);
        call(&app, "POST", "/api/versions", json!({"force": true}));
        remuda.assert();
        tokengauge.assert();

        let (status, body) = call(&app, "POST", "/api/versions/update", json!({"tool": "x"}));
        assert_eq!(
            (status, body["error"].as_str()),
            (400, Some("no such tool"))
        );
        let (status, body) = call(
            &app,
            "POST",
            "/api/versions/update",
            json!({"tool": "tokengauge"}),
        );
        assert_eq!(
            (status, body["error"].as_str()),
            (400, Some("TokenGauge is not installed"))
        );
    }

    #[test]
    fn without_a_tokengauge_that_exports_the_spend_says_why() {
        let e = env(&OFFLINE);
        let (_, body) = call(&app(&e, &OFFLINE), "POST", "/api/usage/spend", json!({}));
        assert!(
            body["unavailable"]
                .as_str()
                .unwrap()
                .contains("not installed"),
            "{body}"
        );

        let old = app_with_tokengauge(
            &e,
            "echo 'error: unexpected argument --usage-json' >&2; exit 2",
        );
        let (_, body) = call(&old, "POST", "/api/usage/spend", json!({"days": 30}));
        assert!(
            body["unavailable"].as_str().unwrap().contains("0.52.0"),
            "{body}"
        );
    }

    #[test]
    fn the_proxy_s_requests_are_summed_per_hour_model_login_key_and_outcome() {
        use inferfolio::usage::requests::{Outcome, Request, append};
        let e = env(&OFFLINE);
        std::fs::create_dir_all(e.store.root()).unwrap();
        let app = app(&e, &OFFLINE);
        let at = crate::fsx::now_ms();
        let request = |outcome, output, key: &str| Request {
            at,
            provider: "claude".into(),
            model: "claude-x".into(),
            account_id: Some("u-work".into()),
            name: Some("work".into()),
            key: Some(key.into()),
            format: "messages".into(),
            stream: true,
            outcome,
            status: 200,
            first_byte_ms: Some(100),
            latency_ms: 1100,
            tokens: inferfolio::usage::TokenCounts {
                output,
                ..Default::default()
            },
            reasoning: 0,
            message_id: None,
            request_id: None,
            speed: None,
        };
        append(e.store.root(), &request(Outcome::Ok, 10, "k1")).unwrap();
        append(e.store.root(), &request(Outcome::Ok, 30, "k1")).unwrap();
        append(e.store.root(), &request(Outcome::Failed, 0, "k1")).unwrap();
        let old = Request {
            at: at - 40 * 86_400_000,
            ..request(Outcome::Ok, 5, "k1")
        };
        append(e.store.root(), &old).unwrap();

        let (status, body) = call(&app, "POST", "/api/usage/requests", json!({"days": 30}));

        assert_eq!(status, 200, "{body}");
        let rows = body["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 2, "{body}");
        let ok = rows.iter().find(|r| r["outcome"] == "ok").unwrap();
        assert_eq!(ok["requests"], 2);
        assert_eq!(ok["tokens"]["o"], 40);
        assert_eq!(ok["generatingMs"], 2000);
        assert_eq!(ok["generated"], 40);
        assert_eq!(ok["login"], "work");
        assert_eq!(ok["key"], "k1");
        let failed = rows.iter().find(|r| r["outcome"] == "failed").unwrap();
        assert_eq!(failed["requests"], 1);
    }

    #[test]
    fn proxy_pairing_checks_the_leaf_before_saving_and_after_rotation() {
        let server = env(&OFFLINE);
        let proxy = Arc::new(app(&server, &OFFLINE));
        let key = proxy.proxy_file().add_key("desktop", None).unwrap();
        proxy
            .proxy_file()
            .edit(|s| {
                s.enabled = true;
                s.port = 0;
                Ok(())
            })
            .unwrap();
        proxy.start();
        let addr = proxy.proxy.status().0.unwrap();
        let url = format!("https://{addr}");
        let cert = || proxy.proxy_state(true)["certificate"].clone();
        let change = |action: &str, registration: &Value, replace: bool| {
            call(
                &proxy,
                "POST",
                "/api/proxy/https",
                json!({"action":action,"registration":registration,"replace":replace,"url":url}),
            )
        };
        let initial = cert();
        let (status, msg) = change("generate", &initial["registration"], false);
        assert_eq!(status, 200, "{msg}");
        let first = cert();
        assert_eq!(first["selfIssued"], true);
        let pin = first["fingerprint"].as_str().unwrap();
        assert_eq!(pin.len(), 64);
        assert!(first["expires"].as_i64().unwrap() > fsx::now_ms());
        assert_eq!(change("generate", &initial["registration"], true).0, 400);
        assert_eq!(change("generate", &first["registration"], false).0, 400);
        assert!(!proxy.proxy_file().read().unwrap().lan);
        let desktop = env(&OFFLINE);
        let page = app(&desktop, &OFFLINE);
        let add = |base: &str, pin: Value| {
            call(
                &page,
                "POST",
                "/api/watch/add",
                json!({
                    "name":"desk","url":base,"fingerprint":pin,"key":key.key
                }),
            )
        };
        let watched = || crate::watch::summaries(&desktop.store).unwrap();
        for bad in [Value::Null, json!(""), json!("00".repeat(32)), json!(false)] {
            let (status, reply) = add(&url, bad);
            assert_eq!(status, 400);
            assert!(!reply.to_string().contains(&key.key));
        }
        assert_eq!(add(&format!("http://{addr}"), json!(pin)).0, 400);
        assert!(watched().as_array().unwrap().is_empty());
        let (status, reply) = add(&url, json!(pin.to_uppercase()));
        assert_eq!(status, 200, "{reply}");
        assert_eq!(watched()[0]["fingerprint"], pin);
        assert!(!watched().to_string().contains(&key.key));
        let old = watched()[0]["registration"].clone();
        assert_eq!(change("generate", &first["registration"], true).0, 200);
        let second = cert();
        assert_ne!(second["fingerprint"], pin);
        let mut out = Vec::new();
        assert!(crate::watch::run(&desktop.store, None, false, &mut out).is_err());
        assert!(
            watched()[0]["problem"]
                .as_str()
                .unwrap()
                .contains("pinned certificate")
        );
        let remove = |registration: &Value| {
            call(
                &page,
                "POST",
                "/api/watch/remove",
                json!({"name":"desk","registration":registration}),
            )
        };
        assert_eq!(remove(&old).0, 200);
        assert_eq!(add(&url, second["fingerprint"].clone()).0, 200);
        assert_eq!(remove(&old).0, 400);
        assert_eq!(remove(&watched()[0]["registration"]).0, 200);
        assert!(watched().as_array().unwrap().is_empty());
        let (status, cleared) = change("off", &second["registration"], false);
        assert_eq!(status, 200);
        assert!(
            cleared["message"]
                .as_str()
                .unwrap()
                .contains("External forwarding")
        );
        let settings = proxy.proxy_file().read().unwrap();
        assert!(!settings.lan);
        assert!(settings.enabled);
        assert!(settings.matching(&key.key).is_some());
        assert!(cert()["fingerprint"].is_null());
    }

    #[test]
    fn proxy_https_reloads_files_without_downgrading_a_failed_handshake() {
        let e = env(&OFFLINE);
        let app = Arc::new(app(&e, &OFFLINE));
        std::fs::create_dir_all(e.store.root()).unwrap();
        let key = app.proxy_file().add_key("desk", None).unwrap();
        let https = proxy::settings::Https {
            certificate: e.tmp.path().join("cert.pem"),
            key: e.tmp.path().join("key.pem"),
        };
        let rotate = || {
            let pair = rcgen::generate_simple_self_signed(vec!["127.0.0.1".into()]).unwrap();
            std::fs::write(&https.certificate, pair.cert.pem()).unwrap();
            crate::fsx::write_private(&https.key, &pair.signing_key.serialize_pem()).unwrap();
            let root = reqwest::Certificate::from_der(pair.cert.der()).unwrap();
            reqwest::blocking::Client::builder()
                .no_proxy()
                .tls_certs_only([root])
                .build()
                .unwrap()
        };
        let first = rotate();
        let now = fsx::now_ms();
        assert!(https.expires(now).unwrap() > now);
        app.proxy_file()
            .edit(|s| {
                s.enabled = true;
                s.port = 0;
                s.https = Some(https.clone());
                s.public_url = Some("https://proxy.example:8317".into());
                Ok(())
            })
            .unwrap();
        app.start();
        let addr = app.proxy.status().0.unwrap();
        let url = format!("https://{addr}/v1/models");
        let models =
            |client: &reqwest::blocking::Client| client.get(&url).bearer_auth(&key.key).send();
        assert_eq!(first.get(&url).send().unwrap().status(), 401);
        assert_eq!(models(&first).unwrap().status(), 200);
        assert_eq!(
            first
                .get(format!("http://{addr}/v1/models"))
                .bearer_auth(&key.key)
                .send()
                .unwrap()
                .status(),
            200
        );
        assert_eq!(
            app.proxy_state(true)["baseUrls"]["openai"],
            "https://proxy.example:8317/v1"
        );
        let second = rotate();
        assert!(models(&first).is_err());
        assert_eq!(models(&second).unwrap().status(), 200);
        std::fs::write(&https.key, "invalid").unwrap();
        assert!(models(&second).is_err());
        assert!(https.expires(now).is_err());
    }

    #[test]
    fn proxy_public_urls_are_https_origins_only() {
        use proxy::settings::public_origin;
        assert_eq!(
            public_origin("https://proxy.example:8443/").unwrap(),
            "https://proxy.example:8443"
        );
        for bad in [
            "http://proxy.example",
            "https://user@proxy.example",
            "https://proxy.example/v1",
            "https://proxy.example?x=3",
            "https://proxy.example#x",
            "https://$(date).example",
        ] {
            assert!(public_origin(bad).is_err());
        }
    }

    #[test]
    fn concurrent_proxy_requests_renew_once_without_the_timer_grace() {
        let mut server = mockito::Server::new();
        let e = env(&server.url());
        e.stored("work", "u-work", -1);
        e.sign_in(
            e.store.get("claude", "work").unwrap().unwrap().creds,
            account("u-work"),
        );
        let app = Arc::new(app(&e, &server.url()));
        let key = app.proxy_file().add_key("desk", None).unwrap();
        app.proxy_file()
            .edit(|s| {
                s.port = 0;
                s.enabled = true;
                Ok(())
            })
            .unwrap();
        app.start();
        let url = format!("http://{}/v1/messages", app.proxy.status().0.unwrap());
        let client = reqwest::blocking::Client::builder()
            .no_proxy()
            .build()
            .unwrap();
        let request = || {
            client
                .post(&url)
                .bearer_auth(&key.key)
                .json(&json!({"model":"claude-x","messages":[]}))
                .send()
                .unwrap()
        };
        let grant = server
            .mock("POST", "/v1/oauth/token")
            .match_body(mockito::Matcher::PartialJson(
                json!({"refresh_token":"r-work"}),
            ))
            .with_body(
                json!({"access_token":"a-fresh","refresh_token":"r-fresh","expires_in":3600})
                    .to_string(),
            )
            .expect(1)
            .create();
        server
            .mock("GET", "/api/oauth/profile")
            .with_body(profile_body("u-work"))
            .create();
        let sent = server
            .mock("POST", "/v1/messages")
            .match_query(mockito::Matcher::Any)
            .match_header("authorization", "Bearer a-fresh")
            .with_body("ok")
            .expect(2)
            .create();
        std::thread::scope(|s| {
            let other = s.spawn(request);
            assert_eq!(request().status(), 200);
            assert_eq!(other.join().unwrap().status(), 200);
        });
        grant.assert();
        sent.assert();
        assert_eq!(e.live_refresh_token().as_deref(), Some("r-fresh"));
        assert_eq!(e.stored_refresh_token("work").as_deref(), Some("r-fresh"));
    }

    #[test]
    fn concurrent_proxy_failures_share_one_grant_and_allow_a_later_retry() {
        let mut server = mockito::Server::new();
        let e = env(&server.url());
        e.stored("work", "u-work", -1);
        e.sign_in(
            e.store.get("claude", "work").unwrap().unwrap().creds,
            account("u-work"),
        );
        let app = app(&e, &server.url());
        let grant = server
            .mock("POST", "/v1/oauth/token")
            .with_status(503)
            .expect(2)
            .create();
        let renew = || {
            proxy::Backend::renew_expired(&app, &e.claude)
                .unwrap_err()
                .status
        };
        std::thread::scope(|s| {
            let hold = app.store.lock().unwrap();
            let a = s.spawn(renew);
            let b = s.spawn(renew);
            let start = Instant::now();
            let joined = || {
                app.renewals
                    .lock()
                    .unwrap()
                    .get("claude")
                    .is_some_and(|r| r.strong_count() == 2)
            };
            while !joined() && start.elapsed() < Duration::from_secs(5) {
                std::thread::yield_now();
            }
            let together = joined();
            drop(hold);
            assert!(together);
            assert_eq!(a.join().unwrap(), 503);
            assert_eq!(b.join().unwrap(), 503);
        });
        assert_eq!(renew(), 503);
        grant.assert();
    }

    #[test]
    fn the_proxy_only_asks_for_sign_in_on_a_definitive_refusal() {
        for (status, expected, enabled) in [(400, 401, true), (503, 503, true), (400, 401, false)] {
            let mut server = mockito::Server::new();
            let e = env(&server.url());
            e.stored("work", "u-work", -1);
            e.sign_in(
                e.store.get("claude", "work").unwrap().unwrap().creds,
                account("u-work"),
            );
            let app = app(&e, &server.url());
            if !enabled {
                std::fs::write(&app.places.config, "[refresh]\nactive = false\n").unwrap();
            }
            let grant = server
                .mock("POST", "/v1/oauth/token")
                .with_status(status)
                .with_body(r#"{"error":"invalid_grant","detail":"private-value"}"#)
                .expect(usize::from(enabled) + usize::from(enabled && status == 400))
                .create();
            let renew = || proxy::Backend::renew_expired(&app, &e.claude).unwrap_err();
            let refusal = renew();
            assert_eq!(refusal.status, expected);
            assert!(!refusal.message.contains("private-value"));
            if status == 400 && enabled {
                assert!(refusal.message.contains("claude/work"));
                assert!(refusal.message.contains("remuda login work"));
                assert_eq!(renew().status, 401);
                let marker = e
                    .store
                    .root()
                    .read_dir()
                    .unwrap()
                    .flatten()
                    .find(|f| f.file_name().to_string_lossy().starts_with(".rejected-"))
                    .unwrap()
                    .path();
                std::fs::remove_file(&marker).unwrap();
                std::fs::create_dir(&marker).unwrap();
                let retry = renew();
                assert_eq!(retry.status, 401);
                assert!(retry.message.contains("remuda login work"));
            } else {
                assert!(!refusal.message.contains("remuda login"));
            }
            grant.assert();
        }
    }

    #[test]
    fn the_proxy_names_the_stored_login_it_spends_and_logs_each_request() {
        let e = env(&OFFLINE);
        e.stored("work", "u-work", HOUR);
        let app = app(&e, &OFFLINE);
        let backend: &dyn proxy::Backend<Provider = dyn proxy::Inference> = &app;
        let work = e.store.get("claude", "work").unwrap().unwrap();
        let claude = Claude::at(e.tmp.path(), Api::local(&OFFLINE));

        assert_eq!(
            backend.whose(&claude, &work.creds),
            Some((crate::ops::testing::id("u-work"), "work".to_owned()))
        );
        assert_eq!(
            backend.whose(&claude, &oauth("a-other", "r-other", HOUR)),
            None
        );

        let request: inferfolio::usage::requests::Request = serde_json::from_value(json!({
            "at": 1, "provider": "claude", "model": "claude-x", "format": "messages",
            "stream": false, "outcome": "ok", "status": 200, "latencyMs": 5,
        }))
        .unwrap();
        backend.record(request.clone());
        assert_eq!(
            inferfolio::usage::requests::read(e.store.root()).unwrap(),
            vec![request]
        );
    }

    #[test]
    fn the_proxy_logs_a_refused_login_once_and_when_it_is_spent_again() {
        let e = env(&OFFLINE);
        e.stored("work", "u-work", HOUR);
        let app = app(&e, &OFFLINE);
        let backend: &dyn proxy::Backend<Provider = dyn proxy::Inference> = &app;
        backend.spent("claude", None);
        backend.spent("claude", Some("Claude Code is signed out"));
        backend.spent("claude", Some("Claude Code is signed out"));
        backend.spent("claude", None);
        backend.spent("claude", None);
        let seen: Vec<(Kind, String, bool, String)> = logbook::read(&e.store)
            .into_iter()
            .map(|e| (e.kind, e.subject(), e.ok, e.message))
            .collect();
        assert_eq!(
            seen,
            [
                (
                    Kind::Proxy,
                    "claude".to_owned(),
                    false,
                    "Claude Code is signed out".to_owned()
                ),
                (
                    Kind::Proxy,
                    "claude".to_owned(),
                    true,
                    "spending the active login again".to_owned()
                ),
            ]
        );
    }

    #[test]
    fn a_broken_config_stops_auto_mode_and_says_why() {
        let e = env(&OFFLINE);
        let app = on_perso(&e, true);
        std::fs::write(places(&e).config, "[auto.claude\n").unwrap();

        app.auto_round(&Zoned::now());

        let (_, state) = call(&app, "GET", "/api/state", Value::Null);
        assert!(
            state["auto"]["error"]
                .as_str()
                .unwrap()
                .contains("is not valid")
        );
        assert_eq!(e.live_refresh_token().as_deref(), Some("r-perso"));
    }

    #[test]
    fn a_config_edited_by_hand_reports_what_it_names_wrongly() {
        let e = env(&OFFLINE);
        e.stored("work", "u-work", HOUR);
        let app = app(&e, &OFFLINE);
        std::fs::write(places(&e).config, "[auto.claude]\nlogins = [\"gone\"]\n").unwrap();

        let (status, r) = call(&app, "GET", "/api/config", Value::Null);

        assert_eq!(status, 200);
        assert_eq!(r["problems"][0]["at"], "auto.claude.logins");
        assert_eq!(r["problems"][0]["message"], "no stored login claude/gone");
    }

    #[test]
    fn renaming_and_removing_from_the_page_keep_the_config_in_step() {
        let e = env(&OFFLINE);
        e.stored("work", "u-work", HOUR);
        e.stored("perso", "u-perso", HOUR);
        let app = app(&e, &OFFLINE);
        let path = places(&e).config;
        std::fs::write(&path, "[auto.claude]\nlogins = [\"work\", \"perso\"]\n").unwrap();

        call(
            &app,
            "POST",
            "/api/rename",
            json!({"name": "work", "to": "job"}),
        );
        call(&app, "POST", "/api/remove", json!({"name": "perso"}));

        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "[auto.claude]\nlogins = [\"job\"]\n"
        );
    }

    #[test]
    fn a_config_edit_wakes_the_page() {
        let e = env(&OFFLINE);
        let app = app(&e, &OFFLINE);
        let before = app.fingerprint();
        std::fs::write(places(&e).config, "[schedules.x]\n").unwrap();
        assert_ne!(app.fingerprint(), before);
    }

    #[test]
    fn a_refresh_and_a_switch_ask_tokengauge_to_fetch_now() {
        let e = env(&OFFLINE);
        e.stored("work", "u-work", 3 * HOUR);
        e.stored("perso", "u-perso", 3 * HOUR);
        let work = e.store.get("claude", "work").unwrap().unwrap();
        e.sign_in(work.creds, account("u-work"));
        let app = app(&e, &OFFLINE);
        let heard = gauge_daemon(&e);

        let (status, _) = call(&app, "POST", "/api/refresh", json!({}));
        assert_eq!(status, 200);
        assert_eq!(heard(), "{\"cmd\":\"refresh\"}\n");
        let (status, _) = call(&app, "POST", "/api/use", json!({"name": "perso"}));
        assert_eq!(status, 200);
        assert_eq!(heard(), "{\"cmd\":\"refresh\"}\n");
    }

    #[test]
    fn a_refresh_that_failed_still_asks_tokengauge_to_fetch() {
        let e = env(&OFFLINE);
        e.stored("work", "u-work", 3 * HOUR);
        e.stored("perso", "u-perso", HOUR);
        let work = e.store.get("claude", "work").unwrap().unwrap();
        e.sign_in(work.creds, account("u-work"));
        let app = app(&e, &OFFLINE);
        let heard = gauge_daemon(&e);

        let (status, _) = call(&app, "POST", "/api/refresh", json!({}));
        assert_eq!(status, 400);
        assert_eq!(heard(), "{\"cmd\":\"refresh\"}\n");
    }

    #[test]
    fn a_live_login_nobody_stored_can_be_imported() {
        let e = env(&OFFLINE);
        e.sign_in(oauth("a1", "r1", HOUR), account("u-new"));
        let app = app(&e, &OFFLINE);
        let (_, state) = call(&app, "GET", "/api/state", Value::Null);
        assert_eq!(state["live"][0]["state"], "unstored");
        assert_eq!(state["live"][0]["email"], "u-new@example.com");
        let (_, r) = call(&app, "POST", "/api/import", json!({"name": "new"}));
        assert_eq!(r["message"], "stored claude/new (u-new@example.com, max)");
    }

    fn stored_in_org(e: &Env, name: &str) {
        let mut identity = identity(&format!("u-{name}"));
        identity.oauth_account.as_mut().unwrap()["organizationUuid"] = json!(format!("o-{name}"));
        let creds = oauth(&format!("a-{name}"), &format!("r-{name}"), HOUR);
        e.store
            .save(&crate::store::Entry::new(
                "claude", name, creds, identity, 1,
            ))
            .unwrap();
    }

    const CLI: &str = r"^claude-cli/\S+ \(external, cli\)$";

    fn usage_offering(server: &mut mockito::Server, grant: Value) -> mockito::Mock {
        usage_offering_to(server, "a-work", grant)
    }

    fn usage_offering_to(server: &mut mockito::Server, token: &str, grant: Value) -> mockito::Mock {
        server
            .mock("GET", "/api/oauth/usage")
            .match_query(mockito::Matcher::UrlEncoded(
                "cedar_ember".into(),
                "1".into(),
            ))
            .match_header("authorization", format!("Bearer {token}").as_str())
            .match_header("anthropic-beta", "oauth-2025-04-20")
            .match_header("user-agent", mockito::Matcher::Regex(CLI.into()))
            .with_body(
                json!({"cedar_ember": {"eligible": true, "at_limit": false, "grants": [grant],
                    "next_grant_id": "launch"}})
                .to_string(),
            )
            .create()
    }

    #[test]
    fn a_banked_reset_is_spent_with_its_logins_own_token() {
        let mut server = mockito::Server::new();
        let e = env(&server.url());
        stored_in_org(&e, "work");
        let asked = usage_offering(
            &mut server,
            json!({"id": "launch", "resets_left": 1, "usable_now": true}),
        );
        let spent = server
            .mock("POST", "/api/organizations/o-work/reset_rate_limits")
            .match_header("authorization", "Bearer a-work")
            .match_header("anthropic-beta", "oauth-2025-04-20")
            .match_header("user-agent", mockito::Matcher::Regex(CLI.into()))
            .match_body(mockito::Matcher::AllOf(vec![
                mockito::Matcher::PartialJson(
                    json!({"program": "cedar_ember", "grant_id": "launch"}),
                ),
                mockito::Matcher::Regex(
                    r#""request_id":"[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}""#
                        .into(),
                ),
            ]))
            .with_body(json!({"result": "applied"}).to_string())
            .expect(1)
            .create();
        let nudged = gauge_daemon(&e);
        let app = app(&e, &server.url());

        let (status, r) = call(&app, "POST", "/api/reset", json!({"name": "work"}));
        assert_eq!(status, 200, "{r}");
        assert_eq!(r["message"], "claude/work: banked reset applied");
        let logged = logbook::read(&e.store);
        assert_eq!(
            (
                logged[0].kind,
                logged[0].subject().as_str(),
                logged[0].ok,
                logged[0].by
            ),
            (Kind::Reset, "claude/work", true, Some(By::Page))
        );
        asked.assert();
        spent.assert();
        assert_eq!(nudged(), "{\"cmd\":\"refresh\"}\n");
    }

    #[test]
    fn a_confirmed_reset_records_the_selected_grant_and_pre_reset_readings() {
        let mut server = mockito::Server::new();
        let e = env(&server.url());
        stored_in_org(&e, "work");
        server.mock("GET", "/api/oauth/usage").match_query(mockito::Matcher::Any)
            .with_body(json!({
                "seven_day": {"utilization": 52.1},
                "cedar_ember": {"eligible": true, "next_grant_id": "launch", "grants": [
                    {"id": "weekly", "type": "weekly", "resets_left": 1, "usable_now": true},
                    {"id": "launch", "type": "full", "resets_left": 1, "usable_now": true,
                     "gives_back_weekly": true, "clears": ["five_hour", "seven_day_overage_included"],
                     "percent_used": {"seven_day_overage_included": 96}}
                ]}
            }).to_string()).create();
        server
            .mock("POST", "/api/organizations/o-work/reset_rate_limits")
            .with_body(r#"{"result":"reset"}"#)
            .create();
        let app = app(&e, &server.url());
        let (status, r) = call(&app, "POST", "/api/reset", json!({"name":"work"}));
        assert_eq!(status, 200, "{r}");
        let events = logbook::read(&e.store);
        let reset = events[0].reset.as_ref().unwrap();
        assert_eq!(reset.kind, "fable");
        assert_eq!(reset.clears, ["five_hour", "seven_day_overage_included"]);
        assert_eq!((reset.weekly, reset.fable), (Some(52), Some(96)));
        assert_eq!(
            reset.account,
            inferfolio::usage::account_digest(&crate::ops::testing::id("u-work"))
        );
    }

    #[test]
    fn a_reset_asked_by_kind_spends_a_grant_of_that_kind() {
        let mut server = mockito::Server::new();
        let e = env(&server.url());
        stored_in_org(&e, "work");
        server
            .mock("GET", "/api/oauth/usage")
            .match_query(mockito::Matcher::Any)
            .with_body(
                json!({"cedar_ember": {"eligible": true, "at_limit": false, "next_grant_id": "launch",
                    "grants": [
                        {"id": "launch", "resets_left": 1, "usable_now": true, "type": "full",
                         "gives_back_weekly": true, "clears": ["seven_day_overage_included"],
                         "percent_used": {"seven_day_overage_included": 30}},
                        {"id": "weekly-1", "resets_left": 1, "usable_now": true, "type": "weekly"},
                    ]}})
                .to_string(),
            )
            .create();
        let spent = server
            .mock("POST", "/api/organizations/o-work/reset_rate_limits")
            .match_body(mockito::Matcher::PartialJson(
                json!({"program": "cedar_ember", "grant_id": "weekly-1"}),
            ))
            .with_body(json!({"result": "applied"}).to_string())
            .expect(1)
            .create();
        let app = app(&e, &server.url());

        let (status, r) = call(
            &app,
            "POST",
            "/api/reset",
            json!({"name": "work", "kind": "weekly"}),
        );
        assert_eq!(status, 200, "{r}");
        spent.assert();

        for kind in [json!("lunar"), json!(5), Value::Null] {
            let (status, r) = call(
                &app,
                "POST",
                "/api/reset",
                json!({"name": "work", "kind": kind}),
            );
            assert_ne!(status, 200, "{kind}");
            assert!(r.to_string().contains("unknown reset kind"), "{kind}: {r}");
        }

        let (status, r) = call(
            &app,
            "POST",
            "/api/reset",
            json!({"name": "work", "kind": "session"}),
        );
        assert_ne!(status, 200);
        assert!(r.to_string().contains("no 5-hour reset can be used"), "{r}");
        spent.assert();
    }

    /// TokenGauge's figures for `work`, read `age_ms` ago, naming a Fable reset.
    fn gauge_naming(e: &Env, grant: Value, age_ms: i64, resets_in_ms: i64) {
        let at = |ms: i64| {
            jiff::Timestamp::from_millisecond(crate::fsx::now_ms() + ms)
                .unwrap()
                .to_string()
        };
        let digest = inferfolio::usage::account_digest(&crate::ops::testing::id("u-work"));
        let mut kind = json!({"kind": "fable", "count": 1,
            "clears": ["five_hour", "seven_day_overage_included"]});
        kind.as_object_mut()
            .unwrap()
            .extend(grant.as_object().unwrap().clone());
        let week = json!({"usedPercent": 52, "windowMinutes": 10080, "resetsAt": at(resets_in_ms)});
        let fable =
            json!({"usedPercent": 96, "windowMinutes": 10080, "resetsAt": at(resets_in_ms)});
        std::fs::write(
            e.tmp.path().join("tokengauge-usage.json"),
            json!({"payloads": [{
                "provider": "claude", "credential": "work", "active": true,
                "accountDigest": digest,
                "usage": {
                    "updatedAt": at(-age_ms),
                    "secondary": week,
                    "extraRateWindows": [{"id": "fable", "title": "Fable only", "window": fable}],
                    "bankedResets": {"available": 1, "kinds": [kind]},
                },
            }]})
            .to_string(),
        )
        .unwrap();
    }

    const MINUTE: i64 = 60_000;

    fn reset_fable(app: &App) -> (u16, Value) {
        call(
            app,
            "POST",
            "/api/reset",
            json!({"name": "work", "kind": "fable"}),
        )
    }

    #[test]
    fn a_reset_tokengauge_named_is_spent_while_the_usage_endpoint_answers_429() {
        let mut server = mockito::Server::new();
        let e = env(&server.url());
        stored_in_org(&e, "work");
        gauge_naming(&e, json!({"grantId": "launch"}), 40 * MINUTE, HOUR);
        let usage = server
            .mock("GET", "/api/oauth/usage")
            .match_query(mockito::Matcher::Any)
            .with_status(429)
            .expect(2)
            .create();
        let spent = server
            .mock("POST", "/api/organizations/o-work/reset_rate_limits")
            .match_header("authorization", "Bearer a-work")
            .match_body(mockito::Matcher::PartialJson(
                json!({"program": "cedar_ember", "grant_id": "launch"}),
            ))
            .with_body(r#"{"result":"reset"}"#)
            .expect(1)
            .create();
        let app = app(&e, &server.url());

        let (status, r) = reset_fable(&app);
        assert_eq!(status, 200, "{r}");
        assert_eq!(r["message"], "claude/work: banked reset reset");
        let events = logbook::read(&e.store);
        let reset = events[0].reset.as_ref().unwrap();
        assert_eq!(reset.kind, "fable");
        assert_eq!(reset.clears, ["five_hour", "seven_day_overage_included"]);
        assert_eq!(
            (reset.weekly, reset.fable),
            (None, None),
            "figures 40 minutes old are no reading of the moment it was spent"
        );

        // The same figures are from before that reset, so they name no other.
        let (status, r) = reset_fable(&app);
        assert_ne!(status, 200);
        assert!(r.to_string().contains("usage endpoint answered 429"), "{r}");
        usage.assert();
        spent.assert();
    }

    #[test]
    fn what_the_endpoint_says_now_wins_over_tokengauges_figures() {
        let mut server = mockito::Server::new();
        let e = env(&server.url());
        stored_in_org(&e, "work");
        gauge_naming(&e, json!({"grantId": "launch"}), 40 * MINUTE, HOUR);
        usage_offering(
            &mut server,
            json!({"id": "launch", "resets_left": 1, "usable_now": true, "gives_back_weekly": true,
                "percent_used": {"seven_day_overage_included": 0}}),
        );
        let spent = server
            .mock("POST", mockito::Matcher::Any)
            .expect(0)
            .create();
        let (status, r) = reset_fable(&app(&e, &server.url()));
        assert_ne!(status, 200);
        assert!(r.to_string().contains("nothing to clear"), "{r}");
        spent.assert();
    }

    #[test]
    fn a_reset_nobody_answered_for_is_finished_before_another_is_chosen() {
        let mut server = mockito::Server::new();
        let e = env(&server.url());
        stored_in_org(&e, "work");
        let offer = |id: &str| {
            json!({"id": id, "resets_left": 1, "usable_now": true, "gives_back_weekly": true,
                "percent_used": {"seven_day_overage_included": 96}})
        };
        let ids = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let answer = |server: &mut mockito::Server, status: usize| {
            let ids = ids.clone();
            server
                .mock("POST", "/api/organizations/o-work/reset_rate_limits")
                .match_body(mockito::Matcher::PartialJson(json!({"grant_id": "launch"})))
                .with_status(status)
                .with_body_from_request(move |r| {
                    let sent: Value = serde_json::from_slice(r.body().unwrap()).unwrap();
                    ids.lock().unwrap().push(sent["request_id"].clone());
                    br#"{"result":"reset"}"#.to_vec()
                })
                .expect(1)
                .create()
        };
        let app = app(&e, &server.url());
        usage_offering(&mut server, offer("launch"));
        let lost = answer(&mut server, 502);
        assert_ne!(reset_fable(&app).0, 200);
        lost.assert();

        server.reset();
        usage_offering(&mut server, offer("another"));
        let retried = answer(&mut server, 200);
        let (status, r) = reset_fable(&app);
        assert_eq!(status, 200, "{r}");
        retried.assert();
        let ids = ids.lock().unwrap();
        assert_eq!(ids.len(), 2);
        assert_eq!(ids[0], ids[1]);
        let events = logbook::read(&e.store);
        let reset = events.iter().find_map(|e| e.reset.as_ref()).unwrap();
        assert_eq!(reset.kind, "fable");
        assert_eq!(reset.fable, None, "a reading from before the first attempt");
    }

    #[test]
    fn only_a_confirmed_reset_makes_older_figures_wrong() {
        let e = env("http://127.0.0.1:1");
        stored_in_org(&e, "work");
        let snapshot = e.tmp.path().join("tokengauge-usage.json");
        gauge_naming(&e, json!({"grantId": "launch"}), MINUTE, HOUR);
        let entry = e.store.get("claude", "work").unwrap().unwrap();
        let mut others = Event::new(Kind::Reset, true, "claude/work: banked reset reset")
            .about("claude", Some("work"));
        others.reset = Some(logbook::Reset {
            account: "someone-else".into(),
            kind: "fable".into(),
            clears: Vec::new(),
            weekly: None,
            fable: None,
        });
        logbook::note(&e.store, others);
        for (result, named) in [("unavailable", true), ("unknown", true), ("reset", false)] {
            let message = format!("claude/work: banked reset {result}");
            logbook::note(
                &e.store,
                Event::new(Kind::Reset, true, message).about("claude", Some("work")),
            );
            let known = crate::gauge::known_grant(&snapshot, &e.store, &entry, "fable");
            assert_eq!(known.is_some(), named, "{result}");
        }
    }

    #[test]
    fn figures_that_could_be_wrong_name_no_reset() {
        let named = json!({"grantId": "launch"});
        for (case, grant, age, resets_in) in [
            ("no id", json!({}), MINUTE, HOUR),
            (
                "nothing to clear",
                json!({"grantId": "launch", "idle": true}),
                MINUTE,
                HOUR,
            ),
            (
                "expired",
                json!({"grantId": "launch", "expiresAt": "2026-01-01T00:00:00Z"}),
                MINUTE,
                HOUR,
            ),
            ("too old", named.clone(), 91 * MINUTE, HOUR),
            ("a window started over", named, 5 * MINUTE, -MINUTE),
        ] {
            let mut server = mockito::Server::new();
            let e = env(&server.url());
            stored_in_org(&e, "work");
            gauge_naming(&e, grant, age, resets_in);
            let usage = server
                .mock("GET", "/api/oauth/usage")
                .match_query(mockito::Matcher::Any)
                .with_status(429)
                .expect(1)
                .create();
            let spent = server
                .mock("POST", mockito::Matcher::Any)
                .expect(0)
                .create();
            let (status, r) = reset_fable(&app(&e, &server.url()));
            assert_ne!(status, 200, "{case}: {r}");
            usage.assert();
            spent.assert();
        }
    }

    #[test]
    fn another_accounts_figures_name_no_reset() {
        let e = env("http://127.0.0.1:1");
        stored_in_org(&e, "work");
        let snapshot = e.tmp.path().join("tokengauge-usage.json");
        gauge_naming(&e, json!({"grantId": "launch"}), MINUTE, HOUR);
        let entry = e.store.get("claude", "work").unwrap().unwrap();
        let known = |kind: &str| crate::gauge::known_grant(&snapshot, &e.store, &entry, kind);
        assert_eq!(known("fable").unwrap().id, "launch");
        assert_eq!(known("weekly"), None);

        let mut data: Value = serde_json::from_slice(&std::fs::read(&snapshot).unwrap()).unwrap();
        let twin = data["payloads"][0].clone();
        data["payloads"].as_array_mut().unwrap().push(twin);
        std::fs::write(&snapshot, data.to_string()).unwrap();
        assert_eq!(known("fable"), None, "two payloads under one name");
        data["payloads"].as_array_mut().unwrap().pop();
        data["payloads"][0]["accountDigest"] = json!("someone-else");
        std::fs::write(&snapshot, data.to_string()).unwrap();
        assert_eq!(known("fable"), None);
    }

    #[test]
    fn a_reset_the_endpoint_would_refuse_is_never_asked_for() {
        let mut server = mockito::Server::new();
        let e = env(&server.url());
        stored_in_org(&e, "work");
        usage_offering(
            &mut server,
            json!({"id": "launch", "resets_left": 0, "usable_now": false}),
        );
        let spent = server
            .mock("POST", mockito::Matcher::Any)
            .expect(0)
            .create();
        let app = app(&e, &server.url());

        let (status, r) = call(&app, "POST", "/api/reset", json!({"name": "work"}));
        assert_ne!(status, 200);
        assert!(r.to_string().contains("no banked reset"), "{r}");
        spent.assert();
    }

    #[test]
    fn the_login_in_use_is_spent_with_the_token_its_cli_rotated_to() {
        let mut server = mockito::Server::new();
        server
            .mock("GET", "/api/oauth/profile")
            .with_body(profile_body("u-work"))
            .create();
        let e = env(&server.url());
        stored_in_org(&e, "work");
        let mut live_account = account("u-work");
        live_account["organizationUuid"] = json!("o-work");
        e.sign_in(oauth("a-new", "r-new", HOUR), live_account);
        usage_offering_to(
            &mut server,
            "a-new",
            json!({"id": "launch", "resets_left": 1, "usable_now": true}),
        );
        let spent = server
            .mock("POST", "/api/organizations/o-work/reset_rate_limits")
            .match_header("authorization", "Bearer a-new")
            .with_body(json!({"result": "applied"}).to_string())
            .expect(1)
            .create();
        let app = app(&e, &server.url());

        let (status, r) = call(&app, "POST", "/api/reset", json!({"name": "work"}));
        assert_eq!(status, 200, "{r}");
        spent.assert();
        assert_eq!(e.stored_refresh_token("work").as_deref(), Some("r-new"));
    }

    #[test]
    fn a_refused_reset_says_what_the_endpoint_answered_and_nudges_nothing() {
        let mut server = mockito::Server::new();
        let e = env(&server.url());
        stored_in_org(&e, "work");
        usage_offering(
            &mut server,
            json!({"id": "launch", "resets_left": 1, "usable_now": true}),
        );
        server
            .mock("POST", "/api/organizations/o-work/reset_rate_limits")
            .with_status(409)
            .with_body(format!("already used{}", "!".repeat(500)))
            .create();
        let nudges =
            std::os::unix::net::UnixListener::bind(e.tmp.path().join("tokengauge.sock")).unwrap();
        nudges.set_nonblocking(true).unwrap();
        let app = app(&e, &server.url());

        let (status, r) = call(&app, "POST", "/api/reset", json!({"name": "work"}));
        assert_ne!(status, 200);
        let error = r["error"].as_str().unwrap();
        assert!(
            error.contains("409") && error.contains("already used"),
            "{error}"
        );
        assert!(error.len() < 400, "{error}");
        assert!(nudges.accept().is_err(), "a failed reset nudged TokenGauge");
        let logged = logbook::read(&e.store);
        assert_eq!(
            (logged[0].kind, logged[0].ok, logged[0].message.as_str()),
            (Kind::Reset, false, error)
        );
    }

    #[test]
    fn a_login_without_an_organization_spends_nothing() {
        let mut server = mockito::Server::new();
        let e = env(&server.url());
        let mut identity = crate::ops::testing::identity("u-work");
        identity.account_id = "u-work".into();
        identity.oauth_account = Some(json!({"accountUuid": "u-work"}));
        let creds = crate::ops::testing::oauth("a-work", "r-work", HOUR);
        e.store
            .save(&crate::store::Entry::new(
                "claude", "work", creds, identity, 1,
            ))
            .unwrap();
        let asked = server.mock("GET", mockito::Matcher::Any).expect(0).create();
        let spent = server
            .mock("POST", mockito::Matcher::Any)
            .expect(0)
            .create();
        let app = app(&e, &server.url());

        let (status, r) = call(&app, "POST", "/api/reset", json!({"name": "work"}));
        assert_ne!(status, 200);
        assert!(r.to_string().contains("names no organization"), "{r}");
        asked.assert();
        spent.assert();
    }

    #[test]
    fn watched_sign_in_from_status_renews_only_the_server_and_updates_the_desktop() {
        watched_sign_in(false, false);
    }

    #[test]
    fn watched_sign_in_refreshes_status_and_reports_a_failed_active_install() {
        watched_sign_in(true, false);
    }

    #[test]
    fn watched_sign_in_uses_the_pin_for_both_requests_and_refresh() {
        watched_sign_in(false, true);
    }

    fn watched_sign_in(block_install: bool, pinned: bool) {
        let mut provider = mockito::Server::new();
        let token = provider
            .mock("POST", "/v1/oauth/token")
            .with_body(
                json!({"access_token":"a-remote","refresh_token":"r-remote","expires_in":28800})
                    .to_string(),
            )
            .expect(1)
            .create();
        let profile = provider
            .mock("GET", "/api/oauth/profile")
            .with_body(profile_body("company"))
            .expect(1)
            .create();
        let server = env(&provider.url());
        server.stored("team", "company", HOUR);
        server.sign_in(
            server.store.get("claude", "team").unwrap().unwrap().creds,
            account("company"),
        );
        let proxy = Arc::new(app(&server, &provider.url()));
        let settings = proxy.proxy_file();
        let key = settings.add_key("desktop", None).unwrap();
        settings
            .edit(|s| {
                s.enabled = true;
                s.port = 0;
                s.keys[0].relogin = true;
                Ok(())
            })
            .unwrap();
        proxy.start();
        let desktop = env(&OFFLINE);
        let page = app(&desktop, &OFFLINE);
        let watch = desktop.store.root().join(".watch.json");
        if pinned {
            let url = format!("https://{}", proxy.proxy.status().0.unwrap());
            let pin = settings
                .self_signed(Some(&url), false)
                .unwrap()
                .https
                .unwrap()
                .inspect(fsx::now_ms())
                .unwrap()
                .fingerprint;
            crate::watch::add(
                &desktop.store,
                &url,
                Some("box"),
                key.key.clone(),
                Some(&pin),
            )
            .unwrap();
        } else {
            fsx::write_json(
                &watch,
                &json!({"box":{
                    "origin":format!("http://{}",proxy.proxy.status().0.unwrap()),
                    "key":key.key,"updated":1,"logins":[],"delivered":{},"offline":false
                }}),
            )
            .unwrap();
        }
        let registration =
            call(&page, "GET", "/api/state", Value::Null).1["watched"][0]["registration"].clone();
        let original = fsx::read_json(&watch).unwrap().unwrap();
        let mut replacement = original.clone();
        replacement["box"]["key"] = json!("rmd-replacement");
        fsx::write_json(&watch, &replacement).unwrap();
        let (status, stale) = call(
            &page,
            "POST",
            "/api/watch/login",
            json!({"machine":"box","provider":"claude","name":"team","registration":registration}),
        );
        assert_eq!(status, 400);
        assert!(stale["error"].as_str().unwrap().contains("changed"));
        fsx::write_json(&watch, &original).unwrap();
        let (status, pending) = call(
            &page,
            "POST",
            "/api/watch/login",
            json!({"machine":"box","provider":"claude","name":"team",
                "registration":registration}),
        );
        assert_eq!(status, 200, "{pending}");
        assert!(!pending.to_string().contains(&key.key));
        let url = reqwest::Url::parse(pending["url"].as_str().unwrap()).unwrap();
        let state = url.query_pairs().find(|(k, _)| k == "state").unwrap().1;
        if block_install {
            std::fs::create_dir(
                server
                    .tmp
                    .path()
                    .join(format!("..claude.json.remuda-{}", std::process::id())),
            )
            .unwrap();
        }
        let (status, result) = call(
            &page,
            "POST",
            "/api/watch/login/finish",
            json!({"machine":"box","id":pending["id"],"binding":pending["binding"],"code":format!("c#{state}")}),
        );
        assert_eq!(
            server.stored_refresh_token("team").as_deref(),
            Some("r-remote")
        );
        if block_install {
            assert_eq!(status, 400, "{result}");
            let message = result["error"].as_str().unwrap();
            assert!(
                message.contains("saved on box") && message.contains("active CLI update failed"),
                "{message}"
            );
            assert!(!message.contains("r-remote") && !message.contains(".json"));
            assert_eq!(server.live_refresh_token().as_deref(), Some("r-team"));
        } else {
            assert_eq!(status, 200, "{result}");
            assert_eq!(result, json!({"renewed":true}));
            assert_eq!(server.live_refresh_token().as_deref(), Some("r-remote"));
        }
        assert!(desktop.store.get("claude", "team").unwrap().is_none());
        assert!(desktop.live_refresh_token().is_none());
        let state = call(&page, "GET", "/api/state", Value::Null).1;
        let row = &state["watched"][0]["logins"][0];
        assert_eq!(row["name"], "team");
        assert_eq!(row["state"], "ok");
        assert_eq!(row["canRelogin"], true);
        assert!(!state.to_string().contains(&key.key));
        let saved = std::fs::read_to_string(watch).unwrap();
        for secret in ["r-remote", "a-remote", "@example.com"] {
            assert!(!saved.contains(secret));
        }
        token.assert();
        profile.assert();
    }

    #[test]
    fn proxy_relogin_requires_the_same_key_and_account() {
        let mut server = mockito::Server::new();
        let token = server
            .mock("POST", "/v1/oauth/token")
            .with_body(
                json!({"access_token":"a-login","refresh_token":"r-login","expires_in":28800})
                    .to_string(),
            )
            .expect(3)
            .create();
        let wrong = server
            .mock("GET", "/api/oauth/profile")
            .with_body(profile_body("another"))
            .expect(1)
            .create();
        let e = env(&server.url());
        e.stored("team", "company", HOUR);
        e.sign_in(
            e.store.get("claude", "team").unwrap().unwrap().creds,
            account("company"),
        );
        let mut application = app(&e, &server.url());
        application.providers.push(Box::new(crate::codex::Codex::at(
            e.tmp.path(),
            crate::codex::Api::local(&server.url()),
            0,
        )));
        std::fs::write(e.store.root().join("codex"), "not a directory").unwrap();
        let app = Arc::new(application);
        let file = app.proxy_file();
        let key = file.add_key("laptop", None).unwrap();
        let second = file.add_key("desktop", None).unwrap();
        file.edit(|s| {
            s.enabled = true;
            s.port = 0;
            Ok(())
        })
        .unwrap();
        app.start();
        let url = format!("http://{}/remuda/v1/login", app.proxy.status().0.unwrap());
        let client = reqwest::blocking::Client::builder()
            .no_proxy()
            .build()
            .unwrap();
        let post = |k: &str, body: Value| {
            let response = client.post(&url).bearer_auth(k).json(&body).send().unwrap();
            let status = response.status().as_u16();
            let body = response.json::<Value>().unwrap();
            assert!(!body.to_string().contains("r-login"));
            assert!(!body.to_string().contains("@example.com"));
            (status, body)
        };
        let begin = |name| {
            post(
                &key.key,
                json!({"action":"begin","provider":"claude","name":name}),
            )
        };
        let set = |id: &str, allow| {
            assert_eq!(
                call(
                    &app,
                    "POST",
                    "/api/proxy/keys/relogin",
                    json!({"id":id,"allow":allow})
                )
                .0,
                200
            );
        };
        let finish = || {
            let (status, pending) = begin("team");
            assert_eq!(status, 200, "{pending}");
            let link = reqwest::Url::parse(pending["url"].as_str().unwrap()).unwrap();
            let state = link.query_pairs().find(|(k, _)| k == "state").unwrap().1;
            json!({"action":"finish","id":pending["id"],"code":format!("c#{state}")})
        };
        assert_eq!(begin("team").0, 403);
        set(&key.id, true);
        set(&second.id, true);
        assert_eq!(begin("new").0, 403);
        assert_eq!(
            post(
                &key.key,
                json!({"action":"begin","provider":"claude","name":"team","force":true})
            )
            .0,
            400
        );
        let pending = finish();
        assert_eq!(post(&second.key, pending.clone()).0, 409);
        set(&key.id, false);
        assert_eq!(post(&key.key, pending.clone()).0, 403);
        set(&key.id, true);
        assert_eq!(post(&key.key, pending).0, 409);
        assert_eq!(post(&key.key, finish()).0, 409);
        assert_eq!(e.stored_refresh_token("team").as_deref(), Some("r-team"));
        assert_eq!(e.live_refresh_token().as_deref(), Some("r-team"));
        wrong.assert();
        wrong.remove();
        let root = e.store.root().to_owned();
        let revoke = server
            .mock("GET", "/api/oauth/profile")
            .with_body_from_request(move |_| {
                let _lock = fsx::lock_within(&root, Duration::ZERO).unwrap().unwrap();
                file.edit(|s| {
                    for k in &mut s.keys {
                        k.relogin = false;
                    }
                    Ok(())
                })
                .unwrap();
                profile_body("company").into_bytes()
            })
            .expect(1)
            .create();
        assert_eq!(post(&key.key, finish()).0, 409);
        revoke.assert();
        revoke.remove();
        assert_eq!(e.stored_refresh_token("team").as_deref(), Some("r-team"));
        assert_eq!(e.live_refresh_token().as_deref(), Some("r-team"));
        set(&key.id, true);
        let right = server
            .mock("GET", "/api/oauth/profile")
            .with_body(profile_body("company"))
            .expect(1)
            .create();
        let pending = finish();
        assert_eq!(
            post(&key.key, pending.clone()),
            (200, json!({"renewed":true}))
        );
        assert_eq!(post(&key.key, pending).0, 409);
        assert_eq!(e.stored_refresh_token("team").as_deref(), Some("r-login"));
        assert_eq!(e.live_refresh_token().as_deref(), Some("r-login"));
        right.assert();
        token.assert();
    }

    #[test]
    fn a_sign_in_runs_in_two_calls() {
        let mut server = mockito::Server::new();
        server
            .mock("POST", "/v1/oauth/token")
            .with_body(
                json!({"access_token": "a-login", "refresh_token": "r-login", "expires_in": 28800})
                    .to_string(),
            )
            .create();
        server
            .mock("GET", "/api/oauth/profile")
            .with_body(profile_body("u-new"))
            .create();
        let e = env(&server.url());
        let opened = Arc::new(Mutex::new(Vec::new()));
        let app = app_opening(&e, &server.url(), Box::new(Recording(opened.clone())));

        let (status, begun) = call(
            &app,
            "POST",
            "/api/login",
            json!({"name": "new", "paste": true}),
        );
        assert_eq!(status, 200);
        assert_eq!(begun["needsCode"], true);
        assert_eq!(begun["opensIn"], "a private window of a test browser");
        assert!(opened.lock().unwrap().is_empty());
        let id = begun["id"].as_str().unwrap();
        let (_, r) = call(&app, "POST", "/api/login/open", json!({"id": id}));
        assert_eq!(r["opened"], true);
        assert_eq!(
            *opened.lock().unwrap(),
            [(
                begun["url"].as_str().unwrap().to_owned(),
                e.store.root().join(".browser/claude/new")
            )]
        );
        let url = reqwest::Url::parse(begun["url"].as_str().unwrap()).unwrap();
        let state = url.query_pairs().find(|(k, _)| k == "state").unwrap().1;

        let (_, r) = call(
            &app,
            "POST",
            "/api/login/finish",
            json!({"id": id, "code": format!("c#{state}")}),
        );
        assert_eq!(r["message"], "stored claude/new (u-new@example.com, pro)");
        let (status, r) = call(&app, "POST", "/api/login/finish", json!({"id": id}));
        assert_eq!(status, 400);
        assert!(r["error"].as_str().unwrap().contains("no longer open"));

        let (status, _) = call(
            &app,
            "POST",
            "/api/login",
            json!({"name": "gone", "again": true}),
        );
        assert_eq!(status, 400);
        e.stored("new", "u-new", -HOUR);
        e.sign_in(
            e.store.get("claude", "new").unwrap().unwrap().creds,
            account("u-new"),
        );
        let (status, reply) = call(
            &app,
            "POST",
            "/api/login",
            json!({"name": "new", "again": false, "force": false}),
        );
        assert_eq!(status, 400);
        assert!(reply["error"].as_str().unwrap().contains("already exists"));
        let (status, again) = call(
            &app,
            "POST",
            "/api/login",
            json!({"name": "new", "again": true, "paste": true}),
        );
        assert_eq!(status, 200);
        let url = reqwest::Url::parse(again["url"].as_str().unwrap()).unwrap();
        let state = url.query_pairs().find(|(k, _)| k == "state").unwrap().1;
        let (status, answer) = call(
            &app,
            "POST",
            "/api/login/finish",
            json!({"id": again["id"], "code": format!("c#{state}")}),
        );
        assert_eq!(status, 200, "{answer}");
        assert_eq!(e.live_refresh_token().as_deref(), Some("r-login"));
    }

    #[test]
    fn claude_calls_back_unless_pasting_is_asked_for_or_set() {
        let e = env(&OFFLINE);
        let app = app(&e, &OFFLINE);
        let begin = |body: Value| call(&app, "POST", "/api/login", body).1;

        let callback = begin(json!({"name": "a"}));
        assert_eq!(
            (&callback["needsCode"], &callback["localOnly"]),
            (&json!(false), &json!(true))
        );
        assert_eq!(callback["machine"], json!(hostname()));
        assert!(hostname().is_some_and(|h| !h.contains('\0')));
        let pasted = begin(json!({"name": "a", "paste": true}));
        assert_eq!(
            (&pasted["needsCode"], &pasted["localOnly"]),
            (&json!(true), &json!(false))
        );

        let (_, set) = call(&app, "POST", "/api/login/settings", json!({"paste": true}));
        assert_eq!(set["paste"], true);
        assert_eq!(begin(json!({"name": "a"}))["needsCode"], true);
        assert_eq!(
            begin(json!({"name": "a", "paste": false}))["needsCode"],
            false
        );
        call(&app, "POST", "/api/login/cancel", json!({"id": "x"}));
    }

    #[test]
    fn a_codex_device_sign_in_hands_the_page_its_code() {
        let mut server = mockito::Server::new();
        server
            .mock("POST", "/api/accounts/deviceauth/usercode")
            .with_body(json!({"device_auth_id": "da", "user_code": "ABCD-1234"}).to_string())
            .create();
        let e = env(&server.url());
        let providers: Vec<Box<dyn crate::proxy::Inference>> = vec![Box::new(
            crate::codex::Codex::at(e.tmp.path(), crate::codex::Api::local(&server.url()), 0),
        )];
        let app = App::new(
            Store::open(e.store.root()),
            places(&e),
            providers,
            TOKEN.into(),
            PORT,
            Box::new(Nowhere),
        );

        let (_, begun) = call(
            &app,
            "POST",
            "/api/login",
            json!({"provider": "codex", "name": "a", "paste": true}),
        );
        assert_eq!(begun["userCode"], "ABCD-1234");
        assert_eq!(begun["url"], format!("{}/codex/device", server.url()));
        assert_eq!(
            (&begun["needsCode"], &begun["localOnly"]),
            (&json!(false), &json!(false))
        );
        call(
            &app,
            "POST",
            "/api/login/cancel",
            json!({"id": begun["id"]}),
        );

        let (_, callback) = call(
            &app,
            "POST",
            "/api/login",
            json!({"provider": "codex", "name": "a"}),
        );
        assert_eq!(callback["userCode"], Value::Null);
        assert_eq!(callback["localOnly"], true);
        call(
            &app,
            "POST",
            "/api/login/cancel",
            json!({"id": callback["id"]}),
        );
    }

    #[test]
    fn the_page_reads_and_sets_where_sign_ins_open() {
        let e = env(&OFFLINE);
        let opened = Arc::new(Mutex::new(Vec::new()));
        let app = app_opening(&e, &OFFLINE, Box::new(Recording(opened)));

        let (_, now) = call(&app, "GET", "/api/login/settings", Value::Null);
        assert_eq!(
            (&now["browser"], &now["window"], &now["opensIn"]),
            (
                &Value::Null,
                &json!("private"),
                &json!("a private window of a test browser")
            )
        );
        assert!(now["browsers"].is_array());

        let (status, set) = call(
            &app,
            "POST",
            "/api/login/settings",
            json!({"browser": "firefox", "window": "profile"}),
        );
        assert_eq!(status, 200, "{set}");
        assert_eq!(set["browser"], "firefox");
        assert_eq!(
            set["opensIn"],
            "a test browser, in this login's own profile"
        );
        let saved = std::fs::read_to_string(e.tmp.path().join("config.toml")).unwrap();
        assert!(
            saved.contains("[login]") && saved.contains("window = \"profile\""),
            "{saved}"
        );

        let (status, r) = call(
            &app,
            "POST",
            "/api/login/settings",
            json!({"browser": "lynx"}),
        );
        assert_eq!(status, 400);
        assert!(r["error"].as_str().unwrap().contains("lynx"));
        let (status, _) = call(
            &app,
            "POST",
            "/api/login/settings",
            json!({"window": "tab"}),
        );
        assert_eq!(status, 400);
        let (status, _) = call(&app, "POST", "/api/login/open", json!({"id": "gone"}));
        assert_eq!(status, 400);
    }

    #[test]
    fn a_second_sign_in_for_the_same_cli_replaces_the_first() {
        let e = env(&OFFLINE);
        let app = app(&e, &OFFLINE);
        let (_, first) = call(&app, "POST", "/api/login", json!({"name": "one"}));
        let (_, second) = call(&app, "POST", "/api/login", json!({"name": "two"}));
        assert_eq!(app.pending.lock().unwrap().len(), 1);
        let (status, r) = call(
            &app,
            "POST",
            "/api/login/finish",
            json!({"id": first["id"], "code": "c#s"}),
        );
        assert_eq!(status, 400);
        assert!(r["error"].as_str().unwrap().contains("no longer open"));
        assert!(
            app.pending
                .lock()
                .unwrap()
                .contains_key(second["id"].as_str().unwrap())
        );
    }

    #[test]
    fn the_desktop_names_no_browser_without_a_display() {
        let login = config::Login::default();
        assert_eq!(
            Desktop.opens_in(&login).is_some(),
            browser::choose(None, login.window).displayed()
        );
    }

    #[test]
    fn a_cancelled_sign_in_stops_waiting() {
        use crate::codex::{Api as CodexApi, Codex};
        let e = env(&OFFLINE);
        let providers: Vec<Box<dyn crate::proxy::Inference>> = vec![Box::new(Codex::at(
            e.tmp.path(),
            CodexApi::local(&OFFLINE),
            0,
        ))];
        let app = Arc::new(App::new(
            Store::open(e.store.root()),
            places(&e),
            providers,
            TOKEN.into(),
            PORT,
            Box::new(Nowhere),
        ));
        let (_, begun) = call(
            &app,
            "POST",
            "/api/login",
            json!({"provider": "codex", "name": "x"}),
        );
        assert_eq!(begun["opensIn"], Value::Null);
        let id = begun["id"].as_str().unwrap().to_owned();
        let waiting = {
            let app = Arc::clone(&app);
            let id = id.clone();
            std::thread::spawn(move || call(&app, "POST", "/api/login/finish", json!({"id": id})))
        };
        while app.pending.lock().unwrap()[&id].login.is_some() {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        call(&app, "POST", "/api/login/cancel", json!({"id": id}));
        let (status, r) = waiting.join().unwrap();
        assert_eq!(status, 400);
        assert_eq!(r["error"], "the sign-in was cancelled");
    }

    #[test]
    fn a_key_sign_in_asks_its_fields_and_stores_the_answers() {
        let e = env(&OFFLINE);
        let providers: Vec<Box<dyn crate::proxy::Inference>> = vec![
            Box::new(crate::apikey::ApiKey::minimax().with(None, |_| None)),
            Box::new(crate::apikey::ApiKey::deepseek().with(None, |_| None)),
        ];
        let app = App::new(
            Store::open(e.store.root()),
            places(&e),
            providers,
            TOKEN.into(),
            PORT,
            Box::new(Nowhere),
        );
        let (_, begun) = call(
            &app,
            "POST",
            "/api/login",
            json!({"provider": "minimax", "name": "cn"}),
        );
        assert_eq!(begun["needsCode"], true);
        assert_eq!(
            begun["fields"],
            json!([{"name": "region", "label": "the region", "choices": ["global", "cn"]}])
        );
        let (status, _) = call(
            &app,
            "POST",
            "/api/login/finish",
            json!({"id": begun["id"], "code": "mm-1", "fields": {"region": "cn"}}),
        );
        assert_eq!(status, 200);
        assert_eq!(
            e.store.get("minimax", "cn").unwrap().unwrap().creds,
            json!({"key": "mm-1", "region": "cn"})
        );

        let (_, begun) = call(
            &app,
            "POST",
            "/api/login",
            json!({"provider": "deepseek", "name": "work"}),
        );
        assert_eq!(begun["fields"], json!([]));
        call(
            &app,
            "POST",
            "/api/login/finish",
            json!({"id": begun["id"], "code": "ds-1"}),
        );
        assert_eq!(
            e.store.get("deepseek", "work").unwrap().unwrap().creds,
            json!({"key": "ds-1"})
        );
    }

    #[test]
    fn a_sign_in_cancelled_while_it_finishes_is_not_stored() {
        use crate::codex::{Api as CodexApi, Codex};
        use crate::oauth::fake_jwt as jwt;
        let mut server = mockito::Server::new();
        server
            .mock("POST", "/api/accounts/deviceauth/usercode")
            .with_body(
                json!({"device_auth_id": "da-1", "user_code": "WXYZ", "interval": 1}).to_string(),
            )
            .create();
        server
            .mock("POST", "/api/accounts/deviceauth/token")
            .with_body(
                json!({"authorization_code": "auth-1", "code_verifier": "ver-1"}).to_string(),
            )
            .create();
        let e = env(&OFFLINE);
        let providers: Vec<Box<dyn crate::proxy::Inference>> = vec![Box::new(Codex::at(
            e.tmp.path(),
            CodexApi::local(&server.url()),
            0,
        ))];
        let app = Arc::new(App::new(
            Store::open(e.store.root()),
            places(&e),
            providers,
            TOKEN.into(),
            PORT,
            Box::new(Nowhere),
        ));
        let (_, begun) = call(
            &app,
            "POST",
            "/api/login",
            json!({"provider": "codex", "name": "x", "paste": true}),
        );
        let id = begun["id"].as_str().unwrap().to_owned();
        let exchange = {
            let app = Arc::clone(&app);
            let id = id.clone();
            server
                .mock("POST", "/oauth/token")
                .with_body_from_request(move |_| {
                    call(&app, "POST", "/api/login/cancel", json!({"id": id}));
                    let claims = "https://api.openai.com/auth";
                    json!({
                        "id_token": jwt(json!({claims: {"chatgpt_account_id": "ws-1", "chatgpt_user_id": "user-a"}})),
                        "access_token": jwt(json!({"exp": 1_900_000_000, claims: {"chatgpt_account_user_id": "a", "chatgpt_account_id": "ws-1"}})),
                        "refresh_token": "r-device",
                    })
                    .to_string()
                    .into_bytes()
                })
                .create()
        };
        let (status, r) = call(&app, "POST", "/api/login/finish", json!({"id": id}));
        exchange.assert();
        assert_eq!(status, 400, "{r}");
        assert_eq!(r["error"], "the sign-in was cancelled");
        assert!(e.store.get("codex", "x").unwrap().is_none());
    }

    #[test]
    fn the_fingerprint_moves_with_the_store_and_the_snapshot_not_with_a_read() {
        let e = env(&OFFLINE);
        e.stored("work", "u-work", HOUR);
        let work = e.store.get("claude", "work").unwrap().unwrap();
        e.sign_in(work.creds, account("u-work"));
        let app = app(&e, &OFFLINE);
        call(&app, "GET", "/api/state", Value::Null);

        let before = app.fingerprint();
        call(&app, "GET", "/api/state", Value::Null);
        assert_eq!(app.fingerprint(), before);

        call(
            &app,
            "POST",
            "/api/label",
            json!({"name": "work", "text": "Job"}),
        );
        let labelled = app.fingerprint();
        assert_ne!(labelled, before);

        std::fs::write(&places(&e).snapshot, "{}").unwrap();
        let written = app.fingerprint();
        assert_ne!(written, labelled);

        let view = places(&e)
            .snapshot
            .with_file_name("tokengauge-window-fleet.json");
        std::fs::write(view, "{}").unwrap();
        let snapshot = app.fingerprint();
        assert_ne!(
            snapshot, written,
            "a fleet sync cycle rewrites the view alone"
        );

        let backend: &dyn proxy::Backend<Provider = dyn proxy::Inference> = &app;
        backend.spent("claude", Some("signed out"));
        let logged = app.fingerprint();
        assert_ne!(logged, snapshot, "a line in the log wakes the page");
        let snapshot = logged;

        let elsewhere = e.tmp.path().join("kept-elsewhere.json");
        std::fs::write(&elsewhere, "{}").unwrap();
        std::os::unix::fs::symlink(
            &elsewhere,
            e.store.root().join("claude").join("linked.json"),
        )
        .unwrap();
        let linked = app.fingerprint();
        assert_ne!(linked, snapshot);
        std::fs::write(&elsewhere, "{\"changed\": true}").unwrap();
        assert_ne!(app.fingerprint(), linked);
    }
}
