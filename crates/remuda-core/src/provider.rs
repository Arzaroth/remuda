use anyhow::{Result, bail};
use serde_json::Value;

use crate::store::Entry;

/// The session ids a CLI process (`pid`, started at `start` clock ticks) has
/// run in the directory it was given, as far as its files say now. Only files
/// written after the last argument can hold news.
pub type SessionsOf = fn(&std::path::Path, u32, u64, std::time::SystemTime) -> Vec<String>;

#[derive(Debug, Clone, PartialEq)]
pub struct Identity {
    pub account_id: String,
    pub email: String,
    /// Written back into the CLI's own config on a switch: Claude's
    /// `oauthAccount`. None for a CLI that keeps no such block.
    pub oauth_account: Option<Value>,
}

pub struct Login {
    pub creds: Value,
    pub identity: Identity,
}

/// An answer a sign-in asks for beside the code, stored under `name`: one of
/// `choices`, the first by default, or free text that may be left out when
/// there are none.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct Field {
    pub name: &'static str,
    pub label: &'static str,
    pub choices: &'static [&'static str],
}

/// How `remuda run` starts a CLI on a login of its own: the command, the
/// variable that moves its files, and what of them a session does not share.
pub struct RunSpec {
    pub command: &'static str,
    pub var: &'static str,
    /// The CLI's own directory, whose entries a session links to.
    pub dir: std::path::PathBuf,
    /// Variables that would send the CLI to a login outside `dir`. A session
    /// runs without them.
    pub unset: &'static [&'static str],
    /// Files a session starts from a copy of, without the login's keys, and
    /// whose other keys it merges back when it ends.
    pub copied: Vec<Copied>,
    /// Names in the CLI's directory a session neither links nor copies. One
    /// ending in `*` covers every name it starts.
    pub private: &'static [&'static str],
}

pub struct Copied {
    pub from: std::path::PathBuf,
    pub name: &'static str,
    pub login_keys: &'static [&'static str],
}

/// A sign-in the browser has been sent to. Claude's ends with a callback or a
/// pasted code, Codex's with a callback or a device code.
pub trait PendingLogin: Send {
    fn url(&self) -> &str;
    fn needs_code(&self) -> bool;
    fn finish(self: Box<Self>, code: Option<&str>) -> Result<Login>;
    /// What `finish` takes, when `needs_code`.
    fn asks_for(&self) -> &'static str {
        "the code the page shows"
    }
    /// What `finish_with` takes beside the code.
    fn fields(&self) -> Vec<Field> {
        Vec::new()
    }
    /// `finish`, with the answers to `fields` by name.
    fn finish_with(
        self: Box<Self>,
        code: Option<&str>,
        _answers: &serde_json::Map<String, Value>,
    ) -> Result<Login> {
        self.finish(code)
    }
    /// Stops a `finish` that is still waiting, from another thread.
    fn canceller(&self) -> Box<dyn Fn() + Send + Sync> {
        Box::new(|| {})
    }
    /// The code to type on the page `url` opens, when the address does not
    /// carry it.
    fn user_code(&self) -> Option<&str> {
        None
    }
    /// The browser must be on this machine: it calls back to a local port.
    fn local_only(&self) -> bool {
        false
    }
}

/// The usage endpoint answered 429, so which resets there are is unknown.
#[derive(Debug)]
pub struct UsageRateLimited;

impl std::fmt::Display for UsageRateLimited {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("usage endpoint answered 429 Too Many Requests")
    }
}

impl std::error::Error for UsageRateLimited {}

/// A banked reset already read from somewhere, and what spending it records.
#[derive(Debug, Clone, PartialEq)]
pub struct KnownGrant {
    pub id: String,
    pub reset: crate::logbook::Reset,
}

/// One coding CLI whose login remuda keeps copies of. `creds` is always the
/// store's shape for that CLI: the part of its credential file that belongs to
/// the login.
pub trait Provider: Send + Sync {
    /// Store directory name. Use one or more lowercase ASCII letters.
    fn id(&self) -> &'static str;
    fn name(&self) -> &'static str;
    /// The directory the CLI keeps its login in, as this process resolves it.
    fn home(&self) -> std::path::PathBuf;
    fn access_token<'a>(&self, creds: &'a Value) -> Option<&'a str>;
    fn refresh_token<'a>(&self, creds: &'a Value) -> Option<&'a str>;
    fn expires_at(&self, creds: &Value) -> Option<i64>;
    fn refresh_expires_at(&self, _creds: &Value) -> Option<i64> {
        None
    }
    /// False for a credential that never expires and has nothing to refresh.
    fn renews(&self) -> bool {
        true
    }
    /// Its tokens work from two machines at once, so another machine can be
    /// given a copy rather than a sign-in of its own: nothing to refresh, or a
    /// refresh that does not spend the refresh token.
    fn portable(&self) -> bool {
        !self.renews()
    }
    /// The line a shell evaluates to use `entry`, for a CLI that reads its
    /// login from the environment.
    fn env_line(&self, _entry: &Entry) -> Result<String> {
        anyhow::bail!(
            "{} does not read its login from the environment",
            self.name()
        )
    }
    fn plan(&self, creds: &Value) -> String;
    /// The login the CLI is signed into, or None when it is signed out.
    fn live(&self) -> Result<Option<Value>>;
    /// The stored credential once the live login, read as `live`, is synced
    /// into it, or once a sign-in of the same account replaces it.
    fn synced(&self, _stored: &Value, live: Value) -> Value {
        live
    }
    /// A login the CLI holds that `live` does not return because it cannot be
    /// stored, described for the user.
    fn foreign_login(&self) -> Result<Option<String>> {
        Ok(None)
    }
    /// Who the CLI's own files say that login belongs to, without asking the
    /// provider.
    fn live_identity(&self, creds: &Value) -> Result<Option<Identity>>;
    /// Whose tokens these are, according to the tokens or the provider rather
    /// than to a file that can be out of step with them.
    fn identify(&self, creds: &Value) -> Result<Identity>;
    /// Makes `entry` the live login, but only while the live login is still
    /// `outgoing` (store shape); otherwise fails with [`crate::fsx::Changed`]
    /// and writes nothing. `None` replaces whatever is there.
    fn install(&self, entry: &Entry, outgoing: Option<&Value>) -> Result<()>;
    fn signs_out(&self) -> bool {
        false
    }
    /// Takes the login out of the CLI's files and leaves the rest, but only
    /// while the live login is still `outgoing` (store shape); otherwise fails
    /// with [`crate::fsx::Changed`] and writes nothing.
    fn sign_out(&self, _outgoing: &Value) -> Result<()> {
        anyhow::bail!("remuda does not sign {} out", self.name())
    }
    /// The file the live login is read from. Its mtime dates a login that
    /// changed outside remuda, which remuda only notices later.
    fn live_file(&self) -> Option<std::path::PathBuf> {
        None
    }
    /// A lock other tools that rewrite the live login take too, held across a
    /// switch's last read and its write.
    fn lock_live(&self) -> Result<Option<std::fs::File>> {
        Ok(None)
    }
    /// The processes whose running sessions a switch made unattended must
    /// wait out, because they keep the old login and would write it back.
    fn sessions(&self) -> &'static [&'static str] {
        &[]
    }
    /// Returns the account id the token endpoint answered for, when it says.
    fn refresh(&self, creds: &mut Value) -> Result<Option<String>>;
    /// Re-reads the plan the account is on now into `creds`, for a CLI that
    /// records it beside the tokens and never reads it again itself, and says
    /// whose account answered. None for a CLI that keeps no plan.
    fn replan(&self, _creds: &mut Value) -> Result<Option<Identity>> {
        Ok(None)
    }
    /// How to read which sessions a CLI process started at a start time is
    /// has run, from the directory a `remuda run` gave it, for a CLI whose
    /// transcripts name a session but no login.
    fn run_sessions(&self) -> Option<SessionsOf> {
        None
    }
    /// The stored credential once a `remuda run` session that ended with
    /// `ended` is read back: what a session never held stays as stored.
    fn after_session(&self, _stored: &Value, ended: Value) -> Value {
        ended
    }
    /// None for a CLI `remuda run` cannot point at a directory of its own.
    fn run_spec(&self) -> Option<RunSpec> {
        None
    }
    /// Takes the refresh token out of `creds`, for a session that must leave
    /// renewal to the CLI's own login. False when there is no login to take
    /// it from.
    fn access_only(&self, _creds: &mut Value) -> bool {
        false
    }
    /// The release of the CLI its sign-in was read out of.
    fn mirrors(&self) -> Option<&'static str> {
        None
    }
    /// The same provider with the CLI's files under `dir`, as a `remuda run`
    /// session sees them.
    fn relocated(&self, _dir: &std::path::Path) -> Option<Box<dyn Provider>> {
        None
    }
    /// What the CLI holds of a file a `remuda run` session copies, read
    /// where it keeps it.
    fn read_copied(&self, c: &Copied) -> Result<Option<Value>> {
        crate::fsx::read_json(&c.from)
    }
    /// Edits a copied file where the CLI keeps it, as
    /// [`crate::fsx::update_json`] does.
    fn update_copied(&self, c: &Copied, edit: &dyn Fn(&mut Value) -> Result<()>) -> Result<()> {
        crate::fsx::update_json(&c.from, edit)
    }
    /// Removes what the CLI keeps for its directory outside it, once a
    /// `remuda run` session there is over.
    fn forget_outside(&self) -> Result<()> {
        Ok(())
    }
    /// Spends one of the login's banked usage-limit resets.
    fn redeem_reset(&self, _entry: &Entry, _kind: Option<&str>) -> Result<String> {
        bail!("{} has no banked resets", self.name())
    }
    /// As above, including the grant and readings when the provider confirms a
    /// reset. Fails with [`UsageRateLimited`] when it could not ask which
    /// resets there are.
    fn redeem_reset_with_details(
        &self,
        entry: &Entry,
        kind: Option<&str>,
    ) -> Result<(String, Option<crate::logbook::Reset>)> {
        self.redeem_reset(entry, kind)
            .map(|message| (message, None))
    }
    /// Spends the reset `grant` names, without asking which ones there are.
    fn redeem_grant(
        &self,
        _entry: &Entry,
        _grant: &KnownGrant,
    ) -> Result<(String, Option<crate::logbook::Reset>)> {
        bail!("{} has no banked resets", self.name())
    }
    /// `paste` asks for a sign-in the browser can finish from anywhere rather
    /// than through a callback to this machine, where the CLI offers one: a
    /// code to paste back, or a device code to type in.
    fn begin_login(&self, paste: bool) -> Result<Box<dyn PendingLogin>>;
}
