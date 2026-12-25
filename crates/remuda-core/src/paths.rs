use std::env;
use std::path::PathBuf;

pub fn home() -> PathBuf {
    env::var_os("HOME").map(PathBuf::from).unwrap_or_default()
}

/// Set by `remuda run` beside the variable it points at the session's
/// directory, to what that variable was outside: a remuda started from
/// inside the session acts on the CLI's own files, never the session's.
pub fn outer(var: &str) -> String {
    format!("REMUDA_OUTER_{var}")
}

/// A directory named relative to where remuda was started means something
/// else from anywhere else, the refresh timer included.
pub fn var_dir(name: &str) -> Option<PathBuf> {
    let value = env::var_os(outer(name)).or_else(|| env::var_os(name));
    let dir = PathBuf::from(value.filter(|v| !v.is_empty())?);
    Some(std::path::absolute(&dir).unwrap_or(dir))
}

fn claude_config_dir() -> Option<PathBuf> {
    var_dir("CLAUDE_CONFIG_DIR")
}

pub fn claude_credentials() -> PathBuf {
    claude_config_dir()
        .unwrap_or_else(|| home().join(".claude"))
        .join(".credentials.json")
}

/// The Keychain item Claude Code keeps its login in on macOS, named after
/// `CLAUDE_CONFIG_DIR` as it was given.
pub fn claude_keychain_service() -> String {
    let given = env::var(outer("CLAUDE_CONFIG_DIR"))
        .or_else(|_| env::var("CLAUDE_CONFIG_DIR"))
        .ok();
    crate::keychain::service(given.as_deref().map(str::trim).filter(|d| !d.is_empty()))
}

pub fn claude_settings() -> PathBuf {
    claude_config_dir()
        .unwrap_or_else(|| home().join(".claude"))
        .join("settings.json")
}

pub fn claude_config() -> PathBuf {
    match claude_config_dir() {
        Some(dir) => dir.join(".claude.json"),
        None => home().join(".claude.json"),
    }
}

pub fn codex_auth() -> PathBuf {
    var_dir("CODEX_HOME")
        .unwrap_or_else(|| home().join(".codex"))
        .join("auth.json")
}

/// `GROK_AUTH_PATH` names the file itself; `GROK_HOME` its directory.
pub fn grok_auth() -> PathBuf {
    if let Some(file) = var_dir("GROK_AUTH_PATH") {
        return file;
    }
    grok_home().join("auth.json")
}

/// The grok CLI's own directory, which `GROK_AUTH_PATH` does not move.
pub fn grok_home() -> PathBuf {
    var_dir("GROK_HOME").unwrap_or_else(|| home().join(".grok"))
}

/// `agy` keeps its files here and reads no variable that moves them.
pub fn gemini_home() -> PathBuf {
    home().join(".gemini")
}

/// The Kimi Code CLI's home: `KIMI_CODE_HOME`, else `~/.kimi-code`.
pub fn kimi_home() -> PathBuf {
    var_dir("KIMI_CODE_HOME").unwrap_or_else(|| home().join(".kimi-code"))
}

/// cursor-agent's login: `$XDG_CONFIG_HOME/cursor/auth.json`. Its
/// `CURSOR_CONFIG_DIR` moves its settings, not this file.
pub fn cursor_auth() -> PathBuf {
    config_home().join("cursor/auth.json")
}

fn opencode_data() -> PathBuf {
    var_dir("XDG_DATA_HOME")
        .unwrap_or_else(|| home().join(".local/share"))
        .join("opencode")
}

/// opencode 1's logins, one entry per provider: `$XDG_DATA_HOME/opencode`.
pub fn opencode_auth() -> PathBuf {
    opencode_data().join("auth.json")
}

/// opencode 2's database beside it, or the one `OPENCODE_DB` names.
pub fn opencode_db() -> PathBuf {
    let data = opencode_data();
    env::var_os("OPENCODE_DB")
        .filter(|v| !v.is_empty())
        .map_or_else(|| data.join("opencode.db"), |db| data.join(db))
}

pub fn store_root() -> PathBuf {
    if let Some(dir) = var_dir("REMUDA_STORE") {
        return dir;
    }
    env::var_os("XDG_DATA_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home().join(".local/share"))
        .join("remuda/credentials")
}

pub fn config_home() -> PathBuf {
    var_dir("XDG_CONFIG_HOME").unwrap_or_else(|| home().join(".config"))
}
