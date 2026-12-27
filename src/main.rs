mod artifacts;
mod auto;
mod browser;
mod commands;
mod config;
mod dirs;
mod doctor;
mod export;
mod gauge;
mod http;
mod interfaces;
mod launchd;
mod notify;
mod paths;
mod pins;
mod planned;
mod project;
mod proxy;
mod recovery;
mod remote;
mod routing;
mod runs;
mod seal;
mod serve;
mod served;
mod shims;
mod shown;
mod units;
mod usage;
mod value;
mod versions;
mod warm;
mod watch;

use std::ffi::OsString;
use std::io::{self, BufRead, Write};
use std::path::Path;

use anyhow::{Context, Result, bail};
use clap::{CommandFactory, Parser, Subcommand};

use remuda_core::{
    antigravity, apikey, attribution, child, claude, codex, cursor, fsx, grok, kimi, logbook,
    oauth, ops, pidstart, pkce, provider, session, store,
};

use crate::antigravity::Antigravity;
use crate::apikey::ApiKey;
use crate::claude::Claude;
use crate::codex::Codex;
use crate::cursor::Cursor;
use crate::grok::Grok;
use crate::kimi::Kimi;
use crate::logbook::By;
use crate::project::REMUDA;
use crate::provider::Provider;
use crate::store::Store;

/// Keep several Claude Code and Codex logins and switch between them.
#[derive(Parser)]
#[command(
    version,
    args_conflicts_with_subcommands = true,
    disable_help_subcommand = true
)]
struct Cli {
    /// Replace this binary with the latest release.
    #[arg(long, conflicts_with = "check_update")]
    update: bool,
    /// Only report whether a newer release exists.
    #[arg(long)]
    check_update: bool,
    #[command(subcommand)]
    command: Option<Cmd>,
}

const PROVIDERS: [&str; 12] = [
    "antigravity",
    "claude",
    "codex",
    "copilot",
    "cursor",
    "deepseek",
    "glm",
    "grok",
    "kimi",
    "minimax",
    "opencode",
    "openrouter",
];

fn browser_ids() -> clap::builder::PossibleValuesParser {
    clap::builder::PossibleValuesParser::new(browser::BROWSERS.iter().map(|b| b.id))
}

#[derive(Subcommand)]
enum Cmd {
    /// Manage Claude HTML artifacts without switching the active login.
    Artifact(artifacts::page::Args),
    /// List stored credentials and which one each CLI is using.
    #[command(alias = "ls")]
    List {
        #[arg(long)]
        json: bool,
    },
    /// Store the login a CLI is signed into right now.
    Import {
        name: String,
        #[arg(short, long, default_value = commands::DEFAULT_PROVIDER, value_parser = PROVIDERS)]
        provider: String,
        /// Replace a stored credential of the same name.
        #[arg(long)]
        force: bool,
    },
    /// Sign in or renew a stored login, updating the CLI if it uses that account.
    Login {
        name: String,
        /// Renew an existing login on a watched proxy with an opted-in key.
        #[arg(long, conflicts_with_all = ["force", "no_paste"])]
        on: Option<String>,
        #[arg(short, long, default_value = commands::DEFAULT_PROVIDER, value_parser = PROVIDERS)]
        provider: String,
        /// Allow a different account to replace an inactive login.
        #[arg(long)]
        force: bool,
        /// Only print the link; never offer to open it here.
        #[arg(long)]
        no_browser: bool,
        /// The browser to open it in, overriding `[login] browser`.
        #[arg(long, value_parser = browser_ids())]
        browser: Option<String>,
        /// A private window, the login's own profile, or a normal window,
        /// overriding `[login] window`.
        #[arg(long)]
        window: Option<browser::Window>,
        /// Sign in from a browser on another machine instead of through a
        /// callback here: Claude Code ends with a code to paste back, Codex
        /// with a device code to type in.
        /// The default over SSH, or with no display.
        #[arg(long)]
        paste: bool,
        /// Be called back even over SSH, or with `[login] paste = true`.
        #[arg(long, conflicts_with = "paste")]
        no_paste: bool,
    },
    /// Send this machine's logins and settings to another one, through
    /// wyrmyon or magic-wormhole when installed, or sealed into FILE under a
    /// passphrase.
    Export {
        /// Seal it into this file instead of sending it.
        file: Option<std::path::PathBuf>,
        /// Carry this login's tokens and drop it here once sent, for a machine
        /// being retired. NAME or PROVIDER/NAME, repeatable.
        #[arg(long = "move", value_name = "NAME")]
        moved: Vec<String>,
        /// Leave TokenGauge's S3 keys out of the fleet it carries.
        #[arg(long)]
        without_s3_keys: bool,
        /// Read the passphrase from this file's first line.
        #[arg(long, value_name = "FILE")]
        passphrase_file: Option<std::path::PathBuf>,
    },
    /// Set this machine up from what `remuda export` sent, then sign in again
    /// the logins that cannot be copied.
    Restore {
        /// Open this sealed file instead of receiving it.
        file: Option<std::path::PathBuf>,
        /// Replace logins, config.toml, the proxy's settings and the fleet
        /// already here.
        #[arg(long)]
        force: bool,
        /// Read the passphrase from this file's first line.
        #[arg(long, value_name = "FILE")]
        passphrase_file: Option<std::path::PathBuf>,
        /// List the logins to sign in again instead of starting them.
        #[arg(long)]
        no_sign_in: bool,
        /// Sign in again from a browser on another machine, as `remuda login
        /// --paste` does. The default over SSH or, on Linux, with no display.
        #[arg(long)]
        paste: bool,
        /// Be called back even over SSH, or with `[login] paste = true`.
        #[arg(long, conflicts_with = "paste")]
        no_paste: bool,
    },
    /// Make a stored credential the one its CLI uses. NAME or PROVIDER/NAME.
    Use {
        name: String,
        /// Switch even when the live login is not in the store, dropping it.
        #[arg(long)]
        discard: bool,
    },
    /// Take the login out of a CLI's own files, keeping it in the store.
    Signout {
        #[arg(value_parser = PROVIDERS)]
        provider: String,
        /// Sign out even when the live login is not in the store, dropping it.
        #[arg(long)]
        discard: bool,
    },
    /// Refresh the tokens of the inactive credentials that are close to expiring,
    /// and active logins expired or repeatedly rejected by Codex past the grace.
    Refresh {
        name: Option<String>,
        /// Refresh even when the access token is still fresh.
        #[arg(long)]
        force: bool,
        /// Refresh anything expiring within this many minutes.
        #[arg(long, default_value_t = 60)]
        within: i64,
        /// Run as the refresh timer: stop where the directories differ from
        /// the ones the last interactive command used.
        #[arg(long)]
        scheduled: bool,
    },
    /// Set the label shown beside a credential, or clear it. NAME or PROVIDER/NAME.
    Label { name: String, text: Option<String> },
    /// Print the shell line that makes a CLI reading its key from the
    /// environment use a stored one: `eval "$(remuda env glm/work)"`.
    Env { name: String },
    /// Rename a stored credential. NAME or PROVIDER/NAME.
    Rename { name: String, new_name: String },
    /// Delete a stored credential. NAME or PROVIDER/NAME.
    #[command(alias = "rm")]
    Remove { name: String },
    /// Plan announced quota resets without spending grants.
    #[command(subcommand)]
    Reset(planned::Reset),
    /// Say which login auto mode puts each CLI on now, and why, without switching.
    Auto,
    /// Create private Claude, Codex and Grok shims and print the directory to prepend to PATH.
    Shims {
        /// Remove only links made by this executable.
        #[arg(long)]
        remove: bool,
    },
    /// Explain a project routing decision without syncing or launching a CLI.
    Route {
        provider: String,
        #[arg(default_value = ".")]
        path: std::path::PathBuf,
        #[arg(long)]
        repository: Option<String>,
        #[arg(long)]
        login: Option<String>,
    },
    /// Check what remuda relies on: the service, the refresh timer,
    /// TokenGauge, the stored and live logins, the CLIs' versions.
    Doctor {
        /// Print the vitals as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Start a CLI on a stored login without switching the one every other
    /// session uses: NAME, PROVIDER/NAME, or a provider alone for the login
    /// routing or an allowed `.remuda.toml` chooses. Anything after `--`
    /// goes to the CLI.
    Run {
        name: String,
        #[arg(last = true, value_parser = clap::value_parser!(OsString))]
        args: Vec<OsString>,
    },
    /// Pin a login for this directory and below in ./.remuda.toml, so
    /// `remuda run <cli>` starts it there; with no NAME, show the pins in force.
    Pin {
        name: Option<String>,
        /// Unpin this CLI from ./.remuda.toml instead.
        #[arg(long, value_name = "CLI", conflicts_with = "name")]
        remove: Option<String>,
        /// Trust the nearest .remuda.toml as it is now: one written by
        /// anything but `remuda pin`, a clone's for one, is not read until
        /// allowed.
        #[arg(long, conflicts_with_all = ["name", "remove"])]
        allow: bool,
    },
    /// Print shell functions that start `claude`, `codex` and `grok` through
    /// `remuda run`, for the login pinned where they start:
    /// `eval "$(remuda shell-init zsh)"`.
    ShellInit { shell: String },
    /// `remuda claude [NAME] [ARGS...]`, read before clap so the CLI's own
    /// arguments reach it untouched.
    #[command(skip)]
    Cli(Vec<OsString>),
    /// Plain `remuda`: the logins, which one each CLI uses, and how fresh.
    #[command(skip)]
    Status,
    /// Show what remuda did: switches and who made them, refreshes, auto
    /// mode, keep-warm, the proxy. PROVIDER, NAME or PROVIDER/NAME narrows it.
    Log {
        /// A provider (claude), a login (claude/work) or a bare name.
        name: Option<String>,
        /// How many of the latest events to show.
        #[arg(short = 'n', long, default_value_t = 50, value_parser = clap::value_parser!(u64).range(1..))]
        lines: u64,
        /// Print the events as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Serve a page to list, switch and sign in credentials from the browser,
    /// on 127.0.0.1 alone unless `remuda remote` lets other machines in.
    Serve {
        #[arg(long, default_value_t = 7429)]
        port: u16,
        /// Print the URL instead of opening it.
        #[arg(long)]
        no_browser: bool,
    },
    /// Open the page a running `remuda serve` shows, starting remuda-serve.service when it is installed.
    Open {
        /// Print the URL instead of opening it.
        #[arg(long)]
        no_browser: bool,
        /// Land on the sheet that adds an account.
        #[arg(long)]
        add: bool,
    },
    /// Let other machines open the page, behind a password; with no command,
    /// show what is set. A running `remuda serve` follows within seconds.
    Remote {
        #[command(subcommand)]
        what: Option<RemoteCmd>,
    },
    /// Check sign-ins on watched proxy servers.
    Watch {
        #[command(subcommand)]
        what: Option<watch::Cmd>,
    },
    /// Set the proxy's certificate files or the HTTPS address clients use.
    ProxyHttps {
        #[arg(long, requires = "key")]
        cert: Option<std::path::PathBuf>,
        #[arg(long, requires = "cert")]
        key: Option<std::path::PathBuf>,
        #[arg(long)]
        public_url: Option<String>,
        /// Generate a certificate for the public URL or the detected LAN address.
        #[arg(long, conflicts_with_all=["cert","key","off"])]
        self_signed: bool,
        /// Replace existing HTTPS settings. Clients must pair again.
        #[arg(long, requires = "self_signed")]
        replace: bool,
        /// Print the current certificate fingerprint and expiry.
        #[arg(long, conflicts_with_all=["cert","key","off","public_url","self_signed"])]
        show: bool,
        /// Remove HTTPS settings and restrict the proxy to loopback.
        #[arg(long, conflicts_with_all=["cert","key","public_url"])]
        off: bool,
    },
    /// Print a completion script for a shell.
    Completions { shell: clap_complete::Shell },
    /// Show the help of a command, or a topic: skill (a SKILL.md that tells
    /// Claude Code sessions how to live with remuda, and the artifact hook).
    Help { topic: Vec<String> },
    /// Run by Claude Code's hooks on its artifact tools: `remuda hook artifact`
    /// reads the event on stdin and switches to the login that published the
    /// artifact for the call. Never fails the call.
    #[command(hide = true)]
    Hook { what: String },
    /// Run by `--update` as the new binary: bring the installed units up to
    /// date. On macOS install.sh asks it for the agents with `--install`.
    #[command(hide = true)]
    SyncUnits {
        #[arg(long)]
        install: Vec<String>,
    },
}

#[derive(Subcommand)]
enum RemoteCmd {
    /// Set the password, typed here or read from the first line of stdin.
    /// Signs every browser out.
    Password,
    /// Turn remote access on. What is not given stays as it was.
    On {
        /// An address of this machine to listen on besides 127.0.0.1,
        /// repeatable: its Tailscale address, or 0.0.0.0 for every one.
        #[arg(long, value_name = "ADDRESS")]
        listen: Vec<std::net::IpAddr>,
        /// Listen on 127.0.0.1 alone, for a front end such as `tailscale serve`.
        #[arg(long, conflicts_with = "listen")]
        loopback_only: bool,
        /// A host name people open the page at, repeatable. No other is answered.
        #[arg(long = "name", value_name = "HOST")]
        names: Vec<String>,
    },
    /// Turn remote access off and sign every browser out. The password stays.
    Off,
}

impl Cmd {
    /// What the command was doing, for one that will not start a store.
    fn needs_store(&self) -> Option<&'static str> {
        match self {
            Cmd::Artifact(_) => Some("accessing artifacts"),
            Cmd::Use { .. } => Some("switching"),
            Cmd::Signout { .. } => Some("signing out"),
            Cmd::List { .. } => Some("listing"),
            Cmd::Refresh { .. } => Some("refreshing"),
            Cmd::Label { .. } => Some("labelling"),
            Cmd::Env { .. } => Some("printing a key"),
            Cmd::Rename { .. } => Some("renaming"),
            Cmd::Remove { .. } => Some("removing"),
            Cmd::Reset(_) => Some("planning resets"),
            Cmd::Auto => Some("checking auto mode"),
            Cmd::Doctor { .. } => Some("checking"),
            Cmd::Log { .. } => Some("reading the log"),
            Cmd::Shims { .. }
            | Cmd::Route { .. }
            | Cmd::Run { .. }
            | Cmd::Cli(_)
            | Cmd::ShellInit { .. } => None,
            Cmd::Pin { name, .. } => name.as_ref().map(|_| "pinning"),
            Cmd::Serve { .. } => Some("serving"),
            Cmd::Export { .. } => Some("exporting"),
            Cmd::ProxyHttps { .. } => Some("configuring proxy HTTPS"),
            Cmd::Remote { .. } => Some("setting up remote access"),
            Cmd::Watch { .. }
            | Cmd::Import { .. }
            | Cmd::Restore { .. }
            | Cmd::Login { .. }
            | Cmd::Open { .. }
            | Cmd::Completions { .. }
            | Cmd::Help { .. }
            | Cmd::Hook { .. }
            | Cmd::SyncUnits { .. }
            | Cmd::Status => None,
        }
    }
}

fn pastes(paste: bool, no_paste: bool, set: &config::Login) -> bool {
    !no_paste
        && (paste
            || set.paste
            || browser::remote(&|var| std::env::var_os(var).is_some_and(|v| !v.is_empty())))
}

fn remote_access(store: &Store, what: Option<&RemoteCmd>, out: &mut dyn Write) -> Result<()> {
    match what {
        None => {
            let here = interfaces::here();
            write!(out, "{}", remote::describe(store.root(), &here)?)?;
        }
        Some(RemoteCmd::Password) => {
            let password = seal::new_password()?;
            remote::auth::File::at(store.root()).set_password(&password)?;
            writeln!(out, "password saved; every browser is signed out")?;
        }
        Some(RemoteCmd::On {
            listen,
            loopback_only,
            names,
        }) => {
            let _lock = store.lock()?;
            let change = remote::Change {
                enabled: Some(true),
                listen: (*loopback_only || !listen.is_empty()).then(|| listen.clone()),
                names: (!names.is_empty()).then(|| names.clone()),
            };
            remote::change(store.root(), change)?;
            let here = interfaces::here();
            write!(out, "{}", remote::describe(store.root(), &here)?)?;
        }
        Some(RemoteCmd::Off) => {
            let _lock = store.lock()?;
            let change = remote::Change {
                enabled: Some(false),
                ..remote::Change::default()
            };
            remote::change(store.root(), change)?;
            writeln!(out, "remote access is off")?;
        }
    }
    Ok(())
}

fn stdin_lines() -> std::sync::mpsc::Receiver<String> {
    let (tx, lines) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for line in io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    lines
}

fn search_path() -> OsString {
    std::env::var_os("PATH").unwrap_or_default()
}

fn export(
    store: &Store,
    providers: &[&dyn Provider],
    file: Option<&Path>,
    moved: &[String],
    s3_keys: bool,
    passphrase_file: Option<&Path>,
    out: &mut dyn Write,
) -> Result<()> {
    let search = search_path();
    let via = match file {
        Some(_) => None,
        None => Some(export::Via::find(&search).context(
            "neither wyrmyon (wyrm) nor magic-wormhole (wormhole) is installed; seal it into a file instead: remuda export <file>",
        )?),
    };
    let moved = moved
        .iter()
        .map(|m| commands::resolve(store, providers, m))
        .collect::<Result<Vec<_>>>()?;
    let tokengauge = doctor::which("tokengauge", &search);
    let fleet = match export::fleet(tokengauge.as_deref(), s3_keys) {
        Ok(fleet) => Some(fleet),
        Err(why) => {
            writeln!(out, "no TokenGauge fleet in it: {why}")?;
            None
        }
    };
    let bundle = {
        let _lock = store.lock()?;
        export::build(
            store,
            providers,
            &paths::config_file(),
            &store.root().join(".proxy.json"),
            &moved,
            fleet,
        )?
    };
    writeln!(out, "{}", export::describe(&bundle))?;
    let json = serde_json::to_string(&bundle)?;
    match (file, via) {
        (Some(file), _) => {
            let passphrase = seal::passphrase(passphrase_file, true)?;
            let sealed = seal::seal(json.as_bytes(), &passphrase)?;
            export::write_new_private(file, &sealed)?;
            writeln!(
                out,
                "sealed into {}; open it on the other machine with `remuda restore {}`",
                file.display(),
                file.display()
            )?;
        }
        (None, Some(via)) => {
            let dir = export::Private::new()?;
            let sent = dir.path().join("remuda-export.json");
            fsx::write_private(&sent, &json)?;
            writeln!(
                out,
                "sending it through {}; run `remuda restore` on the other machine and give it the code",
                via.name()
            )?;
            out.flush()?;
            via.send(&sent)?;
        }
        (None, None) => unreachable!(),
    }
    export::drop_moved(store, &paths::config_file(), &bundle, &moved, out)
}

struct Again {
    skip: bool,
    paste: bool,
    no_paste: bool,
}

fn restore(
    store: &Store,
    providers: &[&dyn Provider],
    file: Option<&Path>,
    force: bool,
    passphrase_file: Option<&Path>,
    again: Again,
    out: &mut dyn Write,
) -> Result<()> {
    let search = search_path();
    let (bytes, received) = match file {
        Some(file) => {
            let read = std::fs::read(file)
                .with_context(|| format!("could not read {}", file.display()))?;
            if export::unsealed(&read) {
                (read, false)
            } else {
                (
                    seal::open(&read, &seal::passphrase(passphrase_file, false)?)?,
                    false,
                )
            }
        }
        None => {
            let via = export::Via::find(&search).context(
                "neither wyrmyon (wyrm) nor magic-wormhole (wormhole) is installed here; restore from a sealed file: remuda restore <file>",
            )?;
            let dir = export::Private::new()?;
            let into = dir.path().join("remuda-export.json");
            writeln!(
                out,
                "receiving through {}: type the code `remuda export` printed",
                via.name()
            )?;
            out.flush()?;
            via.receive(&into)?;
            (std::fs::read(&into)?, true)
        }
    };
    let config_path = paths::config_file();
    let proxy_path = store.root().join(".proxy.json");
    let tokengauge = doctor::which("tokengauge", &search);
    let places = export::Places {
        config: &config_path,
        proxy: &proxy_path,
        tokengauge: tokengauge.as_deref(),
    };
    let restored = export::parse(&bytes)
        .and_then(|bundle| export::restore(store, providers, &places, bundle, force, out));
    let restored = match restored {
        Ok(restored) => restored,
        Err(e) if received => {
            keep_received(store, &bytes, out)?;
            return Err(e);
        }
        Err(e) => return Err(e),
    };
    let mut held = None;
    if !restored.lost.is_empty() {
        held = Some(match (received, file) {
            (false, Some(file)) => format!("{} still holds them", file.display()),
            _ => match keep_received(store, &bytes, out)? {
                Some(kept) => format!("what was received is kept in {}", kept.display()),
                None => "what was received could not be kept, so they are only in the sending machine's store or the set-aside file export printed there".to_owned(),
            },
        });
    } else if let Some(kept) = file.filter(|f| export::was_kept(store, f))
        && let Err(e) = std::fs::remove_file(kept)
    {
        writeln!(
            out,
            "warning: could not remove {}: {e}; remove it yourself",
            kept.display()
        )?;
    }
    sign_in_again(store, providers, &config_path, restored.sign_in, again, out)?;
    if let Some(held) = held {
        bail!(
            "the tokens carried for {} could be neither stored nor set aside here; {held}",
            restored.lost.join(", ")
        );
    }
    Ok(())
}

fn keep_received(
    store: &Store,
    bytes: &[u8],
    out: &mut dyn Write,
) -> Result<Option<std::path::PathBuf>> {
    match export::keep_received(store, bytes) {
        Ok(kept) => {
            writeln!(
                out,
                "what was received is kept in {}; `remuda restore {}` tries it again",
                kept.display(),
                kept.display()
            )?;
            Ok(Some(kept))
        }
        Err(k) => {
            writeln!(out, "warning: what was received is lost: {k:#}")?;
            Ok(None)
        }
    }
}

fn sign_in_again(
    store: &Store,
    providers: &[&dyn Provider],
    config_path: &Path,
    logins: Vec<export::ToSignIn>,
    again: Again,
    out: &mut dyn Write,
) -> Result<()> {
    if logins.is_empty() {
        return Ok(());
    }
    let set = config::load(config_path)
        .map(|l| l.config.login)
        .unwrap_or_default();
    let choice = browser::choose(set.browser.as_deref(), set.window);
    let open = |url: &str, profile: &Path| choice.open(url, profile);
    let lines = stdin_lines();
    let mut left = Vec::new();
    let mut pending = logins.into_iter();
    for login in pending.by_ref() {
        if again.skip {
            left.push(login);
            continue;
        }
        write!(
            out,
            "\nSign {} in again, as {}? [Y/n] ",
            login.qualified(),
            login.email
        )?;
        out.flush()?;
        let Ok(answer) = lines.recv() else {
            left.push(login);
            break;
        };
        if answer.trim().to_ascii_lowercase().starts_with('n') {
            left.push(login);
            continue;
        }
        let p = commands::find(providers, &login.provider)?;
        let prompt = commands::Prompt {
            open: &open,
            opens_in: choice.displayed().then(|| choice.describe()),
            lines: &lines,
            paste: pastes(again.paste, again.no_paste, &set),
            expect: Some((&login.account_id, &login.email)),
        };
        match commands::login(store, p, &login.name, false, prompt, out) {
            Ok(()) => {
                if let Some(label) = &login.label
                    && let Err(e) = commands::label(store, p, &login.name, Some(label), out)
                {
                    writeln!(out, "{e:#}")?;
                }
            }
            Err(e) => {
                writeln!(out, "{e:#}")?;
                left.push(login);
            }
        }
    }
    left.extend(pending);
    if !left.is_empty() {
        writeln!(out, "\nStill to sign in, from any browser:")?;
        for login in &left {
            writeln!(
                out,
                "  remuda login {} -p {} --paste    ({})",
                login.name, login.provider, login.email
            )?;
        }
    }
    Ok(())
}

fn update(check_only: bool) -> Result<()> {
    let cache = selvedge::state::update_cache_file(&REMUDA);
    if check_only {
        let status = selvedge::update::check_cached(&REMUDA, &cache, true)?;
        match status.latest.as_deref() {
            Some(latest) if status.available => {
                println!("remuda {latest} is available (this is {})", status.current)
            }
            _ => println!("remuda {} is the latest release", status.current),
        }
        return Ok(());
    }
    let exe = std::env::current_exe();
    let applied = selvedge::update::apply(&REMUDA, &cache)?;
    if applied.version == REMUDA.version {
        println!("remuda {} is the latest release", applied.version);
    } else {
        println!("updated remuda {} -> {}", REMUDA.version, applied.version);
        let synced = exe.and_then(|exe| {
            std::process::Command::new(exe)
                .arg("sync-units")
                .stdin(std::process::Stdio::null())
                .status()
        });
        if !synced.is_ok_and(|s| s.success()) {
            eprintln!("warning: the services were not brought up to date; run `remuda sync-units`");
        }
    }
    Ok(())
}

fn sync_units(install: &[String]) -> Result<()> {
    let manager = units::Manager::from_env();
    let _serial = match &manager {
        units::Manager::Launchd { dir, .. } => {
            if let Some(dir) = launchd::relative_claude_dir(&|v| std::env::var(v).ok()) {
                bail!(
                    "CLAUDE_CONFIG_DIR is relative ({dir}); Claude Code names its Keychain item after it as written, so set it to an absolute path before installing the agents"
                );
            }
            Some(launchd::serialize(dir)?)
        }
        units::Manager::Systemd(_) => None,
    };
    if !install.is_empty() {
        let units::Manager::Launchd { dir, home } = &manager else {
            bail!("install.sh installs the systemd units");
        };
        let mut asked = Vec::new();
        for name in install {
            asked.push(match name.as_str() {
                "serve" => units::Unit::Serve,
                "timer" => units::Unit::Timer,
                other => bail!("no agent named {other}; serve or timer"),
            });
        }
        launchd::install(dir, home, &asked, &launchd::shell_env)?;
    }
    manager.sync()
}

fn open(no_browser: bool, add: bool) -> Result<()> {
    let url = served::find(
        &paths::runtime_dir(),
        || units::Manager::from_env().start(units::Unit::Serve),
        std::time::Duration::from_secs(10),
    )?;
    let url = if add { served::adding(&url) } else { url };
    if no_browser {
        println!("{url}");
    } else {
        browser::open(&url);
        let shown = url.split('#').next().unwrap_or_default();
        println!("opened {shown}");
    }
    Ok(())
}

const SHIELDED: [libc::c_int; 4] = [libc::SIGINT, libc::SIGQUIT, libc::SIGHUP, libc::SIGTERM];

/// Waits for the CLI with the signals that end a terminal session ignored,
/// so remuda outlives it and syncs its tokens back. The CLI starts with the
/// signal handling remuda was given, and its process is noted in the session,
/// which then lasts as long as it does even if remuda is killed.
fn shielded(
    cmd: &mut std::process::Command,
    lease: &mut session::Lease,
    place: &std::path::Path,
    watch: &dyn Fn(u32) -> Option<attribution::RunWatch>,
) -> io::Result<std::process::ExitStatus> {
    use std::os::unix::process::CommandExt;
    // SAFETY: the previous handlers are put back once the CLI exits.
    let before: Vec<libc::sighandler_t> = SHIELDED
        .iter()
        .map(|s| unsafe { libc::signal(*s, libc::SIG_IGN) })
        .collect();
    let inherited = before.clone();
    // SAFETY: signal() is async-signal-safe, and nothing else runs between
    // fork and exec.
    unsafe {
        cmd.pre_exec(move || {
            for (s, h) in SHIELDED.iter().zip(&inherited) {
                libc::signal(*s, *h);
            }
            Ok(())
        });
    }
    let status = cmd.spawn().and_then(|mut child| {
        lease.started(place, child.id());
        let _watch = watch(child.id());
        child.wait()
    });
    for (s, h) in SHIELDED.iter().zip(before) {
        unsafe { libc::signal(*s, h) };
    }
    status
}

/// Ends remuda as the CLI ended: with its code, or, when a terminal's
/// signal killed it, by that signal, which a shell tells apart from an exit.
fn exit_as(status: std::process::ExitStatus) -> ! {
    use std::os::unix::process::ExitStatusExt;
    if let Some(signal) = status.signal() {
        if SHIELDED.contains(&signal) {
            // SAFETY: the default handler is put back so the signal ends remuda.
            unsafe {
                libc::signal(signal, libc::SIG_DFL);
                libc::raise(signal);
            }
        }
        std::process::exit(128 + signal);
    }
    std::process::exit(status.code().unwrap_or(1));
}

/// The CLI as it is, in place of remuda: nothing to sync back after. Started
/// from inside a session, it gets the CLI's own directory back.
fn exec(spec: &provider::RunSpec, mut cmd: std::process::Command) -> Result<()> {
    use std::os::unix::process::CommandExt;

    for var in std::iter::once(&spec.var).chain(spec.unset) {
        let outer = paths::outer(var);
        if let Some(outside) = std::env::var_os(&outer) {
            if outside.is_empty() {
                cmd.env_remove(var);
            } else {
                cmd.env(var, outside);
            }
            cmd.env_remove(&outer);
        }
    }
    let err = cmd.exec();
    Err(err).with_context(|| format!("failed to start {}", spec.command))
}

/// `remuda claude work -- x` and `remuda claude x`: a first word is the
/// login only when that CLI has one stored by that name, so the CLI's own
/// arguments pass through untouched.
fn shorthand(
    store: &Store,
    providers: &[&dyn Provider],
    words: &[OsString],
) -> Result<(String, Vec<OsString>)> {
    let (cli, rest) = words.split_first().context("no command")?;
    let cli = cli.to_string_lossy().into_owned();
    let p = commands::find(providers, &cli)?;
    let named = rest.first().and_then(|w| w.to_str()).filter(|w| {
        !w.starts_with('-')
            && store::validate_name(w).is_ok()
            && store.get(p.id(), w).ok().flatten().is_some()
    });
    let (target, rest) = match named {
        Some(name) => (format!("{cli}/{name}"), &rest[1..]),
        None => (cli, rest),
    };
    let args = match rest.split_first() {
        Some((dashes, after)) if dashes == "--" => after.to_vec(),
        _ => rest.to_vec(),
    };
    Ok((target, args))
}

fn pin(
    store: &Store,
    providers: &[&dyn Provider],
    name: Option<&str>,
    remove: Option<&str>,
    allow: bool,
) -> Result<()> {
    let here = std::env::current_dir().context("cannot tell which directory this is")?;
    if allow {
        let (file, text) = pins::allow_nearest(store, &here)?;
        println!(
            "allowed {}, which holds:\n{}",
            file.display(),
            text.trim_end()
        );
        return Ok(());
    }
    if let Some(cli) = remove {
        let p = commands::find(providers, cli)?;
        let file = pins::set(store, &here, p.id(), None)?;
        println!("unpinned {} in {}", p.name(), file.display());
        return Ok(());
    }
    if let Some(spec) = name {
        let (p, name) = commands::resolve(store, providers, spec)?;
        p.run_spec()
            .with_context(|| format!("remuda run cannot start {} yet", p.name()))?;
        let file = pins::set(store, &here, p.id(), Some(&name))?;
        println!("pinned {} to {name} in {}", p.name(), file.display());
        return Ok(());
    }
    let mut any = false;
    for p in providers.iter().filter(|p| p.run_spec().is_some()) {
        if let Some(pin) = pins::find(store, &here, p.id()) {
            println!("{}: {} ({})", p.id(), pin.name, pin.file.display());
            any = true;
        }
    }
    if !any {
        println!("nothing is pinned here");
    }
    Ok(())
}

fn run(store: &Store, providers: &[&dyn Provider], target: &str, args: &[OsString]) -> Result<()> {
    let (p, explicit) = match providers.iter().find(|p| p.id() == target) {
        Some(p) => (*p, None),
        None => {
            let (p, name) = commands::resolve(store, providers, target)?;
            (p, Some(name))
        }
    };
    let spec = p
        .run_spec()
        .with_context(|| format!("remuda run cannot start {} yet", p.name()))?;
    let configured = routing::configured(store)?;
    let (dir, forwarded) = if configured {
        routing::launch::directory(p.id(), args)?
    } else {
        (std::env::current_dir().unwrap_or_default(), vec![])
    };
    let lock = if configured {
        Some(store.lock()?)
    } else {
        None
    };
    let decision = if configured {
        let (rules, _) = routing::load(store)?;
        let location = routing::Location {
            path: dir.clone(),
            repository: None,
            login: explicit.clone(),
        };
        Some(rules.preview(
            store,
            p.id(),
            &location,
            &paths::config_file(),
            &paths::tokengauge_snapshot(),
        )?)
    } else {
        None
    };
    let managed = decision.as_ref().is_some_and(|d| d.managed);
    let name = if let Some(d) = decision.filter(|d| d.managed) {
        Some(d.selection()?.to_owned())
    } else {
        explicit.or_else(|| pins::find(store, &dir, p.id()).map(|p| p.name))
    };
    let mut cmd = shims::command(spec.command, configured)?;
    if managed {
        routing::launch::protect(&mut cmd, p.id(), &forwarded)?;
        if p.id() == "grok" {
            routing::launch::check_grok(&[&spec.dir, Path::new("/etc/grok")])?;
        }
    }
    if configured {
        // A nested shim must find these same rules after a directory change.
        cmd.env_remove(paths::outer("REMUDA_STORE"))
            .env("REMUDA_STORE", std::path::absolute(store.root())?)
            .current_dir(&dir)
            .args(&forwarded);
    } else {
        cmd.args(args);
    }
    let Some(name) = name else {
        commands::warn_before_run(store, p, None);
        drop(lock);
        return exec(&spec, cmd);
    };
    let lock = match lock {
        Some(lock) => lock,
        None => store.lock()?,
    };
    let (mut lease, spec, home) = if managed {
        let session = session::start_managed(store, p, &name)?;
        commands::warn_before_run(store, p, Some(&name));
        session
    } else {
        let live = ops::sync_live(store, p)?;
        commands::warn_before_run(store, p, Some(&name));
        if live.active_name() == Some(&name) {
            drop(lock);
            return exec(&spec, cmd);
        }
        session::start(store, p, &name)?
    };
    let entry = store.get(p.id(), &name).ok().flatten();
    drop(lock);
    if lease.access_only() {
        eprintln!(
            "remuda: this session cannot renew the global login; relaunch when its access token expires"
        );
    }
    eprintln!("remuda: {} on {name} for this session", p.name());
    let outer = paths::outer(spec.var);
    let outside = if spec.var != "CLAUDE_CONFIG_DIR" && configured {
        paths::var_dir(spec.var).map(std::path::PathBuf::into_os_string)
    } else {
        std::env::var_os(&outer).or_else(|| std::env::var_os(spec.var))
    }
    .unwrap_or_default();
    for var in spec.unset {
        let outer = paths::outer(var);
        let outside = match *var {
            "GROK_AUTH_PATH" => paths::var_dir(var).map(std::path::PathBuf::into_os_string),
            _ => std::env::var_os(&outer).or_else(|| std::env::var_os(var)),
        };
        if let Some(outside) = outside {
            cmd.env(&outer, outside).env_remove(var);
        }
    }
    let status = shielded(
        cmd.env(spec.var, &home).env(&outer, outside),
        &mut lease,
        &session::place(store, p.id(), &name),
        &|pid| attribution::RunWatch::start(store, p, entry.as_ref()?, &home, pid),
    );
    match store.lock() {
        Ok(_lock) => session::leave(store, p, lease),
        Err(e) => {
            let _ = writeln!(
                io::stderr(),
                "warning: the session is left for the next command to finish: {e:#}"
            );
        }
    }
    exit_as(status.with_context(|| format!("failed to start {}", spec.command))?);
}

const SKILL: &str = include_str!("skill.md");

fn help(topic: &[String]) -> Result<()> {
    if topic == ["skill"] {
        print!("{SKILL}");
        return Ok(());
    }
    let mut cmd = Cli::command();
    for word in topic {
        cmd = cmd
            .find_subcommand(word)
            .cloned()
            .with_context(|| format!("no command or help topic named {word}; topics: skill"))?;
    }
    cmd.print_long_help()?;
    Ok(())
}

/// The login a `remuda run` session started this process on, from its
/// directory: the hook must not move the CLI's own login for it.
fn run_login(store: &Store) -> Option<String> {
    std::env::var_os(paths::outer("CLAUDE_CONFIG_DIR"))?;
    let dir = std::path::PathBuf::from(std::env::var_os("CLAUDE_CONFIG_DIR")?);
    let rest = dir
        .strip_prefix(store.root().join(".runs").join("claude"))
        .ok()?;
    let mut parts = rest.components();
    let name = parts.next()?.as_os_str().to_str()?.to_owned();
    (parts.next()?.as_os_str() == "home" && parts.next().is_none()).then_some(name)
}

fn hook(store: &Store, claude: &Claude, what: &str) -> Result<()> {
    if what != "artifact" {
        bail!("no hook named {what}; `remuda hook artifact` is the one there is");
    }
    let mut raw = String::new();
    io::Read::read_to_string(&mut io::stdin(), &mut raw)?;
    if !store.root().exists() {
        return Ok(());
    }
    let pinned = run_login(store);
    let seat = match &pinned {
        Some(name) => artifacts::Seat::Run(name),
        None => artifacts::Seat::Live {
            switch: std::env::var(artifacts::SWITCH_VAR).is_ok_and(|v| v == "1"),
        },
    };
    let pause = || std::thread::sleep(std::time::Duration::from_millis(500));
    let nudge = || gauge::nudge(&paths::tokengauge_snapshot());
    match artifacts::hook(store, claude, seat, &raw, &pause, &nudge) {
        Ok(Some(out)) => println!("{out}"),
        Ok(None) => {}
        Err(e) => eprintln!("remuda hook artifact: {e:#}"),
    }
    Ok(())
}

fn main() -> Result<()> {
    let argv: Vec<OsString> = std::env::args_os().collect();
    let invoked = Path::new(&argv[0]).file_name().and_then(|n| n.to_str());
    let command = if let Some(name) = invoked.filter(|n| shims::CLIS.contains(n)) {
        Cmd::Run {
            name: name.to_owned(),
            args: argv[1..].to_vec(),
        }
    } else {
        match argv.get(1).and_then(|a| a.to_str()) {
            Some(first) if PROVIDERS.contains(&first) => Cmd::Cli(argv[1..].to_vec()),
            _ => {
                let cli = Cli::parse();
                match cli.command {
                    Some(command) => command,
                    None if cli.update || cli.check_update => return update(cli.check_update),
                    None => Cmd::Status,
                }
            }
        }
    };
    if let Cmd::Open { no_browser, add } = command {
        return open(no_browser, add);
    }
    if let Cmd::SyncUnits { install } = &command {
        return sync_units(install);
    }
    if let Cmd::Completions { shell } = command {
        clap_complete::generate(shell, &mut Cli::command(), "remuda", &mut io::stdout());
        return Ok(());
    }
    if let Cmd::Help { topic } = &command {
        return help(topic);
    }
    let store = Store::open(&paths::store_root());
    if let Cmd::Shims { remove } = command {
        return shims::install(&store, remove);
    }
    let antigravity = Antigravity::from_env()?;
    let claude = Claude::from_env()?;
    let codex = Codex::from_env()?;
    let grok = Grok::from_env()?;
    let kimi = Kimi::from_env()?;
    let cursor = Cursor::from_env()?;
    let copilot = ApiKey::copilot();
    let deepseek = ApiKey::deepseek();
    let glm = ApiKey::glm();
    let minimax = ApiKey::minimax();
    let opencode = ApiKey::opencode();
    let openrouter = ApiKey::openrouter();
    let providers: [&dyn Provider; 12] = [
        &antigravity,
        &claude,
        &codex,
        &copilot,
        &cursor,
        &deepseek,
        &glm,
        &grok,
        &kimi,
        &minimax,
        &opencode,
        &openrouter,
    ];
    if let Cmd::Hook { what } = &command {
        return hook(&store, &claude, what);
    }
    if let Cmd::Route {
        provider,
        path,
        repository,
        login,
    } = &command
    {
        let p = commands::find(&providers, provider)?;
        let (mut rules, version) = routing::load(&store)?;
        if version.is_empty() {
            rules.unmatched = routing::Unmatched::Unmanaged;
        }
        let location = routing::Location {
            path: path.canonicalize()?,
            repository: repository.clone(),
            login: login.clone(),
        };
        let decision = rules.preview(
            &store,
            p.id(),
            &location,
            &paths::config_file(),
            &paths::tokengauge_snapshot(),
        )?;
        println!("{}", serde_json::to_string_pretty(&decision)?);
        return Ok(());
    }
    if let Cmd::Run { name, args } = &command {
        return run(&store, &providers, name, args);
    }
    if let Cmd::Cli(words) = &command {
        let (target, args) = shorthand(&store, &providers, words)?;
        return run(&store, &providers, &target, &args);
    }
    if let Cmd::ShellInit { shell } = &command {
        let commands: Vec<&str> = providers
            .iter()
            .filter_map(|p| p.run_spec().map(|s| s.command))
            .collect();
        print!("{}", pins::shell_init(shell, &commands)?);
        return Ok(());
    }
    if matches!(command, Cmd::Status) && !store.root().exists() {
        let mut out = io::stdout();
        return commands::status(&store, &[], false, &mut out);
    }
    let seen = dirs::now(&providers);
    if let Some(doing) = command.needs_store()
        && !store.root().exists()
    {
        bail!(
            "not {doing}: there is no store at {}; `remuda import` or `remuda login` starts one, or set REMUDA_STORE in {} if yours is elsewhere",
            store.root().display(),
            units::env_hint()
        );
    }
    if let Cmd::Artifact(args) = &command {
        return artifacts::page::run(&store, &claude, args);
    }
    let service = dirs::is_service(matches!(
        command,
        Cmd::Refresh {
            scheduled: true,
            ..
        }
    ));
    if !service {
        dirs::record(&store, &seen);
    }
    if let Cmd::Serve { port, no_browser } = command {
        let plan = service.then(|| dirs::plan(dirs::recorded(&store).as_ref(), &seen, "serving"));
        for line in plan.iter().flat_map(|p| &p.skipped) {
            eprintln!("{line}");
        }
        let mut providers: Vec<Box<dyn crate::proxy::Inference>> = vec![
            Box::new(antigravity),
            Box::new(claude),
            Box::new(codex),
            Box::new(copilot),
            Box::new(cursor),
            Box::new(deepseek),
            Box::new(glm),
            Box::new(grok),
            Box::new(kimi),
            Box::new(minimax),
            Box::new(opencode),
            Box::new(openrouter),
        ];
        let mut left_out = Vec::new();
        if let Some(plan) = &plan {
            providers.retain(|p| plan.usable.iter().any(|id| id == p.id()));
            left_out = seen
                .homes
                .keys()
                .filter(|id| !plan.usable.contains(id))
                .cloned()
                .collect();
        }
        let (listener, port) = http::bind(port)?;
        let token = match served::taken_over(&paths::runtime_dir(), port) {
            Some(token) if service => token,
            _ => pkce::random()?,
        };
        let url = format!("http://127.0.0.1:{port}/#{token}");
        if let Err(e) = served::announce(&paths::runtime_dir(), port, &url) {
            eprintln!("warning: `remuda open` will not find this page: {e:#}");
        }
        if service {
            println!("remuda is serving http://127.0.0.1:{port}/; `remuda open` opens it");
        } else {
            println!(
                "remuda is serving {url}\nThe link carries its access token; keep it to yourself. Ctrl-C stops it."
            );
        }
        if !no_browser && !service {
            browser::open(&url);
        }
        let open: Box<dyn serve::Opener> = if no_browser {
            Box::new(serve::Nowhere)
        } else {
            Box::new(serve::Desktop)
        };
        let app = serve::App::new(
            store,
            serve::Places::from_env(),
            providers,
            token,
            port,
            open,
        )
        .leaving_out(left_out);
        let app = std::sync::Arc::new(app);
        serve::watch(app.clone());
        app.start();
        http::serve(app, listener, http::Limits::default());
        return Ok(());
    }
    let out = &mut io::stdout();

    if let Cmd::Login {
        name,
        on,
        provider,
        force,
        no_browser,
        browser: named,
        window,
        paste,
        no_paste,
    } = &command
    {
        let p = commands::find(&providers, provider)?;
        let set = config::load(&paths::config_file())
            .map(|l| l.config.login)
            .unwrap_or_default();
        let choice = browser::choose(
            named.as_deref().or(set.browser.as_deref()),
            window.unwrap_or(set.window),
        );
        let lines = stdin_lines();
        let open = |url: &str, profile: &Path| choice.open(url, profile);
        let prompt = commands::Prompt {
            open: &open,
            opens_in: (!no_browser && choice.displayed()).then(|| choice.describe()),
            lines: &lines,
            paste: pastes(*paste, *no_paste, &set),
            expect: None,
        };
        if let Some(machine) = on {
            return watch::login::cli(&store, machine, provider, name, prompt, out);
        }
        return commands::login(&store, p, name, *force, prompt, out);
    }
    if let Cmd::Export {
        file,
        moved,
        without_s3_keys,
        passphrase_file,
    } = &command
    {
        return export(
            &store,
            &providers,
            file.as_deref(),
            moved,
            !without_s3_keys,
            passphrase_file.as_deref(),
            out,
        );
    }
    if let Cmd::Watch { what } = &command {
        return watch::run(&store, what.as_ref(), false, out);
    }
    if let Cmd::ProxyHttps {
        cert,
        key,
        public_url,
        self_signed,
        replace,
        show,
        off,
    } = &command
    {
        let _lock = store.lock()?;
        let file = proxy::settings::File::at(store.root().join(".proxy.json"));
        let settings = if *off {
            file.disable_https()?
        } else if *self_signed {
            file.self_signed(public_url.as_deref(), *replace)?
        } else if *show {
            file.read()?
        } else {
            file.edit(|s| {
                if let (Some(certificate), Some(key)) = (cert, key) {
                    let https = proxy::settings::Https {
                        certificate: std::path::absolute(certificate)?,
                        key: std::path::absolute(key)?,
                    };
                    https.expires(fsx::now_ms())?;
                    s.https = Some(https);
                } else if public_url.is_none() {
                    bail!("supply --cert and --key, --public-url, or --off");
                }
                if let Some(url) = public_url {
                    s.public_url = Some(proxy::settings::public_origin(url)?);
                }
                Ok(())
            })?
        };
        if !show {
            writeln!(out, "Saved proxy settings")?;
        }
        if *show || *self_signed {
            if let Some(url) = &settings.public_url {
                writeln!(out, "Proxy URL: {url}")?;
            }
            let https = settings
                .https
                .context("no certificate configured on this proxy")?;
            let cert = https.metadata()?;
            writeln!(out, "SHA-256 fingerprint: {}", cert.fingerprint)?;
            if let Err(problem) = cert.validate(fsx::now_ms()) {
                writeln!(out, "Status: {problem}")?;
            } else if cert.self_issued
                && let Some(url) = settings.public_url
            {
                writeln!(out, "Pairing details: {url}#sha256={}", cert.fingerprint)?;
            }
            writeln!(out, "Certificate: {}", https.certificate.display())?;
            writeln!(out, "Expires: {}", fsx::rfc3339(cert.expires))?;
        }
        return Ok(());
    }
    if let Cmd::Remote { what } = &command {
        return remote_access(&store, what.as_ref(), out);
    }
    if let Cmd::Restore {
        file,
        force,
        passphrase_file,
        no_sign_in,
        paste,
        no_paste,
    } = &command
    {
        return restore(
            &store,
            &providers,
            file.as_deref(),
            *force,
            passphrase_file.as_deref(),
            Again {
                skip: *no_sign_in,
                paste: *paste,
                no_paste: *no_paste,
            },
            out,
        );
    }

    if let Cmd::Pin {
        name,
        remove,
        allow,
    } = &command
    {
        return pin(
            &store,
            &providers,
            name.as_deref(),
            remove.as_deref(),
            *allow,
        );
    }

    let _lock = store.lock()?;
    match command {
        Cmd::Use { name, discard } => {
            let (p, name) = commands::resolve(&store, &providers, &name)?;
            println!("{}", ops::switch_by(&store, p, &name, discard, By::Cli)?);
            gauge::nudge(&paths::tokengauge_snapshot());
            Ok(())
        }
        Cmd::Signout { provider, discard } => {
            let p = commands::find(&providers, &provider)?;
            let config = paths::config_file();
            println!(
                "{}",
                commands::sign_out(&store, &config, p, discard, By::Cli)?
            );
            gauge::nudge(&paths::tokengauge_snapshot());
            Ok(())
        }
        Cmd::List { json } => {
            let lives = commands::sync_all(&store, &providers)?;
            commands::list(&store, &lives, json, out)
        }
        Cmd::Status => {
            use std::io::IsTerminal;
            let styled = io::stdout().is_terminal() && std::env::var_os("NO_COLOR").is_none();
            let lives = commands::sync_all(&store, &providers)?;
            commands::status(&store, &lives, styled, out)
        }
        Cmd::Import {
            name,
            provider,
            force,
        } => {
            let p = commands::find(&providers, &provider)?;
            let state = ops::sync_live(&store, p)?;
            commands::import(&store, p, &state, &name, force, out)
        }
        Cmd::Refresh {
            name,
            force,
            within,
            ..
        } => {
            let plan =
                service.then(|| dirs::plan(dirs::recorded(&store).as_ref(), &seen, "refreshing"));
            for line in plan.iter().flat_map(|p| &p.skipped) {
                eprintln!("{line}");
            }
            let mut report = commands::Report::default();
            let result = (|| {
                let usable: Vec<&dyn Provider> = providers
                    .iter()
                    .copied()
                    .filter(|p| {
                        plan.as_ref()
                            .is_none_or(|plan| plan.usable.iter().any(|id| id == p.id()))
                    })
                    .collect();
                let only = name
                    .as_deref()
                    .map(|spec| commands::resolve(&store, &providers, spec))
                    .transpose()?
                    .filter(|(p, _)| usable.iter().any(|u| u.id() == p.id()));
                if name.is_some() && only.is_none() {
                    bail!(
                        "not refreshing {}: its CLI was skipped",
                        name.as_deref().unwrap_or_default()
                    );
                }
                let lives = commands::sync_all(&store, &usable)?;
                let scope = commands::RefreshScope {
                    only: only.as_ref().map(|(p, name)| (*p, name.as_str())),
                    force,
                    within_min: within,
                    snapshot: &paths::tokengauge_snapshot(),
                    active_after_ms: config::load(&paths::config_file())
                        .map(|l| l.config.refresh)
                        .unwrap_or_default()
                        .active_after_ms(),
                };
                commands::refresh(&store, &lives, scope, out, &mut io::stderr(), &mut report)
            })();
            if !report.refreshed.is_empty() {
                gauge::nudge(&paths::tokengauge_snapshot());
            }
            if let Some(plan) = &plan {
                let run = runs::Run::of(fsx::now_ms(), &plan.skipped, report, &result);
                runs::record(&store, &run);
                drop(_lock);
                notify::local(&store, &providers, &plan.usable);
                if let Err(error) = watch::run(&store, None, true, &mut io::sink()) {
                    eprintln!("warning: cannot check watched machines: {error}");
                }
            }
            result?;
            let skipped = plan.map_or(0, |p| p.skipped.len());
            if skipped > 0 {
                bail!("{skipped} CLI(s) skipped");
            }
            Ok(())
        }
        Cmd::Reset(action) => planned::run(
            action,
            &store,
            &providers,
            &paths::tokengauge_snapshot(),
            out,
        ),
        Cmd::Auto => {
            let lives = commands::sync_all(&store, &providers)?;
            commands::auto(
                &store,
                &lives,
                &paths::config_file(),
                &paths::tokengauge_snapshot(),
                out,
            )
        }
        Cmd::Doctor { json } => {
            let lives = commands::sync_all(&store, &providers)?;
            let here = std::env::current_dir().ok();
            let search = std::env::var_os("PATH");
            let now = fsx::now_ms();
            let vitals = doctor::vitals(&doctor::Checkup {
                store: &store,
                lives: &lives,
                units: &units::Manager::from_env(),
                linger: units::linger_flag().as_deref(),
                snapshot: &paths::tokengauge_snapshot(),
                config: &paths::config_file(),
                serving: served::serving(&paths::runtime_dir(), &units::Manager::from_env()),
                search: search.as_deref(),
                here: here.as_deref(),
                claude_settings: &paths::claude_settings(),
                now,
            });
            doctor::print(&vitals, now, json, out)
        }
        Cmd::Log { name, lines, json } => commands::log(
            &store,
            name.as_deref(),
            usize::try_from(lines).unwrap_or(usize::MAX),
            json,
            &jiff::tz::TimeZone::system(),
            out,
        ),
        Cmd::Remove { name } => {
            let (p, name) = commands::resolve(&store, &providers, &name)?;
            let state = ops::sync_live(&store, p)?;
            commands::remove(&store, &paths::config_file(), p, &state, &name, out)
        }
        Cmd::Env { name } => {
            let (p, name) = commands::resolve(&store, &providers, &name)?;
            commands::print_env(&store, p, &name, out)
        }
        Cmd::Label { name, text } => {
            let (p, name) = commands::resolve(&store, &providers, &name)?;
            commands::label(&store, p, &name, text.as_deref(), out)
        }
        Cmd::Rename { name, new_name } => {
            let (p, name) = commands::resolve(&store, &providers, &name)?;
            commands::rename(&store, &paths::config_file(), p, &name, &new_name, out)
        }
        Cmd::Login { .. }
        | Cmd::Export { .. }
        | Cmd::Restore { .. }
        | Cmd::Shims { .. }
        | Cmd::Route { .. }
        | Cmd::Run { .. }
        | Cmd::Cli(_)
        | Cmd::ShellInit { .. }
        | Cmd::Pin { .. }
        | Cmd::Serve { .. }
        | Cmd::Watch { .. }
        | Cmd::ProxyHttps { .. }
        | Cmd::Remote { .. }
        | Cmd::Open { .. }
        | Cmd::Completions { .. }
        | Cmd::Help { .. }
        | Cmd::Artifact(_)
        | Cmd::Hook { .. }
        | Cmd::SyncUnits { .. } => {
            unreachable!()
        }
    }
}
