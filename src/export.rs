use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::config;
use crate::ops::{self, LiveState};
use crate::provider::Provider;
use crate::store::{Entry, Store};

pub const FORMAT: u32 = 1;

/// Another machine's logins and settings, as `remuda export` sends them.
/// Holds keys and tokens, so it has no `Debug` that could reach a log.
#[derive(Serialize, Deserialize, Default)]
pub struct Bundle {
    pub remuda_export: u32,
    /// Logins whose files go across as they are: API keys, Cursor's, and the
    /// ones `--move` takes off this machine.
    #[serde(default)]
    pub carried: Vec<Carried>,
    /// Logins whose refresh is single use, signed in again over there.
    #[serde(default)]
    pub sign_in: Vec<ToSignIn>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config: Option<String>,
    /// The proxy's settings, without the keys its clients send.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy: Option<Value>,
    /// What `tokengauge --sync-export` printed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fleet: Option<Value>,
}

#[derive(Serialize, Deserialize)]
pub struct Carried {
    pub provider: String,
    pub name: String,
    pub creds: String,
    pub meta: Value,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct ToSignIn {
    pub provider: String,
    pub name: String,
    pub account_id: String,
    pub email: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

impl ToSignIn {
    pub fn qualified(&self) -> String {
        format!("{}/{}", self.provider, self.name)
    }
}

/// `moved` are logins whose tokens go across and leave this store once the
/// bundle is sent; the one a CLI is using is refused.
pub fn build(
    store: &Store,
    providers: &[&dyn Provider],
    config_path: &Path,
    proxy_path: &Path,
    moved: &[(&dyn Provider, String)],
    fleet: Option<Value>,
) -> Result<Bundle> {
    let mut bundle = Bundle {
        remuda_export: FORMAT,
        fleet,
        ..Bundle::default()
    };
    for p in providers {
        let live = ops::sync_live(store, *p)?;
        let entries = store.list(p.id())?;
        for (_, name) in moved.iter().filter(|(m, _)| m.id() == p.id()) {
            if !entries.iter().any(|e| &e.name == name) {
                bail!("there is no {}/{name} to move", p.id());
            }
            if matches!(&live, LiveState::Stored { name: active, .. } if active == name) {
                bail!(
                    "{}/{name} is the login {} uses; switch it to another or sign it out before moving it",
                    p.id(),
                    p.name()
                );
            }
            if crate::session::in_use(store, p.id(), name) {
                bail!(
                    "{}/{name} is in a `remuda run` session; end it first",
                    p.id()
                );
            }
        }
        for entry in entries {
            let moving = moved
                .iter()
                .any(|(m, name)| m.id() == p.id() && *name == entry.name);
            if moving || p.portable() {
                let (creds, meta) = store
                    .files(p.id(), &entry.name)?
                    .with_context(|| format!("{} vanished", entry.qualified()))?;
                bundle.carried.push(Carried {
                    provider: p.id().to_owned(),
                    name: entry.name,
                    creds,
                    meta,
                });
            } else {
                bundle.sign_in.push(to_sign_in(&entry));
            }
        }
    }
    bundle.config = config::read(config_path)?;
    let proxy = crate::proxy::settings::File::at(proxy_path.to_owned()).read()?;
    if proxy != crate::proxy::settings::Settings::default() {
        let mut proxy = proxy;
        if proxy.https.take().is_some() {
            proxy.lan = false;
        }
        proxy.public_url = None;
        let mut proxy = serde_json::to_value(proxy)?;
        proxy["keys"] = Value::Array(Vec::new());
        bundle.proxy = Some(proxy);
    }
    Ok(bundle)
}

/// Takes the moved logins off this store once the bundle has gone, setting
/// their tokens aside first in case the other side cannot restore them. One
/// whose tokens changed after the bundle read them stays, since the copy sent
/// may already be spent.
pub fn drop_moved(
    store: &Store,
    config: &Path,
    bundle: &Bundle,
    moved: &[(&dyn Provider, String)],
    out: &mut dyn Write,
) -> Result<()> {
    let _lock = store.lock()?;
    for (p, name) in moved {
        let at = format!("{}/{name}", p.id());
        let sent = bundle
            .carried
            .iter()
            .find(|c| c.provider == p.id() && c.name == *name)
            .map(|c| c.creds.as_str());
        let dropped = ops::sync_live(store, *p).and_then(|state| {
            let now = store.files(p.id(), name)?;
            if now.as_ref().map(|(creds, _)| creds.as_str()) != sent {
                return Ok(None);
            }
            let entry = store
                .get(p.id(), name)?
                .with_context(|| format!("{at} vanished"))?;
            remuda_core::capture::refuse_in_use(store, *p, name)?;
            let kept = store.set_aside(p.id(), &entry.meta.account_id, &entry.creds)?;
            crate::commands::remove(store, config, *p, &state, name, out)?;
            Ok(Some(kept))
        });
        match dropped {
            Ok(Some(kept)) => writeln!(
                out,
                "  its tokens are set aside in {} until {at} works over there",
                kept.display()
            )?,
            Ok(None) => writeln!(
                out,
                "warning: kept {at}: its tokens changed here after the bundle read them, so the copy sent may be spent; export it again, or sign it in again over there"
            )?,
            Err(e) => writeln!(
                out,
                "warning: {at} went across but is still here ({e:#}); remove it before either machine refreshes it"
            )?,
        }
    }
    Ok(())
}

fn to_sign_in(entry: &Entry) -> ToSignIn {
    ToSignIn {
        provider: entry.provider.clone(),
        name: entry.name.clone(),
        account_id: entry.meta.account_id.clone(),
        email: entry.meta.email.clone(),
        label: entry.meta.label.clone(),
    }
}

/// What `tokengauge --sync-export` prints, or why there is none.
pub fn fleet(tokengauge: Option<&Path>, s3_keys: bool) -> std::result::Result<Value, String> {
    let program = tokengauge.ok_or("TokenGauge is not installed")?;
    let output = Command::new(program)
        .arg("--sync-export")
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("could not run {}: {e}", program.display()))?;
    if !output.status.success() {
        let said = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "TokenGauge printed no fleet ({})",
            said.lines().last().unwrap_or("no reason given").trim()
        ));
    }
    let mut fleet: Value = serde_json::from_slice(&output.stdout)
        .map_err(|_| "TokenGauge's --sync-export printed no fleet bundle".to_owned())?;
    if !s3_keys && let Some(fleet) = fleet.as_object_mut() {
        fleet.remove("s3_credentials");
    }
    Ok(fleet)
}

/// What a bundle carries, in a line, without a secret in it.
pub fn describe(bundle: &Bundle) -> String {
    let mut parts = vec![
        format!("{} login(s) as they are", bundle.carried.len()),
        format!("{} to sign in again", bundle.sign_in.len()),
    ];
    if bundle.config.is_some() {
        parts.push("config.toml".into());
    }
    if bundle.proxy.is_some() {
        parts.push("the proxy's settings".into());
    }
    if let Some(fleet) = &bundle.fleet {
        parts.push(if fleet.get("s3_credentials").is_some() {
            "the TokenGauge fleet with its S3 keys".into()
        } else {
            "the TokenGauge fleet".into()
        });
    }
    format!("It carries {}.", parts.join(", "))
}

/// Refuses a file already there rather than replacing what might be another
/// export.
pub fn write_new_private(path: &Path, bytes: &[u8]) -> Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
        .with_context(|| format!("could not create {}", path.display()))?;
    file.write_all(bytes)?;
    Ok(())
}

/// Whether `bytes` are a bundle as it travels over a wormhole, rather than
/// one sealed into a file.
pub fn unsealed(bytes: &[u8]) -> bool {
    bytes.trim_ascii_start().starts_with(b"{")
}

/// Keeps a received bundle that could not be restored, since for the logins
/// moved here it may be the only copy left.
pub fn keep_received(store: &Store, bytes: &[u8]) -> Result<PathBuf> {
    crate::fsx::create_private_dir(store.root())
        .with_context(|| format!("could not create {}", store.root().display()))?;
    let path = store
        .root()
        .join(format!(".received-{}.json", crate::fsx::now_ms()));
    write_new_private(&path, bytes)?;
    Ok(path)
}

/// Whether `file` is one [`keep_received`] wrote, which a restore that
/// succeeds removes.
pub fn was_kept(store: &Store, file: &Path) -> bool {
    file.parent()
        .and_then(|dir| dir.canonicalize().ok())
        .is_some_and(|dir| store.root().canonicalize().is_ok_and(|root| root == dir))
        && file
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with(".received-") && n.ends_with(".json"))
}

pub fn parse(bytes: &[u8]) -> Result<Bundle> {
    let bundle: Bundle =
        serde_json::from_slice(bytes).context("this is not something `remuda export` sent")?;
    if bundle.remuda_export != FORMAT {
        bail!(
            "this was exported in format {}, and this remuda reads format {FORMAT}; update the older side",
            bundle.remuda_export
        );
    }
    Ok(bundle)
}

/// Where restore leaves things, for the sign-ins that follow.
#[derive(Default)]
pub struct Restored {
    pub sign_in: Vec<ToSignIn>,
    pub lost: Vec<String>,
}

pub struct Places<'a> {
    pub config: &'a Path,
    pub proxy: &'a Path,
    pub tokengauge: Option<&'a Path>,
}

/// Writes what the bundle carries that this machine lacks, and returns the
/// logins left to sign in. What is already here is kept unless `force`.
pub fn restore(
    store: &Store,
    providers: &[&dyn Provider],
    places: &Places,
    bundle: Bundle,
    force: bool,
    out: &mut dyn Write,
) -> Result<Restored> {
    let known = |id: &str| providers.iter().find(|p| p.id() == id).copied();
    let mut lost = Vec::new();
    {
        let _lock = store.lock()?;
        let mut lives: BTreeMap<&str, std::result::Result<LiveState, String>> = BTreeMap::new();
        for carried in &bundle.carried {
            let at = format!("{}/{}", carried.provider, carried.name);
            let Some(p) = known(&carried.provider) else {
                writeln!(
                    out,
                    "skipped {at}: this remuda does not know {}",
                    carried.provider
                )?;
                continue;
            };
            if force {
                lives
                    .entry(p.id())
                    .or_insert_with(|| ops::sync_live(store, p).map_err(|e| format!("{e:#}")));
            }
            let (here, old) = match store
                .files(p.id(), &carried.name)
                .and_then(|files| store.get(p.id(), &carried.name).map(|old| (files, old)))
            {
                Ok(read) => read,
                Err(e) => {
                    writeln!(out, "kept {at}: the one stored here cannot be read: {e:#}")?;
                    set_aside_carried(store, p, carried, &mut lost, out)?;
                    continue;
                }
            };
            if !force && let Some((creds, _)) = &here {
                writeln!(out, "kept {at}, already stored here (--force replaces it)")?;
                if *creds != carried.creds {
                    set_aside_carried(store, p, carried, &mut lost, out)?;
                }
                continue;
            }
            if let Some((creds, _)) = &here
                && let Some(live) = lives.get(p.id())
                && let Some(why) = refuse_replacing(store, p, &carried.name, live)
            {
                writeln!(out, "kept {at}: {why}")?;
                if *creds != carried.creds {
                    set_aside_carried(store, p, carried, &mut lost, out)?;
                }
                continue;
            }
            let account = carried.meta.get("accountId").and_then(Value::as_str);
            let stored = match store.list(p.id()) {
                Ok(stored) => stored,
                Err(e) => {
                    writeln!(
                        out,
                        "skipped {at}: the logins stored here cannot be listed: {e:#}"
                    )?;
                    set_aside_carried(store, p, carried, &mut lost, out)?;
                    continue;
                }
            };
            if let Some(other) = stored
                .into_iter()
                .find(|e| Some(e.meta.account_id.as_str()) == account && e.name != carried.name)
            {
                writeln!(
                    out,
                    "skipped {at}: its account is stored here as {}",
                    other.qualified()
                )?;
                if store
                    .files(p.id(), &other.name)
                    .ok()
                    .flatten()
                    .is_none_or(|(creds, _)| creds != carried.creds)
                {
                    set_aside_carried(store, p, carried, &mut lost, out)?;
                }
                continue;
            }
            if let Some(old) = old
                && here.is_some_and(|(creds, _)| creds != carried.creds)
            {
                match store.set_aside(p.id(), &old.meta.account_id, &old.creds) {
                    Ok(kept) => writeln!(
                        out,
                        "set the tokens {at} held here aside in {}",
                        kept.display()
                    )?,
                    Err(e) => {
                        writeln!(
                            out,
                            "kept {at}: what it holds here could not be set aside: {e:#}"
                        )?;
                        set_aside_carried(store, p, carried, &mut lost, out)?;
                        continue;
                    }
                }
            }
            match store.put_files(p.id(), &carried.name, &carried.creds, &carried.meta) {
                Ok(()) => writeln!(out, "stored {at}")?,
                Err(e) => {
                    writeln!(out, "could not store {at}: {e:#}")?;
                    set_aside_carried(store, p, carried, &mut lost, out)?;
                }
            }
        }
    }

    let mut names: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut listed = Ok(());
    for p in providers {
        match store.list(p.id()) {
            Ok(stored) => names
                .entry(p.id().to_owned())
                .or_default()
                .extend(stored.into_iter().map(|e| e.name)),
            Err(e) => listed = Err(e.context("the logins stored here cannot be listed")),
        }
    }
    for login in &bundle.sign_in {
        names
            .entry(login.provider.clone())
            .or_default()
            .push(login.name.clone());
    }
    if let Some(text) = &bundle.config
        && let Err(e) =
            listed.and_then(|()| restore_config(places.config, text, &names, providers, force, out))
    {
        writeln!(out, "kept config.toml as it is here: {e:#}")?;
    }
    if let Some(proxy) = &bundle.proxy
        && let Err(e) = restore_proxy(store, places.proxy, proxy, force, out)
    {
        writeln!(out, "kept the proxy's settings here: {e:#}")?;
    }
    if let Some(fleet) = &bundle.fleet {
        join_fleet(places.tokengauge, fleet, force, out)?;
    }

    let mut left = Vec::new();
    for login in bundle.sign_in {
        let Some(p) = known(&login.provider) else {
            writeln!(
                out,
                "skipped {}: this remuda does not know {}",
                login.qualified(),
                login.provider
            )?;
            continue;
        };
        match store.get(p.id(), &login.name) {
            Ok(None) => {}
            Ok(Some(_)) => continue,
            Err(e) => {
                writeln!(
                    out,
                    "skipped {}: the one stored here cannot be read: {e:#}",
                    login.qualified()
                )?;
                continue;
            }
        }
        let stored = match store.list(p.id()) {
            Ok(stored) => stored,
            Err(e) => {
                writeln!(
                    out,
                    "skipped {}: the logins stored here cannot be listed: {e:#}",
                    login.qualified()
                )?;
                continue;
            }
        };
        if let Some(other) = stored
            .into_iter()
            .find(|e| e.meta.account_id == login.account_id)
        {
            writeln!(
                out,
                "skipped {}: its account is stored here as {}",
                login.qualified(),
                other.qualified()
            )?;
            continue;
        }
        left.push(login);
    }
    Ok(Restored {
        sign_in: left,
        lost,
    })
}

/// Why `--force` may not replace the stored `name`: the checks a switch and a
/// remove make, since the CLI or a `remuda run` session may be spending it.
fn refuse_replacing(
    store: &Store,
    p: &dyn Provider,
    name: &str,
    live: &std::result::Result<LiveState, String>,
) -> Option<String> {
    match live {
        Err(e) => Some(format!("{} could not be read back first: {e}", p.name())),
        Ok(LiveState::Unreadable { error }) => {
            Some(format!("which login {} uses is unknown: {error}", p.name()))
        }
        Ok(live) if live.active_name() == Some(name) => Some(format!(
            "it is the login {} uses here; switch it to another first",
            p.name()
        )),
        Ok(_) if crate::session::in_use(store, p.id(), name) => {
            Some("it is in a `remuda run` session here; end it first".to_owned())
        }
        Ok(_) => None,
    }
}

/// Keeps the tokens of a carried login that is not stored, when its provider
/// renews them: they may be the only copy, the sender's having been moved.
fn set_aside_carried(
    store: &Store,
    p: &dyn Provider,
    carried: &Carried,
    lost: &mut Vec<String>,
    out: &mut dyn Write,
) -> Result<()> {
    if !p.renews() {
        return Ok(());
    }
    let creds = serde_json::from_str(&carried.creds)
        .unwrap_or_else(|_| Value::String(carried.creds.clone()));
    let account = carried
        .meta
        .get("accountId")
        .and_then(Value::as_str)
        .unwrap_or(&carried.name);
    match store.set_aside(p.id(), account, &creds) {
        Ok(kept) => writeln!(
            out,
            "  the tokens it carried are set aside in {}",
            kept.display()
        )?,
        Err(e) => {
            writeln!(out, "  the tokens it carried cannot be set aside: {e:#}")?;
            lost.push(format!("{}/{}", carried.provider, carried.name));
        }
    }
    Ok(())
}

fn restore_config(
    path: &Path,
    text: &str,
    names: &BTreeMap<String, Vec<String>>,
    providers: &[&dyn Provider],
    force: bool,
    out: &mut dyn Write,
) -> Result<()> {
    if !force && config::read(path)?.is_some() {
        writeln!(out, "kept config.toml here (--force replaces it)")?;
        return Ok(());
    }
    let parsed = config::parse(path, text)?;
    let problems = parsed.check(&|id| {
        providers
            .iter()
            .any(|p| p.id() == id)
            .then(|| names.get(id).cloned().unwrap_or_default())
    });
    if !problems.is_empty() {
        writeln!(
            out,
            "kept config.toml as it is here, since the one sent has problems:"
        )?;
        for problem in problems {
            writeln!(out, "  {problem}")?;
        }
        return Ok(());
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    crate::fsx::write_private(path, text)?;
    writeln!(out, "wrote {}", path.display())?;
    Ok(())
}

fn restore_proxy(
    store: &Store,
    path: &Path,
    proxy: &Value,
    force: bool,
    out: &mut dyn Write,
) -> Result<()> {
    // Serialize the entire read/modify/write with key creation and revocation.
    let _lock = store.lock()?;
    if force || !path.exists() {
        let mut settings: crate::proxy::settings::Settings =
            serde_json::from_value(proxy.clone()).context("the ones sent are malformed")?;
        let file = crate::proxy::settings::File::at(path.to_owned());
        let here = file.read().context("they cannot be read")?;
        settings.keys = here.keys;
        settings.https = here.https;
        settings.public_url = here.public_url;
        file.write(&settings)?;
        if settings.keys.is_empty() {
            writeln!(out, "set the proxy up as it was, with no client keys yet")?;
        } else {
            writeln!(
                out,
                "set the proxy up as it was, keeping its client keys here"
            )?;
        }
    } else {
        writeln!(
            out,
            "kept the proxy's settings here (--force replaces them)"
        )?;
    }
    Ok(())
}

fn join_fleet(
    tokengauge: Option<&Path>,
    fleet: &Value,
    force: bool,
    out: &mut dyn Write,
) -> Result<()> {
    let Some(program) = tokengauge else {
        writeln!(
            out,
            "the TokenGauge fleet was sent, but TokenGauge is not installed here; install it and export again"
        )?;
        return Ok(());
    };
    let mut join = Command::new(program);
    join.args(["--sync-join", "-"]);
    if force {
        join.arg("--sync-force");
    }
    let mut child = match join.stdin(Stdio::piped()).spawn() {
        Ok(child) => child,
        Err(e) => {
            writeln!(
                out,
                "TokenGauge did not join the fleet (could not run {}: {e}); the rest is restored",
                program.display()
            )?;
            return Ok(());
        }
    };
    let handed = child
        .stdin
        .take()
        .context("no stdin to hand TokenGauge the fleet on")?
        .write_all(serde_json::to_string(fleet)?.as_bytes());
    if !child.wait().is_ok_and(|s| s.success()) || handed.is_err() {
        writeln!(
            out,
            "TokenGauge did not join the fleet; the rest is restored"
        )?;
        return Ok(());
    }
    let tested = Command::new(program).arg("--sync-test").status();
    if !tested.is_ok_and(|s| s.success()) {
        writeln!(
            out,
            "TokenGauge joined the fleet, but its round trip failed"
        )?;
    }
    Ok(())
}

/// A wormhole client remuda hands the bundle to rather than carrying its own.
pub enum Via {
    Wyrm(PathBuf),
    Wormhole(PathBuf),
}

impl Via {
    pub fn find(search: &std::ffi::OsStr) -> Option<Via> {
        crate::doctor::which("wyrm", search)
            .map(Via::Wyrm)
            .or_else(|| crate::doctor::which("wormhole", search).map(Via::Wormhole))
    }

    pub fn name(&self) -> &'static str {
        match self {
            Via::Wyrm(_) => "wyrmyon",
            Via::Wormhole(_) => "magic-wormhole",
        }
    }

    fn program(&self) -> &Path {
        match self {
            Via::Wyrm(p) | Via::Wormhole(p) => p,
        }
    }

    /// Prints the code on the terminal and waits for the other side.
    pub fn send(&self, file: &Path) -> Result<()> {
        let status = Command::new(self.program())
            .args(["send", "--hide-progress"])
            .arg(file)
            .status()
            .with_context(|| format!("could not run {}", self.program().display()))?;
        if !status.success() {
            bail!("{} did not send it", self.name());
        }
        Ok(())
    }

    /// Asks for the code on the terminal itself, so it never lands on a
    /// command line.
    pub fn receive(&self, into: &Path) -> Result<()> {
        let status = Command::new(self.program())
            .args(["receive", "--accept-file", "--hide-progress", "-o"])
            .arg(into)
            .status()
            .with_context(|| format!("could not run {}", self.program().display()))?;
        if !status.success() || !into.exists() {
            bail!("{} received nothing", self.name());
        }
        Ok(())
    }
}

/// A directory only this user can read, removed when dropped.
pub struct Private(PathBuf);

impl Private {
    pub fn new() -> Result<Self> {
        let dir = std::env::temp_dir().join(format!("remuda-{}", crate::pkce::random()?));
        crate::fsx::create_private_dir(&dir)
            .with_context(|| format!("could not create {}", dir.display()))?;
        Ok(Private(dir))
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Private {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::apikey::ApiKey;
    use crate::ops::testing::*;
    use crate::provider::Identity;
    use serde_json::json;
    use std::os::unix::fs::PermissionsExt;

    fn glm() -> ApiKey {
        ApiKey::glm().with(None, |_| None)
    }

    fn keyed(e: &Env, name: &str, key: &str) {
        let identity = Identity {
            account_id: format!("key-{key}"),
            email: format!("key ending {key}"),
            oauth_account: None,
        };
        e.store
            .save(&Entry::new("glm", name, json!({"key": key}), identity, 1))
            .unwrap();
    }

    fn places(e: &Env) -> (PathBuf, PathBuf) {
        (
            e.tmp.path().join("config.toml"),
            e.store.root().join(".proxy.json"),
        )
    }

    fn bundle_of(e: &Env, moved: &[(&dyn Provider, String)]) -> Result<Bundle> {
        let g = glm();
        let (config, proxy) = places(e);
        build(&e.store, &[&e.claude, &g], &config, &proxy, moved, None)
    }

    fn restore_into(e: &Env, bundle: Bundle, force: bool) -> (Restored, String) {
        let g = glm();
        let (config, proxy) = places(e);
        let places = Places {
            config: &config,
            proxy: &proxy,
            tokengauge: None,
        };
        let mut out = Vec::new();
        let restored =
            restore(&e.store, &[&e.claude, &g], &places, bundle, force, &mut out).unwrap();
        (restored, String::from_utf8(out).unwrap())
    }

    fn round_trip(bundle: &Bundle) -> Bundle {
        parse(&serde_json::to_vec(bundle).unwrap()).unwrap()
    }

    fn script(dir: &Path, name: &str, body: &str) -> PathBuf {
        let path = dir.join(name);
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    #[test]
    fn keys_go_as_their_files_and_single_use_logins_as_a_list() {
        let e = env(&OFFLINE);
        e.stored("work", "u-1", HOUR);
        keyed(&e, "k", "sk-1");

        let bundle = bundle_of(&e, &[]).unwrap();

        assert_eq!(bundle.carried.len(), 1);
        let carried = &bundle.carried[0];
        assert_eq!(
            (carried.provider.as_str(), carried.name.as_str()),
            ("glm", "k")
        );
        let (creds, meta) = e.store.files("glm", "k").unwrap().unwrap();
        assert_eq!(carried.creds, creds);
        assert_eq!(carried.meta, meta);
        assert_eq!(bundle.sign_in.len(), 1);
        assert_eq!(bundle.sign_in[0].qualified(), "claude/work");
        assert_eq!(bundle.sign_in[0].account_id, crate::ops::testing::id("u-1"));
        let json = serde_json::to_string(&bundle.sign_in).unwrap();
        assert!(!json.contains("r-work"), "{json}");
        assert!(bundle.config.is_none() && bundle.proxy.is_none());
        assert_eq!(
            describe(&bundle),
            "It carries 1 login(s) as they are, 1 to sign in again."
        );
    }

    #[test]
    fn a_moved_login_carries_its_tokens_and_the_one_in_use_is_refused() {
        let e = env(&OFFLINE);
        e.stored("work", "u-1", HOUR);
        e.stored("perso", "u-2", HOUR);
        e.sign_in(oauth("a-work", "r-work", HOUR), account("u-1"));

        let bundle = bundle_of(&e, &[(&e.claude, "perso".into())]).unwrap();
        assert_eq!(bundle.carried.len(), 1);
        assert_eq!(bundle.carried[0].name, "perso");
        assert!(bundle.carried[0].creds.contains("r-perso"));
        assert_eq!(bundle.sign_in.len(), 1);

        let error = bundle_of(&e, &[(&e.claude, "work".into())]).err().unwrap();
        assert!(
            error.to_string().contains("is the login Claude Code uses"),
            "{error}"
        );
        let error = bundle_of(&e, &[(&e.claude, "ghost".into())]).err().unwrap();
        assert!(error.to_string().contains("no claude/ghost"), "{error}");
    }

    #[test]
    fn restore_files_carried_logins_byte_for_byte_and_keeps_what_is_here() {
        let from = env(&OFFLINE);
        keyed(&from, "k", "sk-1");
        from.stored("work", "u-1", HOUR);
        let bundle = bundle_of(&from, &[]).unwrap();
        let to = env(&OFFLINE);

        let (restored, out) = restore_into(&to, round_trip(&bundle), false);

        assert!(out.contains("stored glm/k"), "{out}");
        let entry = to.store.get("glm", "k").unwrap().unwrap();
        assert!(entry.verified);
        assert_eq!(
            std::fs::read(to.store.root().join("glm/k.json")).unwrap(),
            std::fs::read(from.store.root().join("glm/k.json")).unwrap()
        );
        assert_eq!(restored.sign_in.len(), 1);
        assert_eq!(restored.sign_in[0].qualified(), "claude/work");

        keyed(&to, "k", "sk-here");
        let (_, out) = restore_into(&to, round_trip(&bundle), false);
        assert!(out.contains("kept glm/k"), "{out}");
        assert_eq!(
            to.store.get("glm", "k").unwrap().unwrap().creds["key"],
            "sk-here"
        );
        restore_into(&to, round_trip(&bundle), true);
        assert_eq!(
            to.store.get("glm", "k").unwrap().unwrap().creds["key"],
            "sk-1"
        );

        let other = env(&OFFLINE);
        keyed(&other, "mine", "sk-1");
        let (_, out) = restore_into(&other, round_trip(&bundle), false);
        assert!(
            out.contains("skipped glm/k: its account is stored here as glm/mine"),
            "{out}"
        );
        assert!(other.store.get("glm", "k").unwrap().is_none());
    }

    #[test]
    fn a_login_already_signed_in_here_is_not_asked_for_again() {
        let from = env(&OFFLINE);
        from.stored("work", "u-1", HOUR);
        from.stored("perso", "u-2", HOUR);
        let bundle = bundle_of(&from, &[]).unwrap();
        let to = env(&OFFLINE);
        to.stored("work", "u-1", HOUR);

        let (restored, _) = restore_into(&to, bundle, false);

        let left: Vec<String> = restored.sign_in.iter().map(ToSignIn::qualified).collect();
        assert_eq!(left, ["claude/perso"]);
    }

    #[test]
    fn the_config_is_written_when_its_names_resolve_and_kept_otherwise() {
        let from = env(&OFFLINE);
        from.stored("work", "u-1", HOUR);
        let (config, _) = places(&from);
        std::fs::write(&config, "[warm]\nclaude = [\"work\"]\n").unwrap();
        let bundle = bundle_of(&from, &[]).unwrap();
        assert!(bundle.config.is_some());

        let to = env(&OFFLINE);
        let (_, out) = restore_into(&to, round_trip(&bundle), false);
        assert!(out.contains("wrote"), "{out}");
        assert_eq!(
            std::fs::read_to_string(places(&to).0).unwrap(),
            "[warm]\nclaude = [\"work\"]\n"
        );
        let (_, out) = restore_into(&to, round_trip(&bundle), false);
        assert!(out.contains("kept config.toml here"), "{out}");

        let mut ghostly = round_trip(&bundle);
        ghostly.config = Some("[warm]\nclaude = [\"ghost\"]\n".into());
        let fresh = env(&OFFLINE);
        let (_, out) = restore_into(&fresh, ghostly, false);
        assert!(out.contains("no stored login claude/ghost"), "{out}");
        assert!(!places(&fresh).0.exists());
    }

    #[test]
    fn the_proxy_goes_across_without_its_client_keys() {
        let from = env(&OFFLINE);
        let (_, proxy) = places(&from);
        crate::fsx::write_json(
            &proxy,
            &json!({"enabled": true, "port": 9999, "lan": false, "httpsLan": true,
                "https": {"certificate":"from.pem","key":"from.key"}, "publicUrl":"https://from.example",
                "keys": [{"id": "1", "name": "laptop", "key": "rmd-secret", "created": 1}]}),
        )
        .unwrap();

        let bundle = bundle_of(&from, &[]).unwrap();
        let text = serde_json::to_string(&bundle).unwrap();
        for local in ["rmd-secret", "from.key", "from.pem", "from.example"] {
            assert!(!text.contains(local));
        }

        let to = env(&OFFLINE);
        let (_, out) = restore_into(&to, round_trip(&bundle), false);
        assert!(out.contains("set the proxy up"), "{out}");
        let restored = crate::proxy::settings::File::at(places(&to).1)
            .read()
            .unwrap();
        assert!(restored.enabled);
        assert_eq!(restored.port, 9999);
        assert!(restored.keys.is_empty());
        assert!(!restored.lan);
        assert!(restored.https.is_none());
        assert!(restored.public_url.is_none());
    }

    #[test]
    fn the_fleet_is_what_tokengauge_exports_less_the_s3_keys_on_request() {
        let tmp = tempfile::tempdir().unwrap();
        let tokengauge = script(
            tmp.path(),
            "tokengauge",
            r#"[ "$1" = --sync-export ] && echo '{"tokengauge_sync":1,"key":"k","s3_credentials":{"access_key_id":"a","secret_access_key":"s"}}'"#,
        );

        let fleet_with = fleet(Some(&tokengauge), true).unwrap();
        assert_eq!(fleet_with["s3_credentials"]["access_key_id"], "a");
        let fleet_without = fleet(Some(&tokengauge), false).unwrap();
        assert!(fleet_without.get("s3_credentials").is_none());
        assert_eq!(fleet_without["key"], "k");

        let failing = script(
            tmp.path(),
            "failing",
            "echo 'no fleet key on this machine' >&2; exit 1",
        );
        let why = fleet(Some(&failing), true).unwrap_err();
        assert!(why.contains("no fleet key on this machine"), "{why}");
        assert_eq!(
            fleet(None, true).unwrap_err(),
            "TokenGauge is not installed"
        );
    }

    #[test]
    fn restore_hands_the_fleet_to_tokengauge_on_stdin_then_tests_it() {
        let tmp = tempfile::tempdir().unwrap();
        let log = tmp.path().join("calls");
        let tokengauge = script(
            tmp.path(),
            "tokengauge",
            &format!(
                "echo \"$@\" >> {log}\n[ \"$1\" = --sync-join ] && cat > {stdin}\nexit 0",
                log = log.display(),
                stdin = tmp.path().join("stdin").display()
            ),
        );
        let to = env(&OFFLINE);
        let (config, proxy) = places(&to);
        let g = glm();
        let bundle = Bundle {
            remuda_export: FORMAT,
            fleet: Some(json!({"tokengauge_sync": 1, "key": "k"})),
            ..Bundle::default()
        };
        let places = Places {
            config: &config,
            proxy: &proxy,
            tokengauge: Some(&tokengauge),
        };
        restore(
            &to.store,
            &[&to.claude, &g],
            &places,
            bundle,
            true,
            &mut Vec::new(),
        )
        .unwrap();

        assert_eq!(
            std::fs::read_to_string(&log).unwrap(),
            "--sync-join - --sync-force\n--sync-test\n"
        );
        let handed: Value =
            serde_json::from_str(&std::fs::read_to_string(tmp.path().join("stdin")).unwrap())
                .unwrap();
        assert_eq!(handed["key"], "k");
    }

    #[test]
    fn a_tokengauge_that_cannot_run_leaves_the_sign_in_to_restore() {
        let tmp = tempfile::tempdir().unwrap();
        let missing = tmp.path().join("absent");
        let vanishing = script(
            tmp.path(),
            "tokengauge",
            "[ \"$1\" = --sync-join ] && cat > /dev/null && rm -- \"$0\"\nexit 0",
        );
        for (tokengauge, said) in [
            (
                &missing,
                "TokenGauge did not join the fleet (could not run ",
            ),
            (
                &vanishing,
                "TokenGauge joined the fleet, but its round trip failed",
            ),
        ] {
            let to = env(&OFFLINE);
            let (config, proxy) = places(&to);
            let g = glm();
            let bundle = Bundle {
                remuda_export: FORMAT,
                fleet: Some(json!({"tokengauge_sync": 1, "key": "k"})),
                sign_in: vec![ToSignIn {
                    provider: "claude".into(),
                    name: "work".into(),
                    account_id: "u-1".into(),
                    email: "me@example.com".into(),
                    label: None,
                }],
                ..Bundle::default()
            };
            let places = Places {
                config: &config,
                proxy: &proxy,
                tokengauge: Some(tokengauge),
            };
            let mut out = Vec::new();
            let restored = restore(
                &to.store,
                &[&to.claude, &g],
                &places,
                bundle,
                false,
                &mut out,
            )
            .unwrap();

            assert!(String::from_utf8(out).unwrap().contains(said));
            assert_eq!(restored.sign_in.len(), 1);
        }
    }

    #[test]
    fn a_wormhole_client_sends_the_file_and_receives_into_the_place_given() {
        let tmp = tempfile::tempdir().unwrap();
        let wire = tmp.path().join("wire");
        script(
            tmp.path(),
            "wormhole",
            &format!(
                "case \"$1\" in send) [ \"$2\" = --hide-progress ] && cp \"$3\" {wire};; receive) [ \"$2 $3 $4\" = '--accept-file --hide-progress -o' ] && cp {wire} \"$5\";; esac",
                wire = wire.display()
            ),
        );
        let via = Via::find(tmp.path().as_os_str()).unwrap();
        assert_eq!(via.name(), "magic-wormhole");
        script(tmp.path(), "wyrm", "exit 1");
        let wyrm = Via::find(tmp.path().as_os_str()).unwrap();
        assert_eq!(wyrm.name(), "wyrmyon");
        assert!(wyrm.send(&wire).is_err());

        let dir = Private::new().unwrap();
        let mode = std::fs::metadata(dir.path()).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
        let sent = dir.path().join("out.json");
        std::fs::write(&sent, "{}").unwrap();
        via.send(&sent).unwrap();
        let received = dir.path().join("in.json");
        via.receive(&received).unwrap();
        assert_eq!(std::fs::read_to_string(&received).unwrap(), "{}");
        let gone = dir.path().to_owned();
        drop(dir);
        assert!(!gone.exists());
    }

    #[test]
    fn another_format_or_something_else_is_refused() {
        let error = parse(br#"{"remuda_export": 2}"#).err().unwrap();
        assert!(error.to_string().contains("format 2"), "{error}");
        assert!(parse(b"hello").is_err());
    }

    #[test]
    fn a_sealed_file_is_never_written_over() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("out.age");
        write_new_private(&path, b"one").unwrap();
        assert!(write_new_private(&path, b"two").is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"one");
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    fn set_aside_in(out: &str, after: &str) -> Value {
        let path = out
            .split_once(after)
            .unwrap_or_else(|| panic!("no {after:?} in {out}"))
            .1
            .split_whitespace()
            .next()
            .unwrap();
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
    }

    fn refresh_token(creds: &Value) -> &str {
        creds[crate::claude::OAUTH_KEY]["refreshToken"]
            .as_str()
            .unwrap()
    }

    fn drop_from(e: &Env, bundle: &Bundle, moved: &[(&dyn Provider, String)]) -> String {
        let mut out = Vec::new();
        drop_moved(
            &e.store,
            &e.tmp.path().join("config.toml"),
            bundle,
            moved,
            &mut out,
        )
        .unwrap();
        String::from_utf8(out).unwrap()
    }

    fn rotated(e: &Env, name: &str, uuid: &str, refresh: &str) {
        e.store
            .save(&Entry::new(
                "claude",
                name,
                oauth("a-new", refresh, HOUR),
                identity(uuid),
                1,
            ))
            .unwrap();
    }

    #[test]
    fn a_moved_login_leaves_once_sent_with_its_tokens_set_aside() {
        let e = env(&OFFLINE);
        e.stored("work", "u-1", HOUR);
        e.stored("perso", "u-2", HOUR);
        e.sign_in(oauth("a-work", "r-work", HOUR), account("u-1"));
        let moved: [(&dyn Provider, String); 1] = [(&e.claude, "perso".into())];
        let bundle = bundle_of(&e, &moved).unwrap();

        let out = drop_from(&e, &bundle, &moved);

        assert!(out.contains("removed claude/perso"), "{out}");
        assert!(e.store.get("claude", "perso").unwrap().is_none());
        let kept = set_aside_in(&out, "its tokens are set aside in ");
        assert_eq!(refresh_token(&kept), "r-perso");
    }

    #[test]
    fn a_moved_login_refreshed_after_the_bundle_read_it_stays() {
        let e = env(&OFFLINE);
        e.stored("perso", "u-2", HOUR);
        let moved: [(&dyn Provider, String); 1] = [(&e.claude, "perso".into())];
        let bundle = bundle_of(&e, &moved).unwrap();
        rotated(&e, "perso", "u-2", "r-rotated");

        let out = drop_from(&e, &bundle, &moved);

        assert!(
            out.contains("warning: kept claude/perso: its tokens changed here"),
            "{out}"
        );
        assert_eq!(
            e.stored_refresh_token("perso").as_deref(),
            Some("r-rotated")
        );
    }

    #[test]
    fn a_carried_login_restore_cannot_store_keeps_its_tokens_aside() {
        let from = env(&OFFLINE);
        from.stored("perso", "u-2", HOUR);
        let bundle = bundle_of(&from, &[(&from.claude, "perso".into())]).unwrap();

        let to = env(&OFFLINE);
        rotated(&to, "perso", "u-9", "r-here");
        let (_, out) = restore_into(&to, round_trip(&bundle), false);
        assert!(
            out.contains("kept claude/perso, already stored here"),
            "{out}"
        );
        let kept = set_aside_in(&out, "the tokens it carried are set aside in ");
        assert_eq!(refresh_token(&kept), "r-perso");
        assert_eq!(to.stored_refresh_token("perso").as_deref(), Some("r-here"));

        let same = env(&OFFLINE);
        same.stored("perso", "u-2", HOUR);
        std::fs::copy(
            from.store.root().join("claude/perso.json"),
            same.store.root().join("claude/perso.json"),
        )
        .unwrap();
        let (_, out) = restore_into(&same, round_trip(&bundle), false);
        assert!(!out.contains("set aside"), "{out}");

        let other = env(&OFFLINE);
        rotated(&other, "mine", "u-2", "r-mine");
        let (_, out) = restore_into(&other, round_trip(&bundle), false);
        assert!(
            out.contains("skipped claude/perso: its account is stored here as claude/mine"),
            "{out}"
        );
        let kept = set_aside_in(&out, "the tokens it carried are set aside in ");
        assert_eq!(refresh_token(&kept), "r-perso");
    }

    #[test]
    fn restore_force_sets_aside_the_tokens_it_replaces() {
        let from = env(&OFFLINE);
        from.stored("perso", "u-2", HOUR);
        let bundle = bundle_of(&from, &[(&from.claude, "perso".into())]).unwrap();
        let to = env(&OFFLINE);
        rotated(&to, "perso", "u-2", "r-here");

        let (_, out) = restore_into(&to, round_trip(&bundle), true);

        assert!(out.contains("stored claude/perso"), "{out}");
        assert_eq!(to.stored_refresh_token("perso").as_deref(), Some("r-perso"));
        let kept = set_aside_in(&out, "set the tokens claude/perso held here aside in ");
        assert_eq!(refresh_token(&kept), "r-here");
    }

    #[test]
    fn restore_force_sets_aside_the_api_key_it_replaces() {
        let from = env(&OFFLINE);
        keyed(&from, "perso", "k-there");
        let bundle = bundle_of(&from, &[]).unwrap();
        let to = env(&OFFLINE);
        keyed(&to, "perso", "k-here");

        let (_, out) = restore_into(&to, round_trip(&bundle), true);

        assert!(out.contains("stored glm/perso"), "{out}");
        let stored = to.store.get("glm", "perso").unwrap().unwrap();
        assert_eq!(stored.creds["key"], "k-there");
        let kept = set_aside_in(&out, "set the tokens glm/perso held here aside in ");
        assert_eq!(kept["key"], "k-here");
    }

    #[test]
    fn restore_force_keeps_the_login_in_use_here() {
        let from = env(&OFFLINE);
        from.stored("perso", "u-2", HOUR);
        let bundle = bundle_of(&from, &[(&from.claude, "perso".into())]).unwrap();
        let to = env(&OFFLINE);
        rotated(&to, "perso", "u-2", "r-here");
        to.sign_in(oauth("a-live", "r-live", HOUR), account("u-2"));

        let (_, out) = restore_into(&to, round_trip(&bundle), true);

        assert!(
            out.contains("kept claude/perso: it is the login Claude Code uses here"),
            "{out}"
        );
        assert_eq!(to.stored_refresh_token("perso").as_deref(), Some("r-here"));
        assert_eq!(to.live_refresh_token().as_deref(), Some("r-live"));
        let kept = set_aside_in(&out, "the tokens it carried are set aside in ");
        assert_eq!(refresh_token(&kept), "r-perso");

        to.sign_in(oauth("a-other", "r-other", HOUR), account("u-3"));
        let _held = crate::session::start(&to.store, &to.claude, "perso").unwrap();
        let (_, out) = restore_into(&to, round_trip(&bundle), true);
        assert!(
            out.contains("kept claude/perso: it is in a `remuda run` session here"),
            "{out}"
        );
        assert_eq!(to.stored_refresh_token("perso").as_deref(), Some("r-here"));
    }

    #[test]
    fn restore_keeps_a_login_here_it_cannot_read_and_restores_the_rest() {
        let from = env(&OFFLINE);
        keyed(&from, "bare", "k-bare");
        keyed(&from, "hollow", "k-hollow");
        keyed(&from, "zed", "k-zed");
        from.stored("perso", "u-2", HOUR);
        from.stored("work", "u-1", HOUR);
        let bundle = bundle_of(&from, &[(&from.claude, "perso".into())]).unwrap();

        let to = env(&OFFLINE);
        let root = to.store.root();
        std::fs::create_dir_all(root.join("glm")).unwrap();
        std::fs::create_dir_all(root.join("claude")).unwrap();
        let damaged = [
            ("glm/bare.json", "{\"key\": \"k-mine\"}\n"),
            ("glm/hollow.json", "{\"key\": \"k-own\"}\n"),
            ("glm/hollow.meta.json", "{}\n"),
            ("claude/perso.json", "not json"),
            ("claude/perso.meta.json", "{}\n"),
            ("claude/work.json", "not json either"),
        ];
        for (file, bytes) in damaged {
            std::fs::write(root.join(file), bytes).unwrap();
        }

        let (restored, out) = restore_into(&to, round_trip(&bundle), true);

        for at in ["glm/bare", "glm/hollow", "claude/perso"] {
            assert!(
                out.contains(&format!("kept {at}: the one stored here cannot be read")),
                "{out}"
            );
        }
        assert!(
            out.contains("skipped claude/work: the one stored here cannot be read"),
            "{out}"
        );
        for (file, bytes) in damaged {
            assert_eq!(std::fs::read_to_string(root.join(file)).unwrap(), bytes);
        }
        let kept = set_aside_in(&out, "the tokens it carried are set aside in ");
        assert_eq!(refresh_token(&kept), "r-perso");
        assert!(out.contains("stored glm/zed"), "{out}");
        assert_eq!(
            to.store.get("glm", "zed").unwrap().unwrap().creds["key"],
            "k-zed"
        );
        assert!(restored.sign_in.is_empty());
    }

    #[test]
    fn restore_force_keeps_the_proxy_client_keys_here() {
        let from = env(&OFFLINE);
        crate::fsx::write_json(
            &places(&from).1,
            &json!({"enabled": true, "port": 9999, "keys": [{"id": "1", "name": "old", "key": "rmd-old", "created": 1}]}),
        )
        .unwrap();
        let bundle = bundle_of(&from, &[]).unwrap();
        let to = env(&OFFLINE);
        crate::fsx::write_json(
            &places(&to).1,
            &json!({"enabled": false, "port": 8888,
                "https": {"certificate":"here.pem","key":"here.key"}, "publicUrl":"https://here.example",
                "keys": [{"id": "2", "name": "here", "key": "rmd-here", "created": 2}]}),
        )
        .unwrap();

        let (_, out) = restore_into(&to, round_trip(&bundle), true);

        assert!(out.contains("keeping its client keys here"), "{out}");
        let restored = crate::proxy::settings::File::at(places(&to).1)
            .read()
            .unwrap();
        assert!(restored.enabled);
        assert_eq!(restored.port, 9999);
        let keys: Vec<&str> = restored.keys.iter().map(|k| k.key.as_str()).collect();
        assert_eq!(keys, ["rmd-here"]);
        assert_eq!(
            restored.https.unwrap().key,
            std::path::Path::new("here.key")
        );
        assert_eq!(restored.public_url.as_deref(), Some("https://here.example"));
    }

    #[test]
    fn restore_force_keeps_proxy_settings_here_that_cannot_be_read() {
        let from = env(&OFFLINE);
        from.stored("work", "u-1", HOUR);
        crate::fsx::write_json(&places(&from).1, &json!({"enabled": true, "port": 9999})).unwrap();
        let bundle = bundle_of(&from, &[]).unwrap();
        let to = env(&OFFLINE);
        let unreadable = br#"{"port": "x", "keys": [{"id": "2", "name": "here", "key": "rmd-here", "created": 2}]}"#;
        std::fs::create_dir_all(to.store.root()).unwrap();
        std::fs::write(places(&to).1, unreadable).unwrap();

        let (restored, out) = restore_into(&to, round_trip(&bundle), true);

        assert!(
            out.contains("kept the proxy's settings here: they cannot be read"),
            "{out}"
        );
        assert_eq!(std::fs::read(places(&to).1).unwrap(), unreadable);
        assert_eq!(restored.sign_in.len(), 1);
    }

    #[test]
    fn a_config_or_proxy_sent_malformed_is_reported_and_the_rest_restored() {
        let from = env(&OFFLINE);
        keyed(&from, "k", "sk-1");
        from.stored("work", "u-1", HOUR);
        let mut bundle = bundle_of(&from, &[]).unwrap();
        bundle.config = Some("not = [toml".into());
        bundle.proxy = Some(json!({"port": "x"}));
        let to = env(&OFFLINE);

        let (restored, out) = restore_into(&to, round_trip(&bundle), true);

        assert!(out.contains("stored glm/k"), "{out}");
        assert!(out.contains("kept config.toml as it is here: "), "{out}");
        assert!(
            out.contains("kept the proxy's settings here: the ones sent are malformed"),
            "{out}"
        );
        assert!(!places(&to).0.exists() && !places(&to).1.exists());
        assert_eq!(restored.sign_in.len(), 1);
    }

    #[test]
    fn a_carried_login_that_cannot_be_stored_is_reported_and_the_rest_restored() {
        let from = env(&OFFLINE);
        keyed(&from, "k", "sk-1");
        from.stored("work", "u-1", HOUR);
        let bundle = bundle_of(&from, &[]).unwrap();
        let to = env(&OFFLINE);
        std::fs::create_dir_all(to.store.root().join("glm/k.meta.json")).unwrap();

        let (restored, out) = restore_into(&to, round_trip(&bundle), false);

        assert!(out.contains("could not store glm/k: "), "{out}");
        assert_eq!(restored.sign_in.len(), 1);
    }

    #[test]
    fn a_login_here_whose_tokens_cannot_be_set_aside_is_kept_and_the_rest_restored() {
        let from = env(&OFFLINE);
        keyed(&from, "k", "sk-1");
        from.stored("work", "u-1", HOUR);
        let bundle = bundle_of(&from, &[]).unwrap();
        let to = env(&OFFLINE);
        keyed(&to, "k", "sk-here");
        let dir = to.store.root().join("glm");
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o500)).unwrap();
        let enforced = std::fs::write(dir.join("probe"), "").is_err();

        let restored = if enforced {
            Some(restore_into(&to, round_trip(&bundle), true))
        } else {
            None
        };
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();

        if let Some((restored, out)) = restored {
            assert!(
                out.contains("kept glm/k: what it holds here could not be set aside"),
                "{out}"
            );
            assert_eq!(
                to.store.get("glm", "k").unwrap().unwrap().creds["key"],
                "sk-here"
            );
            assert_eq!(restored.sign_in.len(), 1);
        }
    }

    #[test]
    fn logins_here_that_cannot_be_listed_are_reported_and_the_rest_restored() {
        let from = env(&OFFLINE);
        keyed(&from, "k", "sk-1");
        from.stored("work", "u-1", HOUR);
        crate::fsx::write_json(&places(&from).1, &json!({"enabled": true})).unwrap();
        let mut bundle = bundle_of(&from, &[]).unwrap();
        bundle.config = Some(String::new());
        let to = env(&OFFLINE);
        let dirs = ["glm", "claude"].map(|p| to.store.root().join(p));
        for dir in &dirs {
            std::fs::create_dir_all(dir).unwrap();
            std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o300)).unwrap();
        }
        let enforced = std::fs::read_dir(&dirs[0]).is_err();

        let restored = if enforced {
            Some(restore_into(&to, round_trip(&bundle), false))
        } else {
            None
        };
        for dir in &dirs {
            std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        }

        if let Some((restored, out)) = restored {
            assert!(
                out.contains("skipped glm/k: the logins stored here cannot be listed"),
                "{out}"
            );
            assert!(
                out.contains(
                    "kept config.toml as it is here: the logins stored here cannot be listed"
                ),
                "{out}"
            );
            assert!(
                out.contains("skipped claude/work: the logins stored here cannot be listed"),
                "{out}"
            );
            assert!(out.contains("set the proxy up as it was"), "{out}");
            assert!(restored.sign_in.is_empty());
        }
    }

    #[test]
    fn a_login_whose_account_is_stored_here_is_not_offered() {
        let from = env(&OFFLINE);
        from.stored("work", "u-1", HOUR);
        let bundle = bundle_of(&from, &[]).unwrap();
        let to = env(&OFFLINE);
        to.stored("job", "u-1", HOUR);

        let (restored, out) = restore_into(&to, bundle, false);

        assert!(restored.sign_in.is_empty());
        assert!(
            out.contains("skipped claude/work: its account is stored here as claude/job"),
            "{out}"
        );
    }

    #[test]
    fn a_tokengauge_that_never_reads_the_fleet_leaves_the_rest_restored() {
        let tmp = tempfile::tempdir().unwrap();
        let tokengauge = script(tmp.path(), "tokengauge", "exec 0<&-\nexit 0");
        let to = env(&OFFLINE);
        let (config, proxy) = places(&to);
        let g = glm();
        let bundle = Bundle {
            remuda_export: FORMAT,
            fleet: Some(json!({"key": "k".repeat(1 << 20)})),
            ..Bundle::default()
        };
        let places = Places {
            config: &config,
            proxy: &proxy,
            tokengauge: Some(&tokengauge),
        };
        let mut out = Vec::new();

        restore(
            &to.store,
            &[&to.claude, &g],
            &places,
            bundle,
            false,
            &mut out,
        )
        .unwrap();

        let out = String::from_utf8(out).unwrap();
        assert!(out.contains("TokenGauge did not join the fleet"), "{out}");
    }

    #[test]
    fn a_received_bundle_that_failed_is_kept_and_known_again() {
        let e = env(&OFFLINE);
        let kept = keep_received(&e.store, br#"{"remuda_export": 2}"#).unwrap();

        assert_eq!(kept.parent().unwrap(), e.store.root());
        assert_eq!(std::fs::read(&kept).unwrap(), br#"{"remuda_export": 2}"#);
        let mode = std::fs::metadata(&kept).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        assert!(was_kept(&e.store, &kept));
        assert!(!was_kept(&e.store, &e.tmp.path().join("out.json")));
        assert!(!was_kept(&e.store, &e.store.root().join(".proxy.json")));
        assert!(unsealed(b"  {\"remuda_export\": 1}"));
        assert!(!unsealed(b"age-encryption.org/v1\n"));
    }
}
