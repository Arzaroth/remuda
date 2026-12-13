use std::ffi::OsString;
use std::path::PathBuf;
use std::process::Command;

use anyhow::{Context, Result, ensure};

/// Resolve the CLI's actual launch location. Strip the directory option and
/// start the real executable there so it cannot interpret a second path.
pub fn directory(provider: &str, args: &[OsString]) -> Result<(PathBuf, Vec<OsString>)> {
    let mut path = None;
    let mut rest = Vec::new();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if arg == "--" {
            rest.push(arg.clone());
            rest.extend(iter.cloned());
            break;
        }
        let s = arg.to_string_lossy();
        let value = if provider == "codex" {
            if s == "--cd" || s == "-C" {
                Some(PathBuf::from(
                    iter.next().context("missing working directory")?,
                ))
            } else {
                s.strip_prefix("--cd=")
                    .or_else(|| s.strip_prefix("-C"))
                    .map(|v| PathBuf::from(v.trim_start_matches('=')))
            }
        } else {
            None
        };
        if let Some(dir) = value {
            ensure!(!dir.as_os_str().is_empty(), "missing working directory");
            ensure!(path.replace(dir).is_none(), "ambiguous working directory");
        } else {
            rest.push(arg.clone());
        }
    }
    let dir = path
        .unwrap_or(std::env::current_dir()?)
        .canonicalize()
        .context("invalid working directory")?;
    Ok((dir, rest))
}

pub fn protect(cmd: &mut Command, provider: &str, args: &[OsString]) -> Result<()> {
    for arg in args {
        if arg == "--" {
            break;
        }
        let s = arg.to_string_lossy();
        let flag = s.split('=').next().unwrap_or_default();
        ensure!(
            !matches!(
                flag,
                "--add-dir"
                    | "--worktree"
                    | "--bg"
                    | "--background"
                    | "--cloud"
                    | "--desktop"
                    | "--environment"
                    | "--allow-account-switch"
                    | "--tmux"
                    | "--plugin-url"
                    | "--cwd"
                    | "--directory"
                    | "--add-directory"
                    | "--session-id"
                    | "--remote-control"
                    | "--teleport"
                    | "--settings"
                    | "--setting-sources"
                    | "--config"
                    | "--profile"
                    | "--oss"
                    | "--local-provider"
                    | "--remote"
                    | "--remote-auth-token-env"
                    | "--resume"
                    | "--continue"
                    | "--from-pr"
                    | "--fork-session"
                    | "--plugin-dir"
                    | "--bare"
                    | "--model-provider"
                    | "--auth"
                    | "--permission-prompt-tool-name"
                    | "--dangerously-load-development-channels"
            ) && !(provider == "codex"
                && (s.starts_with("-c")
                    || s.starts_with("-p")
                    || matches!(
                        flag,
                        "login"
                            | "logout"
                            | "resume"
                            | "fork"
                            | "app-server"
                            | "cloud"
                            | "agents"
                            | "queue"
                            | "remote-control"
                            | "exec-server"
                    )))
                && !(provider == "claude"
                    && (s.strip_prefix('-').is_some_and(|options| {
                        // Claude accepts combined flags and attached values, e.g. -prID.
                        options
                            .trim_start_matches(['p', 'v', 'h'])
                            .starts_with(['w', 'r', 'c'])
                    }) || matches!(
                        flag,
                        "auth"
                            | "setup-token"
                            | "agents"
                            | "attach"
                            | "respawn"
                            | "ultrareview"
                            | "gateway"
                    ))),
            "this option or subcommand cannot be safely routed; start a new session in one project"
        );
    }
    for key in [
        "ANTHROPIC_API_KEY",
        "ANTHROPIC_AUTH_TOKEN",
        "ANTHROPIC_BASE_URL",
        "CLAUDE_CODE_OAUTH_TOKEN",
        "CLAUDE_CODE_OAUTH_TOKEN_FILE_DESCRIPTOR",
        "CLAUDE_CODE_USE_BEDROCK",
        "CLAUDE_CODE_USE_VERTEX",
        "CLAUDE_CODE_USE_FOUNDRY",
        "CLAUDE_CODE_API_KEY_FILE_DESCRIPTOR",
        "OPENAI_API_KEY",
        "OPENAI_BASE_URL",
        "CODEX_API_KEY",
        "CODEX_ACCESS_TOKEN",
        "CODEX_REFRESH_TOKEN",
        "CODEX_AUTH_JSON",
        "CODEX_CHATGPT_BASE_URL",
    ] {
        cmd.env_remove(key);
    }
    match provider {
        "codex" => {
            cmd.args([
                "-c",
                "cli_auth_credentials_store=\"file\"",
                "-c",
                "model_provider=\"openai\"",
            ]);
        }
        "claude" => {
            cmd.args(["--setting-sources", ""]);
        }
        _ => anyhow::bail!("unsupported managed CLI"),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn managed_launches_stay_local_and_start_fresh() {
        let allowed =
            |cli: &str, arg: &str| protect(&mut Command::new(cli), cli, &[arg.into()]).is_ok();
        for arg in [
            "-rXYZ",
            "-prXYZ",
            "-pwtest",
            "-pc",
            "attach",
            "--bg",
            "--environment=dev",
            "--tmux",
            "agents",
        ] {
            assert!(!allowed("claude", arg), "{arg}");
        }
        for arg in [
            "agents",
            "queue",
            "remote-control",
            "exec-server",
            "--cloud",
        ] {
            assert!(!allowed("codex", arg), "{arg}");
        }
        assert!(allowed("claude", "-p"));
        assert!(allowed("codex", "--no-daemon"));
    }
}
