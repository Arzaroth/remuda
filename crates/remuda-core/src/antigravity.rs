use std::io::{Read, Write};
use std::os::unix::fs::DirBuilderExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};

use crate::fsx::{Changed, read_json, remove_json_if, update_json, write_json, write_private};
use crate::keyring::{Held, Keyring};
use crate::oauth;
use crate::paths;
use crate::pkce;
use crate::provider::{Identity, Login, PendingLogin, Provider};
use crate::store::Entry;

const GOOGLE: &str = "https://www.googleapis.com";
const RING_SERVICE: &str = "gemini";
const RING_USER: &str = "antigravity-unified";
const TOKEN: &str = "antigravity-oauth-token-unified";
/// `agy` ignores the token file unless this empty file is beside it.
const TOKEN_MARKER: &str = "antigravity-oauth-token-unified-session";
/// `agy` ignores the keyring unless this empty file is in `~/.gemini`.
const RING_MARKER: &str = "antigravity-unified-session";
const LEGACY_TOKEN: &str = "antigravity-oauth-token";
/// Any of these makes `agy` leave the keyring alone and use its file.
const SSH: [&str; 3] = ["SSH_CONNECTION", "SSH_CLIENT", "SSH_TTY"];
const KEPT_ENV: [&str; 12] = [
    "PATH",
    "LANG",
    "LC_ALL",
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "NO_PROXY",
    "http_proxy",
    "https_proxy",
    "no_proxy",
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
    "USER",
];
const PAUSE: Duration = Duration::from_millis(50);
const WAIT: Duration = Duration::from_secs(30);

#[derive(Clone)]
pub struct Api {
    client: reqwest::blocking::Client,
    google: String,
    agy: Option<PathBuf>,
    wait: Duration,
}

impl Api {
    pub fn google() -> Result<Self> {
        let api = Self::at(GOOGLE, selvedge::proc::installed("agy"), WAIT)?;
        #[cfg(debug_assertions)]
        if let Some(base) = std::env::var_os("REMUDA_TEST_GOOGLE_API") {
            return Self::at(
                &base.to_string_lossy(),
                std::env::var_os("REMUDA_TEST_AGY").map(PathBuf::from),
                WAIT,
            );
        }
        Ok(api)
    }

    fn at(google: &str, agy: Option<PathBuf>, wait: Duration) -> Result<Self> {
        Ok(Api {
            client: oauth::client()?,
            google: google.to_owned(),
            agy,
            wait,
        })
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn local(base: &str, agy: Option<PathBuf>) -> Self {
        Self::at(base, agy, Duration::from_secs(5)).unwrap()
    }
}

fn token<'a>(creds: &'a Value, key: &str) -> Option<&'a str> {
    creds
        .get("token")?
        .get(key)?
        .as_str()
        .filter(|t| !t.is_empty())
}

fn text<'a>(creds: &'a Value, key: &str) -> Option<&'a str> {
    creds.get(key)?.as_str().filter(|t| !t.is_empty())
}

/// The tokens are opaque, so the account goes by the address Google answered
/// for them, which `agy` saves in the same record.
fn identity_from(email: &str) -> Identity {
    Identity {
        account_id: email.to_lowercase(),
        email: email.to_owned(),
        oauth_account: None,
    }
}

fn identity_of(creds: &Value) -> Option<Identity> {
    text(creds, "id_token_email").map(identity_from)
}

fn signed_in(creds: Value) -> Option<Value> {
    (token(&creds, "access_token").is_some() || token(&creds, "refresh_token").is_some())
        .then_some(creds)
}

/// Antigravity's `agy`: one Google login, held as the same JSON in the system
/// keyring and in a file. `agy` reads the keyring first and copies what it
/// finds to the file.
pub struct Antigravity {
    gemini: PathBuf,
    keyring: Option<Keyring>,
    api: Api,
}

enum Source {
    Keyring,
    File,
}

impl Antigravity {
    pub fn from_env() -> Result<Self> {
        let ssh = SSH
            .iter()
            .any(|var| std::env::var_os(var).is_some_and(|v| !v.is_empty()));
        Ok(Antigravity {
            gemini: paths::gemini_home(),
            keyring: match ssh {
                true => None,
                false => Keyring::from_env(RING_SERVICE, RING_USER),
            },
            api: Api::google()?,
        })
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn at(gemini: &Path, api: Api) -> Self {
        Antigravity {
            gemini: gemini.to_owned(),
            keyring: None,
            api,
        }
    }

    fn dir(&self) -> PathBuf {
        self.gemini.join("antigravity-cli")
    }

    fn file(&self) -> PathBuf {
        self.dir().join(TOKEN)
    }

    fn file_marker(&self) -> PathBuf {
        self.dir().join(TOKEN_MARKER)
    }

    fn ring_marker(&self) -> PathBuf {
        self.gemini.join(RING_MARKER)
    }

    fn ring(&self) -> Result<Option<Held>> {
        self.keyring.as_ref().map(Keyring::read).transpose()
    }

    fn marked_ring(&self) -> Result<Option<Held>> {
        match self.ring_marker().exists() {
            true => self.ring(),
            false => Ok(None),
        }
    }

    fn held(&self) -> Result<Option<(Value, Source)>> {
        self.held_with(self.marked_ring()?.as_ref())
    }

    /// The login `agy` would use when the keyring holds `ring`.
    fn held_with(&self, ring: Option<&Held>) -> Result<Option<(Value, Source)>> {
        if let Some(Held::Text(found)) = ring
            && self.ring_marker().exists()
        {
            let creds = serde_json::from_str(found)
                .context("the login agy keeps in the system keyring is not valid JSON")?;
            if let Some(creds) = signed_in(creds) {
                return Ok(Some((creds, Source::Keyring)));
            }
        }
        if !self.file_marker().exists() {
            return Ok(None);
        }
        Ok(read_json(&self.file())?
            .and_then(signed_in)
            .map(|creds| (creds, Source::File)))
    }

    fn write_both(
        &self,
        creds: &Value,
        compare: Option<&Value>,
        over: Option<&Held>,
    ) -> Result<()> {
        update_json(&self.file(), |file| {
            if compare.is_some_and(|c| c != file) {
                return Err(Changed.into());
            }
            *file = creds.clone();
            Ok(())
        })?;
        mark(&self.file_marker())?;
        let Some(ring) = &self.keyring else {
            return Ok(());
        };
        if ring.write(&serde_json::to_string(creds)?, over)? {
            return mark(&self.ring_marker());
        }
        match self.ring_marker().exists() {
            true => Err(ring.unreachable()),
            false => Ok(()),
        }
    }

    /// Undoes [`Self::write_both`] wherever `ours` is still what is held.
    fn put_back(
        &self,
        file: Option<&str>,
        marked: bool,
        ring: Option<&Held>,
        ours: &Value,
    ) -> Result<()> {
        if read_json(&self.file())?.as_ref() == Some(ours) {
            if !marked {
                remove(&self.file_marker())?;
            }
            match file {
                Some(before) => write_private(&self.file(), before)?,
                None => remove(&self.file())?,
            }
        }
        let (Some(keyring), Some(before)) = (&self.keyring, ring) else {
            return Ok(());
        };
        let now = keyring.read()?;
        if now == Held::Unavailable && *before != Held::Unavailable {
            return Err(keyring.unreachable());
        }
        let holds_ours = matches!(&now, Held::Text(now)
            if serde_json::from_str::<Value>(now).is_ok_and(|now| &now == ours));
        match before {
            Held::Text(before) if holds_ours => match keyring.write(before, Some(&now))? {
                true => Ok(()),
                false => Err(keyring.unreachable()),
            },
            Held::Missing if holds_ours => keyring.delete(Some(&now)),
            _ => Ok(()),
        }
    }

    fn agy(&self) -> Result<&Path> {
        self.api.agy.as_deref().context(
            "agy is not installed here, and only agy itself can sign in to Antigravity or \
             renew its login",
        )
    }
}

fn mark(path: &Path) -> Result<()> {
    match path.exists() {
        true => Ok(()),
        false => write_private(path, ""),
    }
}

fn remove(path: &Path) -> Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            Err(e).with_context(|| format!("failed to remove {}", path.display()))
        }
        _ => Ok(()),
    }
}

impl Provider for Antigravity {
    fn id(&self) -> &'static str {
        "antigravity"
    }

    fn name(&self) -> &'static str {
        "Antigravity"
    }

    fn home(&self) -> PathBuf {
        self.dir()
    }

    fn live_file(&self) -> Option<PathBuf> {
        Some(self.file())
    }

    fn access_token<'a>(&self, creds: &'a Value) -> Option<&'a str> {
        token(creds, "access_token")
    }

    fn refresh_token<'a>(&self, creds: &'a Value) -> Option<&'a str> {
        token(creds, "refresh_token")
    }

    fn expires_at(&self, creds: &Value) -> Option<i64> {
        let expiry: jiff::Timestamp = token(creds, "expiry")?.parse().ok()?;
        Some(expiry.as_millisecond())
    }

    /// Google keeps the refresh token it renews from.
    fn portable(&self) -> bool {
        true
    }

    fn plan(&self, creds: &Value) -> String {
        text(creds, "tier_display_name").unwrap_or("-").to_owned()
    }

    fn live(&self) -> Result<Option<Value>> {
        Ok(self.held()?.map(|(creds, _)| creds))
    }

    fn foreign_login(&self) -> Result<Option<String>> {
        let legacy = self.dir().join(LEGACY_TOKEN).exists() && self.held()?.is_none();
        Ok(legacy.then(|| "a login from an older agy".to_owned()))
    }

    fn live_identity(&self, creds: &Value) -> Result<Option<Identity>> {
        Ok(identity_of(creds))
    }

    fn identify(&self, creds: &Value) -> Result<Identity> {
        if let Some(identity) = identity_of(creds) {
            return Ok(identity);
        }
        let access = token(creds, "access_token").context("the login has no access token")?;
        let answer: Value = self
            .api
            .client
            .get(format!("{}/oauth2/v2/userinfo", self.api.google))
            .bearer_auth(access)
            .send()
            .and_then(|r| r.error_for_status())
            .and_then(|r| r.json())
            .context("Google did not say whose login this is")?;
        text(&answer, "email")
            .map(identity_from)
            .context("Google named no address for this login")
    }

    fn install(&self, entry: &Entry, outgoing: Option<&Value>) -> Result<()> {
        let ring = self.ring()?;
        let held = self.held_with(ring.as_ref())?;
        if outgoing.is_some_and(|o| held.as_ref().map(|(creds, _)| creds) != Some(o)) {
            return Err(Changed.into());
        }
        let compare = outgoing.filter(|_| matches!(held, Some((_, Source::File))));
        let file = match std::fs::read_to_string(self.file()) {
            Ok(before) => Some(before),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => {
                return Err(e).with_context(|| format!("failed to read {}", self.file().display()));
            }
        };
        let marked = self.file_marker().exists();
        let over = ring.as_ref().filter(|_| outgoing.is_some());
        let Err(e) = self.write_both(&entry.creds, compare, over) else {
            return Ok(());
        };
        if let Err(back) = self.put_back(file.as_deref(), marked, ring.as_ref(), &entry.creds) {
            bail!(
                "{e:#}; putting the previous login back failed too ({back:#}), so agy's file and \
                 the system keyring may hold two logins: switch again"
            );
        }
        Err(e)
    }

    fn signs_out(&self) -> bool {
        true
    }

    fn sign_out(&self, outgoing: &Value) -> Result<()> {
        let before = self.marked_ring()?;
        let source = match self.held_with(before.as_ref())? {
            Some((creds, source)) if &creds == outgoing => source,
            _ => return Err(Changed.into()),
        };
        if let Source::File = source {
            if let Some(ring) = &self.keyring
                && before == Some(Held::Unavailable)
            {
                return Err(ring.unreachable());
            }
            remove_json_if(&self.file(), outgoing)?;
            return remove(&self.file_marker());
        }
        let ring = self.keyring.as_ref().context("no keyring")?;
        ring.delete(before.as_ref())?;
        let refresh = token(outgoing, "refresh_token");
        let same = |file: &Value| {
            file == outgoing || (refresh.is_some() && token(file, "refresh_token") == refresh)
        };
        let cleared = match read_json(&self.file()) {
            Ok(Some(file)) if same(&file) => {
                remove_json_if(&self.file(), &file).and_then(|()| remove(&self.file_marker()))
            }
            Ok(_) => Ok(()),
            Err(e) => Err(e),
        };
        let Err(e) = cleared else {
            return remove(&self.ring_marker());
        };
        let back = match ring.write(&serde_json::to_string(outgoing)?, Some(&Held::Missing)) {
            Ok(true) => return Err(e),
            Ok(false) => ring.unreachable(),
            Err(back) => back,
        };
        bail!("{e:#}; putting the login back in the system keyring failed too ({back:#})")
    }

    /// `agy` holds the client secret Google asks for, so it does the renewal:
    /// on a private copy that says it has expired, away from the live login.
    fn refresh(&self, creds: &mut Value) -> Result<Option<String>> {
        token(creds, "refresh_token").context("credential has no refresh token")?;
        let agy = self.agy()?;
        let mut seat = Seat::new()?;
        let before = token(creds, "access_token").map(str::to_owned);
        let mut lapsed = creds.clone();
        lapsed["token"]["expiry"] = json!("2020-01-01T00:00:00Z");
        write_json(&seat.file(), &lapsed)?;
        mark(&seat.file_marker())?;
        let mut run = Running::start(agy, &["--no-server", "usage"], &mut seat)?;
        drop(run.stdin.take());
        let until = Instant::now() + self.api.wait;
        let renewed = loop {
            let done = run.exited()?;
            let found = read_json(&seat.file()).ok().flatten();
            if let Some(found) = found
                && token(&found, "access_token").is_some_and(|t| Some(t) != before.as_deref())
            {
                break found;
            }
            if done {
                bail!("agy did not renew the login: {}", run.last_words());
            }
            if Instant::now() >= until {
                bail!(
                    "agy did not renew the login within {}s",
                    self.api.wait.as_secs()
                );
            }
            std::thread::sleep(PAUSE);
        };
        drop(run);
        if token(&renewed, "refresh_token").is_none() {
            bail!("agy renewed the login without keeping its refresh token");
        }
        for (key, value) in renewed.as_object().into_iter().flatten() {
            creds[key.as_str()] = value.clone();
        }
        Ok(identity_of(&renewed).map(|id| id.account_id))
    }

    fn begin_login(&self, _paste: bool) -> Result<Box<dyn PendingLogin>> {
        let mut seat = Seat::new()?;
        let mut run = Running::start(self.agy()?, &["login", "--no-browser"], &mut seat)?;
        let until = Instant::now() + self.api.wait;
        let url = loop {
            if let Some(url) = sign_in_url(&run.output()) {
                break url;
            }
            if run.exited()? {
                bail!("agy did not start the sign-in: {}", run.last_words());
            }
            if Instant::now() >= until {
                bail!("agy printed no sign-in link");
            }
            std::thread::sleep(PAUSE);
        };
        Ok(Box::new(AgyPending {
            run,
            seat,
            url,
            wait: self.api.wait,
            cancelled: Arc::new(AtomicBool::new(false)),
        }))
    }
}

fn sign_in_url(output: &str) -> Option<String> {
    let whole = &output[..=output.rfind('\n')?];
    whole
        .split_whitespace()
        .find(|word| word.starts_with("https://"))
        .map(str::to_owned)
}

/// The plans of the numbered list `agy` ends with a question, once the
/// question is there.
fn plans(output: &str) -> Option<Vec<String>> {
    let (list, _) = output.split_once("Enter plan number")?;
    let (_, list) = list.rsplit_once("Select a plan")?;
    Some(
        list.lines()
            .filter_map(|line| {
                let (number, plan) = line.trim().split_once(". ")?;
                number.parse::<u32>().ok()?;
                Some(plan.trim().to_owned())
            })
            .collect(),
    )
}

/// Told on its stdin which process group `agy` leads, and left to clean up
/// when that closes: remuda was killed, by a signal no destructor runs after.
const WATCH: &str = r#"trap '' HUP INT TERM
while read -r line; do group=$line; done
[ -z "$group" ] || kill -s KILL -- "-$group" 2>/dev/null
for _ in 1 2 3 4 5; do
    rm -rf -- "$0" 2>/dev/null
    [ -e "$0" ] || exit 0
    sleep 1
done"#;

/// A home of its own for one run of `agy`, removed with the tokens in it.
struct Seat {
    root: PathBuf,
    watch: Child,
}

impl Seat {
    fn new() -> Result<Self> {
        let base = std::env::var_os("XDG_RUNTIME_DIR")
            .map(PathBuf::from)
            .filter(|dir| dir.is_dir())
            .unwrap_or_else(std::env::temp_dir);
        let root = base.join(format!("remuda-agy-{}", pkce::uuid()?));
        std::fs::DirBuilder::new()
            .mode(0o700)
            .create(&root)
            .with_context(|| format!("failed to create {}", root.display()))?;
        let watch = Command::new("/bin/sh")
            .args(["-c", WATCH])
            .arg(&root)
            .current_dir("/")
            .env_clear()
            .envs(std::env::var_os("PATH").map(|path| ("PATH", path)))
            .process_group(0)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        match watch {
            Ok(watch) => Ok(Seat { root, watch }),
            Err(e) => {
                let _ = std::fs::remove_dir(&root);
                Err(e).context("could not run /bin/sh")
            }
        }
    }

    fn guard(&mut self, group: u32) -> Result<()> {
        let told = self.watch.stdin.as_mut().context("no watcher")?;
        writeln!(told, "{group}").context("the watcher over agy stopped")
    }

    fn dir(&self) -> PathBuf {
        self.root.join(".gemini/antigravity-cli")
    }

    fn file(&self) -> PathBuf {
        self.dir().join(TOKEN)
    }

    fn file_marker(&self) -> PathBuf {
        self.dir().join(TOKEN_MARKER)
    }
}

impl Drop for Seat {
    fn drop(&mut self) {
        let until = Instant::now() + Duration::from_secs(1);
        while std::fs::remove_dir_all(&self.root).is_err() && self.root.exists() {
            if Instant::now() >= until {
                eprintln!("warning: could not remove {}", self.root.display());
                break;
            }
            std::thread::sleep(PAUSE);
        }
        // Killed before its stdin closes: agy's group id may be another's now.
        let _ = self.watch.kill();
        let _ = self.watch.wait();
    }
}

/// `agy` at work in a [`Seat`], stopped with whatever it started when dropped.
struct Running {
    child: Child,
    stdin: Option<ChildStdin>,
    output: Arc<Mutex<Vec<u8>>>,
    exited: bool,
}

impl Running {
    fn start(agy: &Path, args: &[&str], seat: &mut Seat) -> Result<Self> {
        let mut command = Command::new(agy);
        command
            .args(args)
            .current_dir(&seat.root)
            .env_clear()
            .envs(
                KEPT_ENV
                    .iter()
                    .filter_map(|k| Some((k, std::env::var_os(k)?))),
            )
            .env("HOME", &seat.root)
            .env("TMPDIR", &seat.root)
            .env("TERM", "dumb")
            .env("SSH_TTY", "remuda")
            .env("AGY_CLI_DISABLE_AUTO_UPDATE", "1")
            .process_group(0)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = crate::child::spawn(&mut command)
            .with_context(|| format!("could not run {}", agy.display()))?;
        let output = Arc::new(Mutex::new(Vec::new()));
        collect(child.stdout.take(), &output);
        collect(child.stderr.take(), &output);
        let running = Running {
            stdin: child.stdin.take(),
            child,
            output,
            exited: false,
        };
        seat.guard(running.child.id())?;
        Ok(running)
    }

    fn exited(&mut self) -> Result<bool> {
        self.exited = self.exited || self.child.try_wait()?.is_some();
        Ok(self.exited)
    }

    fn output(&self) -> String {
        String::from_utf8_lossy(&self.output.lock().unwrap()).into_owned()
    }

    fn say(&mut self, line: &str) -> Result<()> {
        let stdin = self.stdin.as_mut().context("agy takes no more input")?;
        writeln!(stdin, "{line}").context("agy stopped before the sign-in was finished")
    }

    /// Why it stopped, in its own words.
    fn last_words(&self) -> String {
        std::thread::sleep(PAUSE);
        let output = self.output();
        let lines = || output.lines().map(str::trim).filter(|l| !l.is_empty());
        let line = lines()
            .rev()
            .find_map(|l| l.split_once("Error: ").map(|(_, why)| why))
            .or_else(|| lines().next_back())
            .unwrap_or("it said nothing");
        line.chars().take(200).collect()
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        if self.exited().unwrap_or(false) {
            return;
        }
        if let Ok(group) = libc::pid_t::try_from(self.child.id()) {
            // SAFETY: the child leads this group and has not been waited for.
            unsafe { libc::kill(-group, libc::SIGKILL) };
        }
        let _ = self.child.wait();
    }
}

fn collect(pipe: Option<impl Read + Send + 'static>, into: &Arc<Mutex<Vec<u8>>>) {
    let Some(mut pipe) = pipe else { return };
    let into = Arc::clone(into);
    std::thread::spawn(move || {
        let mut chunk = [0; 4096];
        while let Ok(n @ 1..) = pipe.read(&mut chunk) {
            let mut held = into.lock().unwrap();
            if held.len() < 256 * 1024 {
                held.extend_from_slice(&chunk[..n]);
            }
        }
    });
}

struct AgyPending {
    run: Running,
    seat: Seat,
    url: String,
    wait: Duration,
    cancelled: Arc<AtomicBool>,
}

impl AgyPending {
    /// Waits for `agy` to exit or for `ready`, whichever is first.
    fn until<T>(&mut self, ready: impl Fn(&str) -> Option<T>) -> Result<Option<T>> {
        let until = Instant::now() + self.wait;
        loop {
            if self.cancelled.load(Ordering::Relaxed) {
                bail!("the sign-in was cancelled");
            }
            let done = self.run.exited()?;
            if let Some(found) = ready(&self.run.output()) {
                return Ok(Some(found));
            }
            if done {
                return Ok(None);
            }
            if Instant::now() >= until {
                bail!("agy did not finish the sign-in in time");
            }
            std::thread::sleep(PAUSE);
        }
    }
}

impl PendingLogin for AgyPending {
    fn url(&self) -> &str {
        &self.url
    }

    fn needs_code(&self) -> bool {
        true
    }

    fn asks_for(&self) -> &'static str {
        "the code the page shows, or the address it ends on"
    }

    fn canceller(&self) -> Box<dyn Fn() + Send + Sync> {
        let cancelled = Arc::clone(&self.cancelled);
        Box::new(move || cancelled.store(true, Ordering::Relaxed))
    }

    fn finish(mut self: Box<Self>, code: Option<&str>) -> Result<Login> {
        let code = code
            .and_then(|c| c.split_whitespace().next())
            .context("no code was pasted")?;
        if self.run.exited()? {
            bail!("agy gave up on the sign-in: {}", self.run.last_words());
        }
        self.run.say(code)?;
        if let Some(plans) = self.until(plans)? {
            if plans.len() != 1 {
                bail!(
                    "this account has several plans ({}): run `agy login`, pick one there, then \
                     store it with `remuda import NAME -p antigravity`",
                    plans.join(", ")
                );
            }
            self.run.say("1")?;
            self.until(|_| None::<()>)?;
        }
        let creds = read_json(&self.seat.file())?
            .and_then(signed_in)
            .with_context(|| format!("agy did not sign in: {}", self.run.last_words()))?;
        let identity = identity_of(&creds).context("agy saved a login that names no address")?;
        Ok(Login { creds, identity })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops;
    use crate::ops::testing::OFFLINE;
    use crate::store::Store;
    use std::os::unix::fs::PermissionsExt;

    /// Answers as `agy` 1.6.2 did against a mock of Google, and notes the
    /// arguments and home it ran with beside itself.
    const AGY: &str = r#"#!/bin/sh
d="$HOME/.gemini/antigravity-cli"
f="$d/antigravity-oauth-token-unified"
{ echo "args $*"; echo "home $HOME"; echo "ssh $SSH_TTY"; echo "bus $DBUS_SESSION_BUS_ADDRESS"; echo "update $AGY_CLI_DISABLE_AUTO_UPDATE"; } > "$0.ran"
save() {
  mkdir -p "$d"
  printf '{"token":{"access_token":"ya29.%s","token_type":"Bearer","refresh_token":"%s","expiry":"2030-01-01T01:00:00.5+01:00"},"auth_method":"consumer","unified":true,"id_token_email":"%s@example.com"%s}' "$1" "$2" "$3" "$4" > "$f.new"
  mv "$f.new" "$f"
  : > "$f-session"
}
case "$*" in
  "--no-server usage")
    [ -f "$f-session" ] || { echo "Error: Please sign in" >&2; exit 1; }
    grep -q 2020-01-01 "$f" || { echo "Error: not lapsed" >&2; exit 1; }
    case "$(cat "$f")" in
      *1//revoked*) echo "Error: Please sign in to view account usage." >&2; exit 1 ;;
      *1//quiet*) exit 1 ;;
      *1//stuck*) sleep 60 ;;
      *1//moved*) save renewed 1//moved Other ;;
      *1//lost*) save renewed "" lost ;;
      *) save renewed 1//kept Work ;;
    esac
    sleep 60 & echo $! > "$0.child"; wait ;;
  "login --no-browser")
    [ -f "$0.broken" ] && { echo "Error: no network" >&2; exit 1; }
    printf 'Open this URL in a browser to sign in with Google:\n\n  https://accounts.example/auth?state=s\n\nPaste the authorization code:\n'
    read -r code || exit 1
    case "$code" in
      4/one) printf '\nSelect a plan for work@example.com:\n  1. g1-pro-tier\nEnter plan number (1-1, or q to cancel): '
        read -r n; [ "$n" = 1 ] || exit 1; save fresh 1//new Work ',"tier_display_name":"g1-pro-tier"'; echo "Signed in" ;;
      4/two) printf '\nSelect a plan for work@example.com:\n  1. g1-pro-tier\n  2. standard-tier\nEnter plan number (1-2, or q to cancel): '
        read -r n; exit 1 ;;
      4/none) echo "Error: no plan found for this account" >&2; exit 1 ;;
      *) sleep 60 ;;
    esac ;;
  *) exit 2 ;;
esac
"#;

    struct Desk {
        tmp: tempfile::TempDir,
        ring: Arc<crate::keyring::testing::Fake>,
    }

    impl Desk {
        fn new() -> Self {
            let tmp = tempfile::tempdir().unwrap();
            let agy = tmp.path().join("agy");
            std::fs::write(&agy, AGY).unwrap();
            std::fs::set_permissions(&agy, std::fs::Permissions::from_mode(0o755)).unwrap();
            Desk {
                tmp,
                ring: Arc::default(),
            }
        }

        fn on_file(&self) -> Antigravity {
            let api = Api::local(&OFFLINE, Some(self.tmp.path().join("agy")));
            Antigravity::at(&self.tmp.path().join(".gemini"), api)
        }

        fn on_ring(&self) -> Antigravity {
            Antigravity {
                keyring: Some(self.ring.keyring()),
                ..self.on_file()
            }
        }

        fn noted(&self, what: &str) -> String {
            let ran = std::fs::read_to_string(self.tmp.path().join("agy.ran")).unwrap();
            let prefix = format!("{what} ");
            ran.lines()
                .find_map(|l| l.strip_prefix(&prefix))
                .unwrap_or_default()
                .to_owned()
        }

        fn in_ring(&self) -> Option<Value> {
            Some(serde_json::from_str(&self.ring.get()?).unwrap())
        }
    }

    fn login(name: &str) -> Value {
        json!({
            "token": {
                "access_token": format!("ya29.{name}"),
                "token_type": "Bearer",
                "refresh_token": format!("1//{name}"),
                "expiry": "2030-01-01T01:00:00.5+01:00",
            },
            "auth_method": "consumer",
            "unified": true,
            "id_token_email": format!("{name}@Example.com"),
        })
    }

    fn entry(name: &str) -> Entry {
        let creds = login(name);
        let identity = identity_of(&creds).unwrap();
        Entry::new("antigravity", name, creds, identity, 1)
    }

    #[test]
    fn a_login_names_its_account_expiry_and_plan() {
        let a = Desk::new().on_file();
        let mut creds = login("Work");
        assert_eq!(a.expires_at(&creds), Some(1_893_456_000_500));
        assert_eq!(a.plan(&creds), "-");
        creds["tier_display_name"] = json!("g1-pro-tier");
        assert_eq!(a.plan(&creds), "g1-pro-tier");
        let id = a.identify(&creds).unwrap();
        assert_eq!(id.account_id, "work@example.com");
        assert_eq!(id.email, "Work@Example.com");
        assert_eq!(a.live_identity(&creds).unwrap(), Some(id));
        assert_eq!(a.access_token(&creds), Some("ya29.Work"));
        assert_eq!(a.expires_at(&json!({"token": {"expiry": "soon"}})), None);
        assert!(a.portable() && a.signs_out());
    }

    #[test]
    fn google_names_the_account_of_a_login_that_does_not() {
        let mut server = mockito::Server::new();
        let asked = server
            .mock("GET", "/oauth2/v2/userinfo")
            .match_header("authorization", "Bearer ya29.work")
            .with_body(r#"{"id":"1","email":"Work@example.com"}"#)
            .create();
        let tmp = tempfile::tempdir().unwrap();
        let a = Antigravity::at(tmp.path(), Api::local(&server.url(), None));
        let mut creds = login("work");
        creds.as_object_mut().unwrap().remove("id_token_email");
        assert_eq!(a.live_identity(&creds).unwrap(), None);
        assert_eq!(a.identify(&creds).unwrap().account_id, "work@example.com");
        asked.assert();
        server.reset();
        let err = format!("{:#}", a.identify(&creds).unwrap_err());
        assert!(!err.contains("ya29"), "{err}");
    }

    #[test]
    fn the_keyring_is_read_before_the_file_and_only_with_its_marker() {
        let desk = Desk::new();
        let a = desk.on_ring();
        assert_eq!(a.live().unwrap(), None);
        write_json(&a.file(), &login("file")).unwrap();
        desk.ring.put(&login("ring").to_string());
        assert_eq!(a.live().unwrap(), None);
        mark(&a.file_marker()).unwrap();
        assert_eq!(a.live().unwrap(), Some(login("file")));
        assert!(desk.ring.calls.lock().unwrap().is_empty());
        mark(&a.ring_marker()).unwrap();
        assert_eq!(a.live().unwrap(), Some(login("ring")));
        *desk.ring.absent.lock().unwrap() = true;
        assert_eq!(a.live().unwrap(), Some(login("file")));
        *desk.ring.absent.lock().unwrap() = false;
        desk.ring.put("not json");
        let err = format!("{:#}", a.live().unwrap_err());
        assert!(err.contains("not valid JSON"), "{err}");
        desk.ring.put("{}");
        assert_eq!(a.live().unwrap(), Some(login("file")));
    }

    #[test]
    fn an_older_login_is_named_and_not_taken_for_none() {
        let a = Desk::new().on_file();
        assert_eq!(a.foreign_login().unwrap(), None);
        write_json(&a.dir().join(LEGACY_TOKEN), &login("old")).unwrap();
        assert!(a.foreign_login().unwrap().unwrap().contains("older agy"));
        a.install(&entry("new"), None).unwrap();
        assert_eq!(a.foreign_login().unwrap(), None);
    }

    #[test]
    fn a_switch_writes_the_keyring_the_file_and_both_markers() {
        let desk = Desk::new();
        let a = desk.on_ring();
        let store = Store::open(&desk.tmp.path().join("store"));
        for name in ["work", "perso"] {
            store.save(&entry(name)).unwrap();
        }
        a.install(&entry("work"), None).unwrap();
        assert_eq!(
            ops::sync_live(&store, &a).unwrap().active_name(),
            Some("work")
        );

        ops::switch(&store, &a, "perso", false).unwrap();

        assert_eq!(desk.in_ring(), Some(login("perso")));
        assert_eq!(read_json(&a.file()).unwrap(), Some(login("perso")));
        assert!(a.file_marker().exists() && a.ring_marker().exists());
        let mode = std::fs::metadata(a.file()).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn without_a_keyring_a_switch_leaves_its_marker_alone() {
        let desk = Desk::new();
        *desk.ring.absent.lock().unwrap() = true;
        let a = desk.on_ring();
        a.install(&entry("work"), None).unwrap();
        assert_eq!(a.live().unwrap(), Some(login("work")));
        assert!(a.file_marker().exists());
        assert!(!a.ring_marker().exists());
    }

    #[test]
    fn a_keyring_agy_reads_and_remuda_cannot_reach_refuses_a_switch_and_a_sign_out() {
        let desk = Desk::new();
        let mut a = desk.on_ring();
        a.install(&entry("work"), None).unwrap();
        *desk.ring.absent.lock().unwrap() = true;
        for (keyring, why) in [
            (desk.ring.keyring(), "does not answer"),
            (Keyring::NoTool, "secret-tool"),
        ] {
            a.keyring = Some(keyring);
            let err = a
                .install(&entry("perso"), Some(&login("work")))
                .unwrap_err()
                .to_string();
            assert!(err.contains(why), "{err}");
            let err = a.sign_out(&login("work")).unwrap_err().to_string();
            assert!(err.contains(why), "{err}");
            assert_eq!(read_json(&a.file()).unwrap(), Some(login("work")));
            assert!(a.file_marker().exists() && a.ring_marker().exists());
        }
        assert_eq!(desk.in_ring(), Some(login("work")));
    }

    #[test]
    fn a_keyring_that_stops_answering_mid_switch_is_said_to_hold_another_login() {
        let desk = Desk::new();
        let a = desk.on_ring();
        a.install(&entry("work"), None).unwrap();
        *desk.ring.quits.lock().unwrap() = true;
        let err = a.install(&entry("perso"), None).unwrap_err().to_string();
        assert!(err.contains("may hold two logins"), "{err}");
        assert_eq!(read_json(&a.file()).unwrap(), Some(login("work")));
    }

    #[test]
    fn a_file_agy_ignores_is_switched_to_like_any_other() {
        let desk = Desk::new();
        let a = desk.on_file();
        let store = Store::open(&desk.tmp.path().join("store"));
        store.save(&entry("work")).unwrap();
        write_json(&a.file(), &login("work")).unwrap();
        ops::switch(&store, &a, "work", false).unwrap();
        assert!(a.file_marker().exists());
        assert_eq!(a.live().unwrap(), Some(login("work")));
    }

    #[test]
    fn a_switch_undone_leaves_the_file_as_untrusted_as_it_was() {
        let desk = Desk::new();
        let a = desk.on_ring();
        write_json(&a.file(), &login("old")).unwrap();
        *desk.ring.refuses.lock().unwrap() = true;
        a.install(&entry("work"), None).unwrap_err();
        assert_eq!(read_json(&a.file()).unwrap(), Some(login("old")));
        assert!(!a.file_marker().exists());
        assert_eq!(a.live().unwrap(), None);
    }

    #[test]
    fn undoing_a_switch_spares_a_login_agy_saved_meanwhile() {
        let a = Desk::new().on_file();
        a.install(&entry("newer"), None).unwrap();
        for before in [Some("{}"), None] {
            a.put_back(before, false, None, &login("work")).unwrap();
            assert_eq!(a.live().unwrap(), Some(login("newer")));
        }
    }

    #[test]
    fn a_keyring_login_that_changes_under_a_switch_or_a_sign_out_is_kept() {
        let desk = Desk::new();
        let a = desk.on_ring();
        a.install(&entry("work"), None).unwrap();
        for sign_out in [false, true] {
            desk.ring.put(&login("work").to_string());
            *desk.ring.turns.lock().unwrap() = Some(login("newer").to_string());
            let err = match sign_out {
                true => a.sign_out(&login("work")),
                false => a.install(&entry("perso"), Some(&login("work"))),
            }
            .unwrap_err();
            assert!(err.is::<Changed>(), "{err:#}");
            assert_eq!(desk.in_ring(), Some(login("newer")));
            assert_eq!(read_json(&a.file()).unwrap(), Some(login("work")));
        }
    }

    #[test]
    fn a_sign_out_that_uncovers_another_login_names_and_records_it() {
        let desk = Desk::new();
        let a = desk.on_ring();
        let store = Store::open(&desk.tmp.path().join("store"));
        for name in ["work", "other"] {
            store.save(&entry(name)).unwrap();
        }
        a.install(&entry("work"), None).unwrap();
        write_json(&a.file(), &login("other")).unwrap();
        let said = ops::sign_out(&store, &a, false, crate::logbook::By::Cli).unwrap();
        assert!(said.contains("out of work"), "{said}");
        assert!(said.contains("goes on with other"), "{said}");
        assert_eq!(a.live().unwrap(), Some(login("other")));
        let last = inferfolio::usage::ledger::read(store.root())
            .unwrap()
            .into_iter()
            .rev()
            .find_map(|line| match line {
                inferfolio::usage::ledger::Entry::Live { account_id, .. } => Some(account_id),
                _ => None,
            });
        assert_eq!(last, Some(Some("other@example.com".to_owned())));
    }

    #[test]
    fn a_file_without_a_refresh_token_is_not_taken_for_the_same_login() {
        let desk = Desk::new();
        let a = desk.on_ring();
        let brief = |name: &str| {
            let mut creds = login(name);
            creds["token"]
                .as_object_mut()
                .unwrap()
                .remove("refresh_token");
            creds
        };
        a.install(&entry("work"), None).unwrap();
        desk.ring.put(&brief("work").to_string());
        write_json(&a.file(), &brief("other")).unwrap();
        a.sign_out(&brief("work")).unwrap();
        assert_eq!(a.live().unwrap(), Some(brief("other")));
    }

    #[test]
    fn a_login_that_changed_meanwhile_is_not_written_over() {
        let desk = Desk::new();
        let file = desk.on_file();
        file.install(&entry("newer"), None).unwrap();
        let err = file
            .install(&entry("work"), Some(&login("older")))
            .unwrap_err();
        assert!(err.is::<Changed>());
        assert!(file.sign_out(&login("older")).unwrap_err().is::<Changed>());
        assert_eq!(file.live().unwrap(), Some(login("newer")));

        let ring = desk.on_ring();
        mark(&ring.ring_marker()).unwrap();
        desk.ring.put(&login("ring").to_string());
        let err = ring
            .install(&entry("work"), Some(&login("newer")))
            .unwrap_err();
        assert!(err.is::<Changed>());
        assert_eq!(desk.in_ring(), Some(login("ring")));
        ring.install(&entry("work"), Some(&login("ring"))).unwrap();
        assert_eq!(ring.live().unwrap(), Some(login("work")));
    }

    #[test]
    fn a_keyring_that_refuses_the_switch_keeps_the_previous_login_everywhere() {
        let desk = Desk::new();
        let a = desk.on_ring();
        *desk.ring.refuses.lock().unwrap() = true;
        a.install(&entry("work"), None).unwrap_err();
        assert!(!a.file().exists());
        *desk.ring.refuses.lock().unwrap() = false;

        a.install(&entry("work"), None).unwrap();
        *desk.ring.refuses.lock().unwrap() = true;
        let err = a
            .install(&entry("perso"), Some(&login("work")))
            .unwrap_err();
        assert!(err.to_string().contains("refused"), "{err:#}");
        assert_eq!(read_json(&a.file()).unwrap(), Some(login("work")));
        assert_eq!(a.live().unwrap(), Some(login("work")));
    }

    #[test]
    fn a_keyring_nothing_here_can_reach_stops_the_switch() {
        let desk = Desk::new();
        let a = Antigravity {
            keyring: Some(Keyring::NoTool),
            ..desk.on_file()
        };
        let err = a.install(&entry("work"), None).unwrap_err().to_string();
        assert!(err.contains("secret-tool"), "{err}");
        assert!(!a.file().exists());
    }

    #[test]
    fn signing_out_clears_every_copy_of_that_login_and_no_other() {
        let desk = Desk::new();
        let file = desk.on_file();
        file.install(&entry("work"), None).unwrap();
        file.sign_out(&login("work")).unwrap();
        assert!(!file.file().exists() && !file.file_marker().exists());

        let ring = desk.on_ring();
        ring.install(&entry("work"), None).unwrap();
        ring.sign_out(&login("work")).unwrap();
        assert_eq!(desk.ring.get(), None);
        assert_eq!(ring.live().unwrap(), None);
        assert!(!ring.file().exists() && !ring.ring_marker().exists());

        ring.install(&entry("work"), None).unwrap();
        write_json(&ring.file(), &login("other")).unwrap();
        ring.sign_out(&login("work")).unwrap();
        assert_eq!(ring.live().unwrap(), Some(login("other")));
    }

    #[test]
    fn a_sign_out_cut_short_puts_the_keyring_back() {
        let desk = Desk::new();
        let a = desk.on_ring();
        a.install(&entry("work"), None).unwrap();
        std::fs::write(a.file(), "not json").unwrap();
        a.sign_out(&login("work")).unwrap_err();
        assert_eq!(a.live().unwrap(), Some(login("work")));
    }

    #[test]
    fn agy_renews_a_private_copy_and_leaves_nothing_behind() {
        let desk = Desk::new();
        let a = desk.on_ring();
        a.install(&entry("live"), None).unwrap();
        let mut creds = login("Work");
        creds["tier_display_name"] = json!("g1-pro-tier");

        let account = a.refresh(&mut creds).unwrap();

        assert_eq!(account.as_deref(), Some("work@example.com"));
        assert_eq!(a.access_token(&creds), Some("ya29.renewed"));
        assert_eq!(a.refresh_token(&creds), Some("1//kept"));
        assert_eq!(a.plan(&creds), "g1-pro-tier");
        assert_eq!(a.live().unwrap(), Some(login("live")));
        assert_eq!(desk.noted("ssh"), "remuda");
        assert_eq!(desk.noted("bus"), "");
        assert_eq!(desk.noted("update"), "1");
        let home = desk.noted("home");
        assert!(home.contains("remuda-agy-"), "{home}");
        assert!(!Path::new(&home).exists());
        if let Ok(pid) = std::fs::read_to_string(desk.tmp.path().join("agy.child")) {
            let pid: i32 = pid.trim().parse().unwrap();
            let until = Instant::now() + Duration::from_secs(5);
            // SAFETY: signal 0 only asks whether the process exists.
            while unsafe { libc::kill(pid, 0) } == 0 && Instant::now() < until {
                let stat = std::fs::read_to_string(format!("/proc/{pid}/stat"));
                if stat.is_ok_and(|s| s.contains(") Z ")) {
                    break;
                }
                std::thread::sleep(PAUSE);
            }
            assert!(Instant::now() < until, "agy's child {pid} is still running");
        }
    }

    #[test]
    fn a_login_agy_cannot_renew_is_left_as_it_was() {
        let desk = Desk::new();
        let mut a = desk.on_file();
        for (name, why) in [
            ("revoked", "Please sign in to view account usage."),
            ("quiet", "it said nothing"),
            ("lost", "without keeping its refresh token"),
        ] {
            let mut creds = login(name);
            let err = a.refresh(&mut creds).unwrap_err().to_string();
            assert!(err.contains(why), "{name}: {err}");
            assert_eq!(creds, login(name));
        }
        a.api.wait = Duration::from_millis(300);
        let err = a.refresh(&mut login("stuck")).unwrap_err().to_string();
        assert!(err.contains("within"), "{err}");
        a.api.agy = None;
        let err = a.refresh(&mut login("work")).unwrap_err().to_string();
        assert!(err.contains("agy is not installed"), "{err}");
    }

    #[test]
    fn a_renewal_that_answers_for_another_account_is_set_aside() {
        let desk = Desk::new();
        let a = desk.on_file();
        let store = Store::open(&desk.tmp.path().join("store"));
        let mut moved = entry("moved");
        store.save(&moved).unwrap();
        let err = ops::refresh_saved(&store, &a, &mut moved)
            .unwrap_err()
            .to_string();
        assert!(err.contains("account other@example.com"), "{err}");
        let kept = store.get("antigravity", "moved").unwrap().unwrap();
        assert_eq!(kept.creds, login("moved"));
    }

    #[test]
    fn a_sign_in_goes_through_agy_and_takes_the_only_plan() {
        let desk = Desk::new();
        let a = desk.on_file();
        let pending = a.begin_login(false).unwrap();
        assert_eq!(pending.url(), "https://accounts.example/auth?state=s");
        assert!(pending.needs_code() && !pending.local_only());
        let home = desk.noted("home");
        assert!(Path::new(&home).exists());
        let done = pending.finish(Some(" 4/one\n")).unwrap();
        assert_eq!(done.identity.account_id, "work@example.com");
        assert_eq!(a.access_token(&done.creds), Some("ya29.fresh"));
        assert_eq!(a.plan(&done.creds), "g1-pro-tier");
        assert_eq!(a.live().unwrap(), None);
        assert!(!Path::new(&home).exists());
    }

    #[test]
    fn a_sign_in_agy_does_not_finish_says_why() {
        let desk = Desk::new();
        let a = desk.on_file();
        for (code, why) in [
            ("4/none", "no plan found for this account"),
            ("4/two", "several plans (g1-pro-tier, standard-tier)"),
            (" ", "no code was pasted"),
        ] {
            let pending = a.begin_login(true).unwrap();
            let err = pending.finish(Some(code)).err().unwrap().to_string();
            assert!(err.contains(why), "{code}: {err}");
        }
        let pending = a.begin_login(true).unwrap();
        pending.canceller()();
        let err = pending.finish(Some("4/slow")).err().unwrap().to_string();
        assert!(err.contains("cancelled"), "{err}");

        std::fs::write(desk.tmp.path().join("agy.broken"), "").unwrap();
        let err = a.begin_login(true).err().unwrap().to_string();
        assert!(err.contains("no network"), "{err}");
    }

    #[test]
    fn a_link_is_taken_once_its_line_is_whole() {
        assert_eq!(sign_in_url("Open:\n  https://a.example/x?y"), None);
        assert_eq!(
            sign_in_url("Open:\n  https://a.example/x?y=1\n").as_deref(),
            Some("https://a.example/x?y=1")
        );
        assert_eq!(plans("Select a plan for a. b:\n  1. x\n"), None);
    }
}
