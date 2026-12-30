pub mod login;
pub(crate) mod pin;

use std::collections::BTreeMap;
use std::io::{IsTerminal, Read, Write};
use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Context, Result, bail, ensure};
use reqwest::{Url, blocking::Client, redirect::Policy};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    Store, fsx,
    notify::{self, DAY, Stage},
    seal, store,
};

#[derive(clap::Subcommand)]
pub enum Cmd {
    /// Check a proxy and remember its key. Omit URL to use a configured API client.
    Add {
        url: Option<String>,
        #[arg(long)]
        name: Option<String>,
        /// Trust only the self-signed certificate with this SHA-256 fingerprint.
        #[arg(long)]
        fingerprint: Option<String>,
    },
    /// Forget a machine and its key.
    Remove { name: String },
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq)]
#[serde(rename_all = "camelCase")]
enum State {
    Ok,
    Expiring,
    NeedsSignIn,
    Unverified,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Login {
    provider: String,
    name: String,
    state: State,
    refresh_token_expires_at: Option<i64>,
    #[serde(default)]
    can_relogin: bool,
}

impl Login {
    fn stage(&self, now: i64) -> Option<Stage> {
        let required = matches!(self.state, State::NeedsSignIn | State::Unverified);
        Stage::for_login(required, self.refresh_token_expires_at, now)
    }

    fn action(&self, machine: &str) -> String {
        let (provider, name) = (&self.provider, &self.name);
        if self.can_relogin {
            format!("Run remuda login --on {machine} -p {provider} -- {name}")
        } else {
            format!("On {machine}, run remuda login -p {provider} -- {name}")
        }
    }
}

#[derive(Deserialize)]
struct Report {
    logins: Vec<Login>,
}

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum Key {
    Standard(String),
    Pinned { secret: String, fingerprint: String },
}

impl Key {
    fn secret(&self) -> &str {
        match self {
            Self::Standard(key) | Self::Pinned { secret: key, .. } => key,
        }
    }

    fn fingerprint(&self) -> Option<&str> {
        match self {
            Self::Standard(_) => None,
            Self::Pinned { fingerprint, .. } => Some(fingerprint),
        }
    }

    fn client(&self, base: &str, wait: u64) -> Result<Client> {
        let mut builder = Client::builder()
            .redirect(Policy::none())
            .timeout(Duration::from_secs(wait));
        if let Some(fingerprint) = self.fingerprint() {
            ensure!(base.starts_with("https://"), "a fingerprint requires HTTPS");
            builder = builder.tls_backend_preconfigured(pin::config(fingerprint)?);
        }
        Ok(builder.build()?)
    }

    fn connection_error(&self) -> anyhow::Error {
        if self.fingerprint().is_some() {
            anyhow::anyhow!(
                "cannot reach the proxy or verify its pinned certificate. Check the URL, expiry and SHA-256 fingerprint on the server before pairing again"
            )
        } else {
            anyhow::anyhow!("cannot reach the proxy or verify its certificate")
        }
    }
}

#[derive(Serialize, Deserialize)]
struct Machine {
    origin: String,
    key: Key,
    updated: i64,
    logins: Vec<Login>,
    problem: Option<String>,
    delivered: BTreeMap<String, Stage>,
    offline: bool,
}

type Machines = BTreeMap<String, Machine>;

fn path(store: &Store) -> PathBuf {
    store.root().join(".watch.json")
}

fn load(store: &Store) -> Result<Machines> {
    let Some(value) = fsx::read_json(&path(store))? else {
        return Ok(Machines::new());
    };
    let machines: Machines =
        serde_json::from_value(value).map_err(|_| anyhow::anyhow!("cannot read watch settings"))?;
    for (name, machine) in &machines {
        valid_name(name)?;
        ensure!(
            origin(&machine.origin)? == machine.origin,
            "invalid watch origin"
        );
    }
    Ok(machines)
}

fn save(store: &Store, machines: &Machines) -> Result<()> {
    fsx::write_json(&path(store), &serde_json::to_value(machines)?)
}

pub(crate) fn valid_name(name: &str) -> Result<()> {
    ensure!(
        name.len() <= 128 && !name.starts_with('-') && store::validate_name(name).is_ok(),
        "invalid machine name"
    );
    Ok(())
}

pub(crate) fn origin(input: &str) -> Result<String> {
    let url = Url::parse(input).context("invalid proxy URL")?;
    let local = url
        .host_str()
        .and_then(|host| {
            host.trim_matches(['[', ']'])
                .parse::<std::net::IpAddr>()
                .ok()
        })
        .is_some_and(|ip| ip.is_loopback());
    ensure!(
        url.scheme() == "https" || (local && url.scheme() == "http"),
        "use HTTPS for a remote proxy"
    );
    ensure!(
        url.username().is_empty()
            && url.password().is_none()
            && url.fragment().is_none()
            && url.query().is_none()
            && matches!(url.path(), "/" | "/v1" | "/v1/"),
        "use a proxy origin without credentials or a path"
    );
    Ok(url.origin().ascii_serialization())
}

fn default_name(base: &str) -> Result<String> {
    let url = Url::parse(base)?;
    let host = url.host_str().context("missing proxy host")?;
    if let Some(ip) = host.strip_prefix('[').and_then(|h| h.strip_suffix(']')) {
        return Ok(format!("ipv6-{}", ip.replace(':', "-")));
    }
    Ok(host.to_owned())
}

fn ask_key() -> Result<String> {
    let stdin = std::io::stdin();
    if stdin.is_terminal() {
        return seal::read_hidden("Proxy key: ");
    }
    let mut line = String::new();
    std::io::BufRead::read_line(&mut stdin.lock().take(4096), &mut line)?;
    Ok(line.trim_end_matches(['\n', '\r']).to_owned())
}

fn configured() -> Result<(String, String)> {
    for client in ["ANTHROPIC", "OPENAI"] {
        let (Ok(url), Ok(key)) = (
            std::env::var(format!("{client}_BASE_URL")),
            std::env::var(format!("{client}_API_KEY")),
        ) else {
            continue;
        };
        if !key.starts_with("rmd-") {
            continue;
        }
        let base = origin(&url)?;
        eprint!("Use {client}_API_KEY for {base}? [y/N] ");
        let mut answer = String::new();
        std::io::stdin().read_line(&mut answer)?;
        if matches!(answer.trim(), "y" | "Y" | "yes") {
            return Ok((base, key));
        }
    }
    bail!("supply the proxy URL to remuda watch add")
}

fn fetch(base: &str, access: &Key) -> Result<Vec<Login>> {
    let key = access.secret();
    ensure!(
        key.starts_with("rmd-") && key.len() <= 4096 && key.bytes().all(|c| c.is_ascii_graphic()),
        "expected a Remuda proxy key"
    );
    let response = access
        .client(base, 8)?
        .get(format!("{base}/remuda/v1/logins"))
        .bearer_auth(key)
        .send()
        .map_err(|_| access.connection_error())?;
    match response.status().as_u16() {
        200 => {}
        401 | 403 => bail!("proxy refused this key"),
        404 => bail!("proxy does not support sign-in status"),
        code => bail!("proxy returned HTTP {code}"),
    }
    let mut body = Vec::new();
    response.take(1_048_577).read_to_end(&mut body)?;
    ensure!(body.len() <= 1_048_576, "proxy response too large");
    let report: Report = serde_json::from_slice(&body)
        .map_err(|_| anyhow::anyhow!("invalid login status response"))?;
    for login in &report.logins {
        ensure!(
            store::validate_name(&login.name).is_ok()
                && store::validate_name(&login.provider).is_ok(),
            "invalid login name in response"
        );
    }
    Ok(report.logins)
}

impl Machine {
    fn registration(&self) -> String {
        inferfolio::credentials::digest(json!([self.origin, self.key]).to_string().as_bytes())
    }

    fn check(&mut self, now: i64) {
        match fetch(&self.origin, &self.key) {
            Ok(logins) => {
                let due: BTreeMap<_, _> = logins
                    .iter()
                    .filter_map(|row| {
                        Some((format!("{}/{}", row.provider, row.name), row.stage(now)?))
                    })
                    .collect();
                self.delivered
                    .retain(|login, last| due.get(login) == Some(last));
                self.updated = now;
                self.logins = logins;
                self.problem = None;
                self.offline = false;
            }
            Err(error) => {
                self.problem = Some(error.to_string());
                self.logins.clear();
            }
        }
    }

    fn remind(&mut self, name: &str, now: i64, show: impl Fn(&str, &str) -> bool) {
        if let Some(error) = &self.problem {
            if !self.offline && now.saturating_sub(self.updated) >= DAY {
                self.offline = show(
                    &format!("Remuda · {name} has not reported for a day"),
                    error,
                );
            }
            return;
        }
        for row in &self.logins {
            let Some(stage) = row.stage(now) else {
                continue;
            };
            let login = format!("{}/{}", row.provider, row.name);
            if self.delivered.get(&login) == Some(&stage) {
                continue;
            }
            if !show(
                &format!("Remuda · {name} · {login} {}", stage.reason()),
                &row.action(name),
            ) {
                break;
            }
            self.delivered.insert(login, stage);
        }
    }

    fn summary(&self, name: &str) -> Value {
        json!({
            "name": name, "registration": self.registration(), "origin": self.origin,
            "fingerprint": self.key.fingerprint(), "updated": self.updated,
            "problem": self.problem, "logins": self.logins,
        })
    }
}

pub fn summaries(store: &Store) -> Result<Value> {
    Ok(load(store)?
        .iter()
        .map(|(name, m)| m.summary(name))
        .collect())
}

pub fn add(
    store: &Store,
    url: &str,
    name: Option<&str>,
    secret: String,
    fingerprint: Option<&str>,
) -> Result<String> {
    let base = origin(url)?;
    let name = match name {
        Some(n) => n.to_string(),
        None => default_name(&base)?,
    };
    valid_name(&name)?;
    let key = match fingerprint {
        Some(pin) => Key::Pinned {
            secret,
            fingerprint: pin.to_ascii_lowercase(),
        },
        None => Key::Standard(secret),
    };
    let logins = fetch(&base, &key)?;
    let _lock = fsx::lock_file(&store.root().join(".watch.lock"))?;
    let mut machines = load(store)?;
    ensure!(
        !machines.contains_key(&name),
        "already watching {name}, choose another name or remove it first"
    );
    machines.insert(
        name.clone(),
        Machine {
            origin: base,
            key,
            updated: fsx::now_ms(),
            logins,
            problem: None,
            delivered: BTreeMap::new(),
            offline: false,
        },
    );
    save(store, &machines)?;
    Ok(name)
}

pub fn remove(store: &Store, name: &str, registration: Option<&str>) -> Result<()> {
    let _lock = fsx::lock_file(&store.root().join(".watch.lock"))?;
    let mut machines = load(store)?;
    let machine = machines.remove(name).context("unknown machine")?;
    if let Some(expected) = registration {
        ensure!(
            machine.registration() == expected,
            "the watched machine changed, reload Status"
        );
    }
    save(store, &machines)
}

pub fn run(
    store: &Store,
    command: Option<&Cmd>,
    scheduled: bool,
    out: &mut dyn Write,
) -> Result<()> {
    if command.is_none() && !path(store).try_exists()? {
        return Ok(());
    }
    if let Some(Cmd::Add {
        url,
        name,
        fingerprint,
    }) = command
    {
        let mut pin = fingerprint.as_deref();
        let (base, key) = match url {
            Some(url) => {
                let address = if let Some((base, digest)) = url.split_once("#sha256=") {
                    ensure!(pin.is_none(), "supply the fingerprint only once");
                    pin = Some(digest);
                    base
                } else {
                    url
                };
                (origin(address)?, ask_key()?)
            }
            None => configured()?,
        };
        let name = add(store, &base, name.as_deref(), key, pin)?;
        writeln!(out, "Watching {name}")?;
        return Ok(());
    }
    if let Some(Cmd::Remove { name }) = command {
        return remove(store, name, None);
    }
    let _lock = fsx::lock_file(&store.root().join(".watch.lock"))?;
    let mut machines = load(store)?;
    let mut failed = false;
    for (name, machine) in &mut machines {
        let now = fsx::now_ms();
        machine.check(now);
        if scheduled {
            machine.remind(name, now, notify::desktop);
            continue;
        }
        writeln!(out, "{name}  {}", machine.origin)?;
        if let Some(problem) = &machine.problem {
            writeln!(out, "  {problem}")?;
            failed = true;
        }
        for row in &machine.logins {
            let state = match row.state {
                State::Ok => "ok",
                State::Unverified => "unverified",
                State::Expiring => "expiring",
                State::NeedsSignIn => "needs sign-in",
            };
            let until = row
                .refresh_token_expires_at
                .map(|t| format!("  {}", fsx::rfc3339(t)))
                .unwrap_or_default();
            writeln!(out, "  {}/{}  {state}{until}", row.provider, row.name)?;
        }
    }
    if !machines.is_empty() {
        save(store, &machines)?;
    }
    ensure!(!failed, "one or more watched machines did not answer");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[test]
    fn watch_only_accepts_https_or_numeric_loopback_and_never_redirects() {
        for bad in [
            "http://proxy.example",
            "https://user@proxy.example",
            "https://proxy.example/secret",
            "https://proxy.example?q=1",
            "https://proxy.example/#secret",
        ] {
            assert!(origin(bad).is_err());
        }
        assert_eq!(
            origin("https://proxy.example/v1/").unwrap(),
            "https://proxy.example"
        );
        assert_eq!(origin("http://[::1]:8317").unwrap(), "http://[::1]:8317");
        for host in ["http://[::1]:8317", "https://[2001:db8::1]"] {
            valid_name(&default_name(&origin(host).unwrap()).unwrap()).unwrap();
        }
        assert_eq!(
            default_name("https://server.example").unwrap(),
            "server.example"
        );
        let mut server = mockito::Server::new();
        let followed = server.mock("GET", "/other").expect(0).create();
        let redirect = server
            .mock("GET", "/remuda/v1/logins")
            .with_status(302)
            .with_header("Location", "/other")
            .create();
        let error = fetch(&server.url(), &Key::Standard("rmd-test".into()))
            .err()
            .unwrap()
            .to_string();
        assert_eq!(error, "proxy returned HTTP 302");
        redirect.assert();
        followed.assert();
    }

    #[test]
    fn watch_uses_the_current_permission_after_a_manual_recovery() {
        let now = fsx::now_ms();
        let mut server = mockito::Server::new();
        let mut machine: Machine = serde_json::from_value(json!({
            "origin":server.url(), "key":"rmd-test", "updated":now,
            "logins":[{"provider":"claude","name":"work","state":"needsSignIn"}],
            "delivered":{}, "offline":false
        }))
        .unwrap();
        machine.remind("box", now, |_, body| {
            assert_eq!(body, "On box, run remuda login -p claude -- work");
            true
        });
        assert_eq!(machine.delivered.len(), 1);
        let incomplete = server
            .mock("GET", "/remuda/v1/logins")
            .with_status(503)
            .create();
        machine.check(now + 1);
        incomplete.assert();
        assert_eq!(machine.updated, now);
        assert!(machine.problem.is_some());
        assert_eq!(machine.delivered.len(), 1);
        incomplete.remove();
        let healthy = server.mock("GET", "/remuda/v1/logins")
            .with_body(json!({"logins":[{"provider":"claude","name":"work","state":"ok","canRelogin":true}]}).to_string())
            .expect(1).create();
        machine.check(now + 1);
        healthy.assert();
        assert!(machine.delivered.is_empty());
        machine.logins[0].state = State::NeedsSignIn;
        machine.remind("box", now + 2, |_, body| {
            assert_eq!(body, "Run remuda login --on box -p claude -- work");
            true
        });
        assert_eq!(machine.delivered.len(), 1);
    }

    #[test]
    fn watch_notifies_once_per_stage_and_once_per_outage() {
        let now = fsx::now_ms();
        let mut machine = Machine {
            origin: "https://server.example".into(),
            key: Key::Standard("rmd-secret".into()),
            updated: now,
            logins: vec![Login {
                provider: "claude".into(),
                name: "work".into(),
                state: State::Expiring,
                can_relogin: false,
                refresh_token_expires_at: Some(now + 4 * DAY),
            }],
            problem: None,
            delivered: BTreeMap::new(),
            offline: false,
        };
        let alerts = RefCell::new(Vec::new());
        let send = |title: &str, body: &str| {
            assert!(!body.contains("secret"));
            alerts.borrow_mut().push(title.to_string());
            true
        };
        machine.remind("box", now, send);
        machine.remind("box", now, send);
        machine.remind("box", now + DAY, send);
        machine.problem = Some("unreachable".into());
        machine.updated = now + DAY;
        machine.remind("box", now + 2 * DAY - 1, send);
        assert_eq!(alerts.borrow().len(), 2);
        machine.remind("box", now + 2 * DAY, |_, _| false);
        machine.remind("box", now + 2 * DAY, send);
        machine.remind("box", now + 3 * DAY, send);
        assert_eq!(alerts.borrow().len(), 3);
        assert!(alerts.borrow()[2].contains("box has not reported"));
        assert!(!machine.summary("box").to_string().contains("secret"));
    }
}
