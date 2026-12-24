//! The password that opens the page from another machine, the sessions it
//! opened, and how fast it can be guessed.

use std::collections::HashMap;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow, bail};
use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::{Algorithm, Argon2, Params, Version};
use serde::{Deserialize, Serialize};

use crate::{fsx, pkce};

pub const SHORTEST: usize = 12;
const LONGEST: usize = 1024;

/// How long a browser stays signed in after it last opened the page.
pub const SESSION_FOR: Duration = Duration::from_secs(90 * 24 * 3600);
const RENEW_AFTER_MS: i64 = 24 * 3_600_000;
const MOST_SESSIONS: usize = 64;

#[derive(Default, Serialize, Deserialize)]
struct Stored {
    #[serde(default)]
    password: Option<String>,
    #[serde(default)]
    sessions: Vec<Session>,
}

#[derive(Serialize, Deserialize)]
struct Session {
    /// The SHA-256 of the cookie, whose 256 random bits need no slow hash.
    hash: String,
    renewed: i64,
}

impl Session {
    fn lives(&self, now: i64) -> bool {
        now.saturating_sub(self.renewed) < SESSION_FOR.as_millis() as i64
    }
}

/// The private file holding the password's hash and the sessions' hashes.
pub struct File {
    path: PathBuf,
    lock: PathBuf,
}

/// A password that matched, and the hash it matched, so a session is only
/// opened for the password still in force.
pub struct Verified(String);

fn hasher() -> Argon2<'static> {
    Argon2::new(Algorithm::Argon2id, Version::V0x13, Params::DEFAULT)
}

fn acceptable(password: &str) -> Result<()> {
    if password.chars().count() < SHORTEST {
        bail!(
            "the password needs at least {SHORTEST} characters: it gives full control of every login"
        );
    }
    if password.len() > LONGEST {
        bail!("the password is longer than {LONGEST} bytes");
    }
    Ok(())
}

impl File {
    pub fn at(store: &Path) -> Self {
        File {
            path: store.join(".remote-auth.json"),
            lock: store.join(".remote-auth.lock"),
        }
    }

    fn read(&self) -> Result<Stored> {
        let Some(v) = fsx::read_json(&self.path)? else {
            return Ok(Stored::default());
        };
        // serde's message would quote the value, which can be a hash.
        serde_json::from_value(v)
            .map_err(|_| anyhow!("{} is not a password file", self.path.display()))
    }

    fn write(&self, stored: &Stored) -> Result<()> {
        fsx::write_json(&self.path, &serde_json::to_value(stored)?)
    }

    fn edit<T>(&self, change: impl FnOnce(&mut Stored) -> Result<T>) -> Result<T> {
        let _lock = fsx::lock_file(&self.lock)?;
        let mut stored = self.read()?;
        let done = change(&mut stored)?;
        let now = fsx::now_ms();
        stored.sessions.retain(|s| s.lives(now));
        self.write(&stored)?;
        Ok(done)
    }

    pub fn has_password(&self) -> Result<bool> {
        Ok(self.read()?.password.is_some())
    }

    /// Replaces the password and ends every session but `keep`.
    pub fn set_password(&self, password: &str, keep: Option<&str>) -> Result<()> {
        acceptable(password)?;
        let hash = hash(password)?;
        let _lock = fsx::lock_file(&self.lock)?;
        // A file that cannot be read holds nothing a new password needs, and
        // setting one is how its owner gets back in.
        let mut stored = self.read().unwrap_or_default();
        stored.password = Some(hash);
        stored.sessions.retain(|s| Some(s.hash.as_str()) == keep);
        self.write(&stored)
    }

    pub fn verify(&self, password: &str) -> Result<Option<Verified>> {
        let Some(hash) = self.read()?.password else {
            return Ok(None);
        };
        if password.len() > LONGEST {
            return Ok(None);
        }
        let parsed = PasswordHash::new(&hash)
            .map_err(|_| anyhow!("{} holds no usable password", self.path.display()))?;
        let matches = hasher()
            .verify_password(password.as_bytes(), &parsed)
            .is_ok();
        Ok(matches.then(|| Verified(hash.clone())))
    }

    /// The new session's secret, for the browser's cookie.
    pub fn open_session(&self, verified: &Verified) -> Result<String> {
        let secret = pkce::random()?;
        let session = Session {
            hash: pkce::challenge(&secret),
            renewed: fsx::now_ms(),
        };
        self.edit(|s| {
            if s.password.as_ref() != Some(&verified.0) {
                bail!("the password has just changed; sign in with the new one");
            }
            s.sessions.push(session);
            let extra = s.sessions.len().saturating_sub(MOST_SESSIONS);
            s.sessions.drain(..extra);
            Ok(())
        })?;
        Ok(secret)
    }

    /// The live session a cookie's secret opens, by its hash.
    pub fn session(&self, secret: &str) -> Option<String> {
        let hash = pkce::challenge(secret);
        let now = fsx::now_ms();
        let stored = self.read().ok()?;
        stored.password.as_ref()?;
        stored
            .sessions
            .iter()
            .any(|s| s.hash == hash && s.lives(now))
            .then_some(hash)
    }

    pub fn sessions(&self) -> usize {
        let now = fsx::now_ms();
        self.read()
            .map(|s| s.sessions.iter().filter(|s| s.lives(now)).count())
            .unwrap_or(0)
    }

    /// Starts the session's time over, at most once a day; true when it did.
    pub fn renew(&self, hash: &str) -> Result<bool> {
        let now = fsx::now_ms();
        let due = |s: &Session| s.hash == hash && now.saturating_sub(s.renewed) >= RENEW_AFTER_MS;
        if !self.read()?.sessions.iter().any(due) {
            return Ok(false);
        }
        self.edit(|s| {
            for session in s.sessions.iter_mut().filter(|s| s.hash == hash) {
                session.renewed = now;
            }
            Ok(true)
        })
    }

    pub fn end_session(&self, hash: &str) -> Result<()> {
        self.edit(|s| {
            s.sessions.retain(|s| s.hash != hash);
            Ok(())
        })
    }

    pub fn end_sessions(&self) -> Result<()> {
        if self.read()?.sessions.is_empty() {
            return Ok(());
        }
        self.edit(|s| {
            s.sessions.clear();
            Ok(())
        })
    }
}

fn hash(password: &str) -> Result<String> {
    let salt = SaltString::encode_b64(pkce::uuid()?.as_bytes())
        .map_err(|e| anyhow!("could not make a salt: {e}"))?;
    Ok(hasher()
        .hash_password(password.as_bytes(), &salt)
        .map_err(|e| anyhow!("could not hash the password: {e}"))?
        .to_string())
}

/// Who tries a password. The holder of today's token is counted apart from
/// everyone else, so no visitor can use up their tries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Source {
    Owner,
    From(Option<IpAddr>),
}

/// An IPv6 network hands each machine a /64 to pick addresses from.
fn network(ip: IpAddr) -> IpAddr {
    match ip.to_canonical() {
        IpAddr::V6(v6) => {
            let mut octets = v6.octets();
            octets[8..].fill(0);
            IpAddr::from(octets)
        }
        v4 => v4,
    }
}

const FREE: u32 = 5;
const LONGEST_WAIT: Duration = Duration::from_secs(15 * 60);
/// Tries from everywhere together, for a guesser with many addresses.
const FREE_TOGETHER: u32 = 50;
const LONGEST_TOGETHER: Duration = Duration::from_secs(30);
const FORGET_AFTER: Duration = Duration::from_secs(3600);
const MOST_SOURCES: usize = 1024;

#[derive(Clone, Copy)]
struct Tries {
    wrong: u32,
    last: Instant,
}

impl Tries {
    fn wait(&self, now: Instant, free: u32, longest: Duration) -> Duration {
        let Some(past) = self.wrong.checked_sub(free) else {
            return Duration::ZERO;
        };
        let hold = Duration::from_secs(5u64 << past.min(16)).min(longest);
        hold.saturating_sub(now.saturating_duration_since(self.last))
    }

    fn stale(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.last) >= FORGET_AFTER
    }
}

#[derive(Default)]
pub struct Throttle {
    by: HashMap<Source, Tries>,
    together: Option<Tries>,
}

impl Throttle {
    fn key(source: Source) -> Source {
        match source {
            Source::From(Some(ip)) => Source::From(Some(network(ip))),
            other => other,
        }
    }

    /// How long `source` has to wait before its next try, if it does.
    pub fn wait(&self, source: Source, now: Instant) -> Option<Duration> {
        let own = self
            .by
            .get(&Self::key(source))
            .filter(|t| !t.stale(now))
            .map_or(Duration::ZERO, |t| t.wait(now, FREE, LONGEST_WAIT));
        let together = self
            .together
            .filter(|t| source != Source::Owner && !t.stale(now))
            .map_or(Duration::ZERO, |t| {
                t.wait(now, FREE_TOGETHER, LONGEST_TOGETHER)
            });
        Some(own.max(together)).filter(|d| !d.is_zero())
    }

    pub fn wrong(&mut self, source: Source, now: Instant) {
        self.by.retain(|_, t| !t.stale(now));
        let key = Self::key(source);
        if self.by.len() >= MOST_SOURCES
            && !self.by.contains_key(&key)
            && let Some(oldest) = self.by.iter().min_by_key(|(_, t)| t.last).map(|(k, _)| *k)
        {
            self.by.remove(&oldest);
        }
        let again = |t: Option<Tries>| Tries {
            wrong: t
                .filter(|t| !t.stale(now))
                .map_or(1, |t| t.wrong.saturating_add(1)),
            last: now,
        };
        let own = again(self.by.get(&key).copied());
        self.by.insert(key, own);
        if source != Source::Owner {
            self.together = Some(again(self.together));
        }
    }

    pub fn right(&mut self, source: Source) {
        self.by.remove(&Self::key(source));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PASSWORD: &str = "correct horse battery";

    fn file() -> (tempfile::TempDir, File) {
        let tmp = tempfile::tempdir().unwrap();
        let f = File::at(tmp.path());
        (tmp, f)
    }

    fn text(tmp: &tempfile::TempDir) -> String {
        std::fs::read_to_string(tmp.path().join(".remote-auth.json")).unwrap()
    }

    #[test]
    fn only_a_salted_slow_hash_is_kept_in_a_private_file() {
        let (tmp, f) = file();
        assert!(!f.has_password().unwrap());
        assert!(f.verify("").unwrap().is_none());
        f.set_password(PASSWORD, None).unwrap();
        let first = text(&tmp);
        assert!(first.contains("$argon2id$"), "{first}");
        assert!(!first.contains(PASSWORD));
        f.set_password(PASSWORD, None).unwrap();
        assert_ne!(first, text(&tmp), "the salt is reused");
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(tmp.path().join(".remote-auth.json"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);

        assert!(f.verify(PASSWORD).unwrap().is_some());
        assert!(f.verify("correct horse batterz").unwrap().is_none());
        assert!(f.verify(&"x".repeat(5000)).unwrap().is_none());
    }

    #[test]
    fn a_short_or_endless_password_is_refused() {
        let (_tmp, f) = file();
        let e = f.set_password("elevenchars", None).unwrap_err().to_string();
        assert!(
            e.contains("12 characters") && !e.contains("elevenchars"),
            "{e}"
        );
        assert!(f.set_password(&"x".repeat(1025), None).is_err());
        assert!(!f.has_password().unwrap());
    }

    #[test]
    fn a_session_outlives_the_process_and_its_secret_is_not_on_disk() {
        let (tmp, f) = file();
        f.set_password(PASSWORD, None).unwrap();
        let secret = f
            .open_session(&f.verify(PASSWORD).unwrap().unwrap())
            .unwrap();
        assert!(!text(&tmp).contains(&secret));

        let again = File::at(tmp.path());
        let hash = again.session(&secret).unwrap();
        assert_eq!(again.sessions(), 1);
        assert_eq!(again.session(&hash), None, "the stored hash is no cookie");
        again.end_session(&hash).unwrap();
        assert_eq!(f.session(&secret), None);
    }

    #[test]
    fn a_new_password_ends_every_session_but_the_one_that_set_it() {
        let (_tmp, f) = file();
        f.set_password(PASSWORD, None).unwrap();
        let v = f.verify(PASSWORD).unwrap().unwrap();
        let (mine, other) = (f.open_session(&v).unwrap(), f.open_session(&v).unwrap());
        let keep = f.session(&mine).unwrap();
        f.set_password("another long password", Some(&keep))
            .unwrap();
        assert!(f.session(&mine).is_some());
        assert_eq!(f.session(&other), None);
        let e = f.open_session(&v).unwrap_err().to_string();
        assert!(e.contains("just changed"), "{e}");
        f.end_sessions().unwrap();
        assert_eq!(f.session(&mine), None);
    }

    #[test]
    fn a_session_ends_when_its_browser_stays_away_and_is_renewed_when_it_does_not() {
        let (tmp, f) = file();
        f.set_password(PASSWORD, None).unwrap();
        let secret = f
            .open_session(&f.verify(PASSWORD).unwrap().unwrap())
            .unwrap();
        let hash = f.session(&secret).unwrap();
        assert!(!f.renew(&hash).unwrap());
        let age = |ms: i64| {
            let mut s = f.read().unwrap();
            s.sessions[0].renewed = fsx::now_ms() - ms;
            f.write(&s).unwrap();
        };
        age(2 * RENEW_AFTER_MS);
        assert!(f.renew(&hash).unwrap());
        assert!(!f.renew(&hash).unwrap());
        age(SESSION_FOR.as_millis() as i64);
        assert_eq!(f.session(&secret), None);
        assert_eq!(f.sessions(), 0);
        assert!(tmp.path().exists());
    }

    #[test]
    fn an_unreadable_file_never_quotes_itself_and_a_new_password_replaces_it() {
        let (tmp, f) = file();
        std::fs::write(
            tmp.path().join(".remote-auth.json"),
            r#"{"password":["s3cret"]}"#,
        )
        .unwrap();
        let e = format!("{:#}", f.has_password().unwrap_err());
        assert!(
            e.contains("not a password file") && !e.contains("s3cret"),
            "{e}"
        );
        assert_eq!(f.session("x"), None);
        f.set_password(PASSWORD, None).unwrap();
        assert!(f.verify(PASSWORD).unwrap().is_some());
    }

    #[test]
    fn wrong_passwords_slow_their_source_down_and_no_one_elses() {
        let mut t = Throttle::default();
        let now = Instant::now();
        let from = |s: &str| Source::From(Some(s.parse().unwrap()));
        let guesser = from("100.64.0.5");
        for _ in 0..FREE {
            assert_eq!(t.wait(guesser, now), None);
            t.wrong(guesser, now);
        }
        assert_eq!(t.wait(guesser, now), Some(Duration::from_secs(5)));
        t.wrong(guesser, now);
        assert_eq!(t.wait(guesser, now), Some(Duration::from_secs(10)));
        assert_eq!(t.wait(guesser, now + Duration::from_secs(10)), None);
        for _ in 0..10 {
            t.wrong(guesser, now);
        }
        assert_eq!(t.wait(guesser, now), Some(LONGEST_WAIT));
        assert_eq!(t.wait(from("100.64.0.6"), now), None);
        assert_eq!(t.wait(guesser, now + FORGET_AFTER), None);
        t.right(guesser);
        assert_eq!(t.wait(guesser, now), None);

        let v6 = from("2001:db8::1");
        for _ in 0..FREE {
            t.wrong(v6, now);
        }
        assert!(t.wait(from("2001:db8::ffff:2"), now).is_some());
        assert_eq!(t.wait(from("2001:db8:0:1::1"), now), None);
    }

    #[test]
    fn many_sources_are_slowed_together_but_never_the_owner() {
        let mut t = Throttle::default();
        let now = Instant::now();
        for i in 0..3000u32 {
            t.wrong(Source::From(Some(IpAddr::from(i.to_be_bytes()))), now);
        }
        assert!(t.by.len() <= MOST_SOURCES);
        let fresh = Source::From(Some("203.0.113.9".parse().unwrap()));
        assert_eq!(t.wait(fresh, now), Some(LONGEST_TOGETHER));
        assert_eq!(t.wait(Source::Owner, now), None);
        t.wrong(Source::Owner, now);
        assert_eq!(t.wait(Source::Owner, now), None);
    }
}
