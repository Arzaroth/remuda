use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail, ensure};

fn attached(provider: &str, s: &[u8]) -> Option<PathBuf> {
    match provider {
        "codex" => s
            .strip_prefix(b"--cd=")
            .or_else(|| s.strip_prefix(b"-C="))
            .or_else(|| s.strip_prefix(b"-C")),
        "grok" => s.strip_prefix(b"--cwd="),
        _ => None,
    }
    .map(|v| PathBuf::from(OsStr::from_bytes(v)))
}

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
        let s = arg.as_bytes();
        let apart = match provider {
            "codex" => s == b"--cd" || s == b"-C",
            "grok" => s == b"--cwd",
            _ => false,
        };
        let value = if apart {
            Some(PathBuf::from(
                iter.next().context("missing working directory")?,
            ))
        } else {
            attached(provider, s)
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

/// A Grok option whose value is the next argument, which can then be spelled
/// like a subcommand.
fn grok_value(arg: &str) -> bool {
    matches!(
        arg,
        "-m" | "-p"
            | "--agent"
            | "--agents"
            | "--allow"
            | "--allowedTools"
            | "--append-system-prompt"
            | "--debug-file"
            | "--deny"
            | "--disallowed-tools"
            | "--disallowedTools"
            | "--json-schema"
            | "--max-turns"
            | "--model"
            | "--output-format"
            | "--permission-mode"
            | "--print"
            | "--prompt-file"
            | "--prompt-json"
            | "--reasoning-effort"
            | "--rules"
            | "--sandbox"
            | "--single"
            | "--system-prompt"
            | "--system-prompt-file"
            | "--system-prompt-override"
            | "--tools"
    )
}

/// What a Grok launch cannot route: another login, folder or process, or a
/// conversation another login may have started.
fn moves_grok(arg: &str, flag: &str) -> bool {
    matches!(
        flag,
        "--fork"
            | "--force-login"
            | "--header"
            | "--leader"
            | "--leader-socket"
            | "--load"
            | "--oauth"
            | "--restore-code"
            | "--workspace"
            | "--worktree-ref"
            | "agent"
            | "clone"
            | "dashboard"
            | "leader"
            | "login"
            | "logout"
            | "sessions"
            | "setup"
            | "trace"
            | "worker"
            | "worktree"
            | "wrap"
    ) || (!arg.starts_with("--")
        && arg.strip_prefix('-').is_some_and(|options| {
            options
                .trim_start_matches(['v', 'h'])
                .starts_with(['c', 'r', 's', 'w'])
        }))
}

/// Settings that send a request to another account than the session's login:
/// Grok puts a model's own key and a credential helper before the login.
fn redirects_grok(config: &toml_edit::DocumentMut) -> Option<String> {
    let whole = [
        "auth_provider",
        "experiments",
        "model_providers",
        "version_overrides",
    ];
    if let Some(name) = whole.into_iter().find(|name| config.contains_key(name)) {
        return Some(name.to_owned());
    }
    let within = |name: &str, item: &toml_edit::Item, keys: &[&str]| {
        let table = item.as_table_like()?;
        let key = keys.iter().find(|key| table.contains_key(key))?;
        Some(format!("{name}.{key}"))
    };
    for name in ["auth", "grok_com_config"] {
        let keys = [
            "auth_provider_command",
            "oauth2",
            "oidc",
            "preferred_method",
        ];
        if let Some(found) = config.get(name).and_then(|i| within(name, i, &keys)) {
            return Some(found);
        }
    }
    let endpoints = [
        "cli_chat_proxy_base_url",
        "deployment_key",
        "models_base_url",
        "models_list_url",
        "xai_api_base_url",
    ];
    if let Some(found) = config
        .get("endpoints")
        .and_then(|i| within("endpoints", i, &endpoints))
    {
        return Some(found);
    }
    let model = [
        "api_base_url",
        "api_key",
        "auth_provider",
        "base_url",
        "env_http_headers",
        "env_key",
        "extra_headers",
        "model_provider",
        "mtls_cert_dir",
    ];
    config
        .get("model")?
        .as_table_like()?
        .iter()
        .find_map(|(id, item)| within(&format!("model.{id}"), item, &model))
}

/// Refuses a managed Grok launch whose own settings, in any of `dirs`, would
/// spend another account than the policy chose.
pub fn check_grok(dirs: &[&Path]) -> Result<()> {
    for dir in dirs {
        for name in ["config.toml", "managed_config.toml", "requirements.toml"] {
            let path = dir.join(name);
            let text = match std::fs::read_to_string(&path) {
                Ok(text) => text,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => {
                    return Err(e).with_context(|| format!("failed to read {}", path.display()));
                }
            };
            let config = text
                .parse()
                .with_context(|| format!("{} is not valid TOML", path.display()))?;
            if let Some(key) = redirects_grok(&config) {
                bail!(
                    "{} sets {key}, which can spend another account than the project's",
                    path.display()
                );
            }
        }
    }
    Ok(())
}

pub fn protect(cmd: &mut Command, provider: &str, args: &[OsString]) -> Result<()> {
    let mut print = false;
    let mut takes_value = false;
    for arg in args {
        if arg == "--" {
            break;
        }
        let s = arg.to_string_lossy();
        let flag = s.split('=').next().unwrap_or_default();
        // In print mode Claude treats a bare word as the prompt. A required
        // option value can also have the same spelling as a subcommand.
        let command = !print && !takes_value;
        if provider == "claude" {
            print |= matches!(s.as_ref(), "-p" | "--print");
            takes_value = matches!(
                s.as_ref(),
                "--model"
                    | "--effort"
                    | "--output-format"
                    | "--input-format"
                    | "--system-prompt"
                    | "--append-system-prompt"
                    | "--permission-mode"
                    | "--json-schema"
            );
        }
        let value = provider == "grok" && std::mem::replace(&mut takes_value, grok_value(&s));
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
            ) && !(provider == "grok" && !(value && !s.starts_with('-')) && moves_grok(&s, flag))
                && !(provider == "codex"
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
                    }) || command
                        && matches!(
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
        "XAI_API_KEY",
        "GROK_AUTH_PROVIDER_COMMAND",
        "GROK_CLI_CHAT_PROXY_BASE_URL",
        "GROK_CODE_XAI_API_KEY",
        "GROK_CONFIG",
        "GROK_CONFIG_PATH",
        "GROK_DEPLOYMENT_KEY",
        "GROK_EXTRA_AUTH_KEY",
        "GROK_MANAGED_CONFIG_URL",
        "GROK_MODELS_BASE_URL",
        "GROK_MODELS_LIST_URL",
        "GROK_OAUTH2_CLIENT_ID",
        "GROK_OAUTH2_ISSUER",
        "GROK_OIDC_CLIENT_ID",
        "GROK_OIDC_ISSUER",
        "GROK_XAI_API_BASE_URL",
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
        "grok" => {}
        _ => bail!("unsupported managed CLI"),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attached_directories_preserve_bytes_and_equals_signs() {
        // Some filesystems reject non-UTF-8 names before the CLI can run.
        let raw = OsStr::from_bytes(b"project-\xff");
        for flag in ["-C", "-C=", "--cd="] {
            let mut arg = OsString::from(flag);
            arg.push(raw);
            assert_eq!(attached("codex", arg.as_bytes()), Some(PathBuf::from(raw)));
        }
        for arg in ["--cd==work", "-C==work"] {
            assert_eq!(
                attached("codex", arg.as_bytes()),
                Some(PathBuf::from("=work"))
            );
        }
    }

    #[test]
    fn attached_directories_resolve_to_the_same_project() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("project = work");
        std::fs::create_dir(&path).unwrap();
        let expected = path.canonicalize().unwrap();
        for flag in ["-C", "-C=", "--cd="] {
            let mut arg = OsString::from(flag);
            arg.push(&path);
            let (dir, rest) = directory("codex", &[arg, "exec".into()]).unwrap();
            assert_eq!(dir, expected);
            assert_eq!(rest, ["exec"]);
        }
    }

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
        let claude = |args: &[&str]| {
            protect(
                &mut Command::new("claude"),
                "claude",
                &args.iter().map(OsString::from).collect::<Vec<_>>(),
            )
            .is_ok()
        };
        assert!(claude(&["-p", "agents"]));
        assert!(claude(&["--model", "agents", "hello"]));
        assert!(!claude(&["--model", "sonnet", "agents"]));
        assert!(!claude(&["-p", "--resume"]));
        assert!(allowed("claude", "-p"));
        assert!(allowed("codex", "--no-daemon"));
    }

    #[test]
    fn grok_s_directory_option_is_consumed_once() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().canonicalize().unwrap();
        let flag = OsString::from("--cwd");
        let both = OsString::from(format!("--cwd={}", dir.display()));
        let args = [flag.clone(), dir.clone().into(), "-p".into(), "hi".into()];
        let (found, rest) = directory("grok", &args).unwrap();
        assert_eq!(found, dir);
        assert_eq!(rest, ["-p", "hi"]);
        assert_eq!(
            directory("grok", std::slice::from_ref(&both)).unwrap().0,
            dir
        );
        assert!(directory("grok", &[both, flag.clone(), dir.into()]).is_err());
        assert!(directory("grok", &[flag]).is_err());
    }

    #[test]
    fn a_routed_grok_refuses_what_leaves_its_login_or_folder() {
        let check = |args: &[&str]| {
            let args: Vec<OsString> = args.iter().map(OsString::from).collect();
            protect(&mut Command::new("grok"), "grok", &args)
        };
        for args in [
            &["-p", "hi"][..],
            &["-m", "grok-4.7", "fix it"],
            &["--model=grok-4.7"],
            &["models"],
            &["-v"],
            &["-p", "setup"],
            &["--single", "login", "-m", "agent"],
        ] {
            assert!(check(args).is_ok(), "{args:?}");
        }
        for args in [
            &["login"][..],
            &["agent", "stdio"],
            &["wrap", "sh"],
            &["-c"],
            &["-r", "id"],
            &["-rid"],
            &["-vc"],
            &["-s", "id"],
            &["-w"],
            &["--resume=id"],
            &["--fork"],
            &["--worktree"],
            &["--leader-socket", "/tmp/x"],
            &["--load", "id"],
            &["--workspace=/"],
            &["--force-login"],
            &["--header", "authorization: x"],
            &["setup"],
            &["-p", "hi", "setup"],
            &["-p", "-c"],
            &["-pmodels", "setup"],
            &["--cwd", "/"],
        ] {
            assert!(check(args).is_err(), "{args:?}");
        }
    }

    #[test]
    fn a_routed_grok_refuses_settings_that_spend_another_account() {
        let tmp = tempfile::tempdir().unwrap();
        let absent = tmp.path().join("absent");
        let check = |file: &str, text: &str| {
            let path = tmp.path().join(file);
            std::fs::write(&path, text).unwrap();
            let checked = check_grok(&[&absent, tmp.path()]);
            std::fs::remove_file(path).unwrap();
            checked.map_err(|e| e.to_string())
        };
        assert!(check_grok(&[&absent]).is_ok());
        let plain = "[models]\ndefault = \"grok-4.7\"\n[model.\"grok-4.7\"]\ntemperature = 1\n\
                     [auth]\nauth_token_ttl = 60\n[endpoints]\nweb_base_url = \"https://x\"\n";
        assert!(check("config.toml", plain).is_ok());
        for (text, key) in [
            ("[model.mine]\napi_key = \"k\"", "model.mine.api_key"),
            ("model.mine.env_key = \"K\"", "model.mine.env_key"),
            (
                "model = { mine = { base_url = \"u\" } }",
                "model.mine.base_url",
            ),
            (
                "[auth]\nauth_provider_command = \"x\"",
                "auth.auth_provider_command",
            ),
            (
                "[grok_com_config.oidc]\nissuer = \"x\"",
                "grok_com_config.oidc",
            ),
            (
                "[endpoints]\nmodels_base_url = \"x\"",
                "endpoints.models_base_url",
            ),
            ("[auth_provider.x]\ncommand = \"x\"", "auth_provider"),
            ("[[experiments]]\nid = \"x\"", "experiments"),
        ] {
            for file in ["config.toml", "managed_config.toml", "requirements.toml"] {
                let said = check(file, text).unwrap_err();
                assert!(said.contains(&format!("{file} sets {key},")), "{said}");
            }
        }
        assert!(
            check("config.toml", "[")
                .unwrap_err()
                .contains("not valid TOML")
        );
    }
}
