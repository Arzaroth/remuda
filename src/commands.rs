use std::io::Write;
use std::path::Path;

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};

use crate::fsx::now_ms;
use crate::logbook::{self, Event, Kind};
use crate::ops::{self, LiveState};
use crate::provider::Provider;
use crate::session;
use crate::store::{Entry, Store, validate_name};
use remuda_core::capture::{LoginTarget, plan_shown, refuse_in_use, seat_shown, stored_message};

pub fn find<'a>(providers: &[&'a dyn Provider], id: &str) -> Result<&'a dyn Provider> {
    providers
        .iter()
        .find(|p| p.id() == id)
        .copied()
        .with_context(|| {
            let ids: Vec<&str> = providers.iter().map(|p| p.id()).collect();
            format!("no CLI called {id}: {}", ids.join(", "))
        })
}

/// [`ops::sign_out`], saying when auto mode will put a login back.
pub fn sign_out(
    store: &Store,
    config: &Path,
    p: &dyn Provider,
    discard: bool,
    by: logbook::By,
) -> Result<String> {
    let message = ops::sign_out(store, p, discard, by)?;
    let auto = crate::config::load(config)
        .ok()
        .is_some_and(|l| l.config.auto.get(p.id()).is_some_and(|a| a.enabled));
    Ok(if auto {
        format!(
            "{message}; auto mode is on for {} and will put a login back",
            p.name()
        )
    } else {
        message
    })
}

/// `provider/name`, or a bare name stored for exactly one CLI.
pub fn resolve<'a>(
    store: &Store,
    providers: &[&'a dyn Provider],
    spec: &str,
) -> Result<(&'a dyn Provider, String)> {
    if let Some((id, name)) = spec.split_once('/') {
        validate_name(name)?;
        return Ok((find(providers, id)?, name.to_owned()));
    }
    validate_name(spec)?;
    let mut hits = Vec::new();
    for p in providers {
        if store.get(p.id(), spec)?.is_some() {
            hits.push(*p);
        }
    }
    match hits.as_slice() {
        [p] => Ok((*p, spec.to_owned())),
        [] => bail!("no credential named {spec}"),
        many => {
            let named: Vec<String> = many.iter().map(|p| format!("{}/{spec}", p.id())).collect();
            bail!(
                "{spec} is stored for several CLIs, name one: {}",
                named.join(", ")
            )
        }
    }
}

pub struct Live<'a> {
    pub provider: &'a dyn Provider,
    pub state: LiveState,
}

/// One CLI's unreadable files do not stop the others from being listed or
/// refreshed.
pub fn sync_all<'a>(store: &Store, providers: &[&'a dyn Provider]) -> Result<Vec<Live<'a>>> {
    Ok(providers
        .iter()
        .map(|p| Live {
            provider: *p,
            state: ops::sync_live(store, *p).unwrap_or_else(|e| LiveState::Unreadable {
                error: format!("{e:#}"),
            }),
        })
        .collect())
}

fn human(ms: i64) -> String {
    let secs = ms.abs() / 1000;
    let span = match secs {
        s if s < 60 => format!("{s}s"),
        s if s < 3600 => format!("{}m", s / 60),
        s if s < 86_400 => format!("{}h", s / 3600),
        s => format!("{}d", s / 86_400),
    };
    if ms < 0 {
        format!("expired {span} ago")
    } else {
        format!("in {span}")
    }
}

fn display_name(e: &Entry) -> String {
    let name = match &e.meta.label {
        Some(label) => format!("{} ({label})", e.name),
        None => e.name.clone(),
    };
    if e.verified {
        name
    } else {
        format!("{name} [unverified]")
    }
}

pub const DEFAULT_PROVIDER: &str = "claude";

fn import_hint(p: &dyn Provider) -> String {
    if p.id() == DEFAULT_PROVIDER {
        "`remuda import <name>`".to_owned()
    } else {
        format!("`remuda import -p {} <name>`", p.id())
    }
}

fn state_json(live: &Live) -> Value {
    let id = live.provider.id();
    match &live.state {
        LiveState::SignedOut => json!({"provider": id, "state": "signed_out"}),
        LiveState::Foreign { what } => json!({"provider": id, "state": "foreign", "what": what}),
        LiveState::Unreadable { error } => {
            json!({"provider": id, "state": "unreadable", "error": error})
        }
        LiveState::Stored { name, synced } => {
            json!({"provider": id, "state": "stored", "name": name, "confirmed": synced})
        }
        LiveState::Unstored { email } => {
            json!({"provider": id, "state": "unstored", "email": email})
        }
    }
}

pub fn list_json(store: &Store, lives: &[Live]) -> Result<Value> {
    let mut rows = Vec::new();
    for live in lives {
        let p = live.provider;
        for e in store.list(p.id())? {
            rows.push(json!({
                "provider": p.id(),
                "name": e.name,
                "label": e.meta.label,
                "email": e.meta.email,
                "accountId": e.meta.account_id,
                "plan": plan_shown(p, &e),
                "active": live.state.active_name() == Some(e.name.as_str()),
                "running": session::in_use(store, p.id(), &e.name),
                "expiresAt": p.expires_at(&e.creds),
                "refreshTokenExpiresAt": p.refresh_expires_at(&e.creds),
                "verified": e.verified,
                "needsSignIn": ops::needs_sign_in(store, p, &e, now_ms()),
                "team": p.id() == "claude" && crate::claude::on_team(&e),
                "seat": seat_shown(p, &e),
                "region": e.creds.get("region").and_then(Value::as_str),
            }));
        }
    }
    let live: Vec<Value> = lives.iter().map(state_json).collect();
    Ok(json!({"store": store.root(), "credentials": rows, "live": live}))
}

pub fn sign_in_command(p: &dyn Provider, name: &str) -> String {
    if p.id() == DEFAULT_PROVIDER {
        format!("remuda login {name}")
    } else {
        format!("remuda login -p {} {name}", p.id())
    }
}

pub fn sign_in_warning(store: &Store, p: &dyn Provider, e: &Entry, now: i64) -> Option<String> {
    let reason = if ops::needs_sign_in(store, p, e, now) {
        "needs sign-in".to_owned()
    } else {
        let left = p.refresh_expires_at(&e.creds)?.saturating_sub(now);
        if left > 7 * 86_400_000 {
            return None;
        }
        format!("sign-in ends {}", human(left))
    };
    Some(format!("{reason}. Run `{}`", sign_in_command(p, &e.name)))
}

pub fn warn_before_run(store: &Store, p: &dyn Provider, name: Option<&str>) {
    let entry = if let Some(name) = name {
        store.get(p.id(), name).ok().flatten()
    } else {
        let Ok(entries) = store.list(p.id()) else {
            return;
        };
        if entries.is_empty() {
            return;
        }
        let Ok(Some(live)) = p.live() else { return };
        entries.into_iter().find(|e| {
            e.verified
                && p.refresh_token(&live)
                    .is_some_and(|token| p.refresh_token(&e.creds) == Some(token))
        })
    };
    if let Some(e) = entry
        && let Some(warning) = sign_in_warning(store, p, &e, now_ms())
    {
        eprintln!("remuda: {} {warning}", e.qualified());
    }
}

pub fn list(store: &Store, lives: &[Live], as_json: bool, out: &mut dyn Write) -> Result<()> {
    if as_json {
        writeln!(
            out,
            "{}",
            serde_json::to_string_pretty(&list_json(store, lives)?)?
        )?;
        return Ok(());
    }
    let now = now_ms();
    let mut printed = false;
    for live in lives {
        let p = live.provider;
        let entries = store.list(p.id())?;
        if entries.is_empty() && live.state == LiveState::SignedOut {
            continue;
        }
        if printed {
            writeln!(out)?;
        }
        printed = true;
        writeln!(out, "{}", p.name())?;
        let shown: Vec<String> = entries.iter().map(display_name).collect();
        let w = shown.iter().map(String::len).max().unwrap_or(0);
        let we = entries
            .iter()
            .map(|e| e.meta.email.len())
            .max()
            .unwrap_or(0);
        let plans: Vec<String> = entries.iter().map(|e| plan_shown(p, e)).collect();
        let wp = plans.iter().map(String::len).max().unwrap_or(0).max(8);
        for ((e, shown), plan) in entries.iter().zip(&shown).zip(&plans) {
            let mark = if live.state.active_name() == Some(e.name.as_str()) {
                "*"
            } else {
                " "
            };
            let access = p
                .expires_at(&e.creds)
                .map(|t| human(t - now))
                .unwrap_or_else(|| "-".into());
            let refresh = p
                .refresh_expires_at(&e.creds)
                .map(|t| format!(", refresh {}", human(t - now)))
                .unwrap_or_default();
            let running = if session::in_use(store, p.id(), &e.name) {
                ", in a run session"
            } else {
                ""
            };
            let warning = sign_in_warning(store, p, e, now)
                .map(|w| format!("  {w}"))
                .unwrap_or_default();
            writeln!(
                out,
                "{mark} {:w$}  {:we$}  {:wp$}  token {access}{refresh}{running}{warning}",
                shown, e.meta.email, plan
            )?;
        }
        match &live.state {
            LiveState::SignedOut => writeln!(out, "  signed out")?,
            LiveState::Foreign { what } => {
                writeln!(out, "  signed in with {what}, which remuda cannot store")?
            }
            LiveState::Unreadable { error } => writeln!(out, "  cannot read its login: {error}")?,
            LiveState::Unstored { email } => writeln!(
                out,
                "  signed into {}, which is not stored: {}",
                email.as_deref().unwrap_or("an unknown account"),
                import_hint(p)
            )?,
            LiveState::Stored {
                synced: false,
                name,
            } => writeln!(
                out,
                "  looks signed into {name}, but it could not be confirmed"
            )?,
            LiveState::Stored { .. } => {}
        }
    }
    if !printed {
        writeln!(out, "no stored credentials in {}", store.root().display())?;
    }
    Ok(())
}

/// How long ago, at most two units: "2h ago", "3d ago", "just now".
fn ago(ms: i64) -> String {
    let secs = ms.max(0) / 1000;
    match secs {
        s if s < 60 => "just now".to_owned(),
        s if s < 3600 => format!("{}m ago", s / 60),
        s if s < 86_400 => format!("{}h ago", s / 3600),
        s => format!("{}d ago", s / 86_400),
    }
}

fn modified_ms(path: &Path) -> Option<i64> {
    let at = std::fs::metadata(path).ok()?.modified().ok()?;
    i64::try_from(at.duration_since(std::time::UNIX_EPOCH).ok()?.as_millis()).ok()
}

/// Plain `remuda`: every stored login, which one each CLI uses, and when its
/// tokens were last written, by a refresh or by the CLI's own rotation synced
/// back. `styled` adds colour for a terminal.
pub fn status(store: &Store, lives: &[Live], styled: bool, out: &mut dyn Write) -> Result<()> {
    let now = now_ms();
    let mut rows: Vec<[String; 4]> = Vec::new();
    let mut used: Vec<bool> = Vec::new();
    let mut doubt = false;
    for live in lives {
        let p = live.provider;
        for e in store.list(p.id())? {
            let active = live.state.active_name() == Some(e.name.as_str());
            let unsure = matches!(
                live.state,
                LiveState::Unreadable { .. } | LiveState::Stored { synced: false, .. }
            ) && (active || matches!(live.state, LiveState::Unreadable { .. }));
            let mark = if session::in_use(store, p.id(), &e.name) {
                "run"
            } else if unsure {
                "?"
            } else if active {
                "●"
            } else {
                ""
            };
            doubt |= unsure;
            let fresh = modified_ms(&store.root().join(p.id()).join(format!("{}.json", e.name)))
                .map(|at| ago(now - at))
                .unwrap_or_else(|| "-".into());
            rows.push([p.id().to_owned(), e.name.clone(), mark.to_owned(), fresh]);
            used.push(active);
        }
    }
    if rows.is_empty() {
        writeln!(
            out,
            "no logins yet: `remuda login <name> [-p <cli>]` signs one in, `remuda import <name>` keeps the one a CLI uses"
        )?;
        return Ok(());
    }
    let head = ["cli", "login", "in use", "kept fresh"];
    let mut widths = head.map(|h| h.chars().count());
    for row in &rows {
        for (w, cell) in widths.iter_mut().zip(row) {
            *w = (*w).max(cell.chars().count());
        }
    }
    let pad = |text: &str, w: usize| format!("{text}{}", " ".repeat(w - text.chars().count()));
    let (dim, green, reset) = if styled {
        ("\x1b[2m", "\x1b[32m", "\x1b[0m")
    } else {
        ("", "", "")
    };
    let line: Vec<String> = head.iter().zip(widths).map(|(h, w)| pad(h, w)).collect();
    writeln!(out, "{dim}{}{reset}", line.join("  ").trim_end())?;
    for (row, active) in rows.iter().zip(used) {
        let mark = if active { green } else { "" };
        writeln!(
            out,
            "{}  {}  {mark}{}{reset}  {dim}{}{reset}",
            pad(&row[0], widths[0]),
            pad(&row[1], widths[1]),
            pad(&row[2], widths[2]),
            row[3],
        )?;
    }
    if doubt {
        writeln!(
            out,
            "{dim}? the CLI's login could not be read or confirmed: `remuda ls` says why{reset}"
        )?;
    }
    Ok(())
}

pub fn import(
    store: &Store,
    p: &dyn Provider,
    state: &LiveState,
    name: &str,
    force: bool,
    out: &mut dyn Write,
) -> Result<()> {
    let entry = remuda_core::capture::import(store, p, state, name, force)?;
    writeln!(out, "{}", stored_message(p, &entry))?;
    Ok(())
}

pub struct Prompt<'a> {
    /// Opens the sign-in page, in the login's own browser profile when it is
    /// asked for one; false when nothing could.
    pub open: &'a dyn Fn(&str, &Path) -> bool,
    /// Where `open` opens it; none when opening is not offered.
    pub opens_in: Option<String>,
    /// The lines typed, in order, until the input ends.
    pub lines: &'a std::sync::mpsc::Receiver<String>,
    /// A sign-in a browser on another machine can finish, where the CLI
    /// offers one.
    pub paste: bool,
    /// The account id and email the login must turn out to be, for a login
    /// another machine named.
    pub expect: Option<(&'a str, &'a str)>,
}

/// Prints the link first, so it can be opened anywhere; Enter opens it here.
pub fn login(
    store: &Store,
    p: &dyn Provider,
    name: &str,
    force: bool,
    prompt: Prompt,
    out: &mut dyn Write,
) -> Result<()> {
    let target = LoginTarget::read(store, p, name, force)?;
    if prompt.expect.is_some() && target.exists() {
        bail!("{}/{name} already exists", p.id());
    }
    let pending = p.begin_login(prompt.paste)?;
    let url = pending.url().to_owned();
    let profile = crate::browser::profile_dir(store.root(), p.id(), name);
    let browser = if pending.local_only() {
        "a browser on this machine"
    } else {
        "any browser"
    };
    writeln!(
        out,
        "Sign in to {} with the account to store as {name}, in {browser}:\n\n{url}\n",
        p.name()
    )?;
    if let Some(code) = pending.user_code() {
        writeln!(out, "Enter the code {code} there.\n")?;
    }
    let offer = match &prompt.opens_in {
        Some(place) => format!(", or press Enter to open it in {place}"),
        None => String::new(),
    };
    let open = |out: &mut dyn Write| -> Result<()> {
        let Some(place) = &prompt.opens_in else {
            return Ok(());
        };
        if (prompt.open)(&url, &profile) {
            writeln!(out, "Opened it in {place}.")?;
        } else {
            writeln!(
                out,
                "Could not open a browser here; open the link yourself."
            )?;
        }
        Ok(())
    };
    let done = if pending.needs_code() {
        let code = loop {
            write!(out, "Paste {}{offer}: ", pending.asks_for())?;
            out.flush()?;
            let line = prompt.lines.recv().map_err(|_| {
                anyhow::anyhow!("the input ended before {} was pasted", pending.asks_for())
            })?;
            if !line.trim().is_empty() {
                break line;
            }
            open(out)?;
        };
        let mut answers = serde_json::Map::new();
        for field in pending.fields() {
            match field.choices {
                [] => write!(out, "Paste {}, or press Enter to skip: ", field.label)?,
                [first, ..] => write!(
                    out,
                    "Pick {} ({}), or press Enter for {first}: ",
                    field.label,
                    field.choices.join(" or ")
                )?,
            }
            out.flush()?;
            let line = prompt.lines.recv().unwrap_or_default();
            answers.insert(field.name.to_owned(), json!(line.trim()));
        }
        pending.finish_with(Some(&code), &answers)
    } else {
        writeln!(out, "Waiting for the browser to finish{offer}...")?;
        std::thread::scope(|s| -> Result<_> {
            let worker = s.spawn(move || pending.finish(None));
            let mut listening = true;
            while listening && !worker.is_finished() {
                match prompt
                    .lines
                    .recv_timeout(std::time::Duration::from_millis(100))
                {
                    Ok(line) if line.trim().is_empty() => open(out)?,
                    Ok(_) | Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => listening = false,
                }
            }
            worker
                .join()
                .map_err(|_| anyhow::anyhow!("the sign-in stopped unexpectedly"))
        })?
    }?;
    if let Some((account, email)) = prompt.expect
        && done.identity.account_id != account
    {
        let kept = store.set_aside(p.id(), &done.identity.account_id, &done.creds)?;
        bail!(
            "that is {}, not {email}, the account {}/{name} was; nothing was stored, and its tokens are set aside in {}",
            done.identity.email,
            p.id(),
            kept.display()
        );
    }
    let entry = target.save(store, p, done, || Ok(()))?;
    writeln!(out, "{}", stored_message(p, &entry))?;
    Ok(())
}

/// Prints the shell line that puts a stored key in the environment.
pub fn print_env(store: &Store, p: &dyn Provider, name: &str, out: &mut dyn Write) -> Result<()> {
    let entry = store
        .get(p.id(), name)?
        .with_context(|| format!("no credential {}/{name}", p.id()))?;
    writeln!(out, "{}", p.env_line(&entry)?)?;
    Ok(())
}

pub struct RefreshScope<'a> {
    pub only: Option<(&'a dyn Provider, &'a str)>,
    pub force: bool,
    pub within_min: i64,
    pub snapshot: &'a Path,
    /// `config::Refresh::active_after_ms`.
    pub active_after_ms: Option<i64>,
}

#[derive(Debug, Default)]
pub struct Report {
    pub refreshed: Vec<String>,
    pub problems: Vec<String>,
}

impl Report {
    fn problem(&mut self, err: &mut dyn Write, line: String) -> Result<()> {
        writeln!(err, "{line}")?;
        self.problems.push(line);
        Ok(())
    }
}

#[derive(Debug)]
pub struct Failed(pub usize);

impl std::fmt::Display for Failed {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{} credential(s) failed to refresh", self.0)
    }
}

impl std::error::Error for Failed {}

pub fn refresh(
    store: &Store,
    lives: &[Live],
    scope: RefreshScope,
    out: &mut dyn Write,
    err: &mut dyn Write,
    report: &mut Report,
) -> Result<()> {
    for live in lives {
        let p = live.provider;
        if scope.only.is_some_and(|(only, _)| only.id() != p.id()) {
            continue;
        }
        if !p.renews() {
            continue;
        }
        if let LiveState::Unreadable { error } = &live.state {
            let why = format!("not refreshing, its login cannot be read: {error}");
            logbook::note_once(
                store,
                Event::new(Kind::Refresh, false, &why).about(p.id(), None),
            );
            report.problem(err, format!("{}: {why}", p.id()))?;
            continue;
        }
        for mut entry in store.list(p.id())? {
            if scope.only.is_some_and(|(_, name)| name != entry.name) {
                continue;
            }
            if !entry.verified {
                let why = "not refreshing, it does not match its sidecar";
                logbook::note_once(
                    store,
                    Event::new(Kind::Refresh, false, why).about(p.id(), Some(&entry.name)),
                );
                report.problem(err, format!("{}: {why}", entry.qualified()))?;
                continue;
            }
            if live.state.active_name() == Some(entry.name.as_str()) {
                let renewed = scope.active_after_ms.map(|after| {
                    ops::refresh_active_with_recovery(
                        store,
                        p,
                        &entry.name,
                        after,
                        |current, access, pending| {
                            crate::recovery::reserve(
                                store,
                                current,
                                access,
                                pending,
                                scope.snapshot,
                                after,
                                now_ms(),
                            )
                        },
                    )
                });
                match renewed {
                    Some(Ok(true)) => {
                        writeln!(out, "{}: refreshed while active", entry.qualified())?;
                        report.refreshed.push(entry.qualified());
                    }
                    Some(Err(e)) => report.problem(err, format!("{}: {e:#}", entry.qualified()))?,
                    Some(Ok(false)) | None if scope.only.is_some() => writeln!(
                        out,
                        "{}: active, {} refreshes it",
                        entry.qualified(),
                        p.name()
                    )?,
                    Some(Ok(false)) | None => {}
                }
                continue;
            }
            if session::in_use(store, p.id(), &entry.name) {
                if scope.only.is_some() {
                    writeln!(
                        out,
                        "{}: in a `remuda run` session, whose {} refreshes it",
                        entry.qualified(),
                        p.name()
                    )?;
                }
                continue;
            }
            let due = ops::expires_in_ms(p, &entry).is_none_or(|ms| ms < scope.within_min * 60_000);
            if !scope.force && !due {
                continue;
            }
            match ops::refresh_saved(store, p, &mut entry) {
                Ok(()) => {
                    writeln!(out, "{}: refreshed", entry.qualified())?;
                    report.refreshed.push(entry.qualified());
                }
                Err(e) => report.problem(err, format!("{}: {e:#}", entry.qualified()))?,
            }
        }
    }
    match report.problems.len() {
        0 => Ok(()),
        n => Err(Failed(n).into()),
    }
}

pub fn label(
    store: &Store,
    p: &dyn Provider,
    name: &str,
    text: Option<&str>,
    out: &mut dyn Write,
) -> Result<()> {
    let mut entry = store
        .get(p.id(), name)?
        .with_context(|| format!("no credential named {}/{name}", p.id()))?;
    if !entry.verified {
        bail!(
            "{} does not match its sidecar; `remuda ls` online identifies it first",
            entry.qualified()
        );
    }
    entry.meta.label = text
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::to_owned);
    store.save(&entry)?;
    match &entry.meta.label {
        Some(label) => writeln!(out, "labelled {} {label:?}", entry.qualified())?,
        None => writeln!(out, "cleared the label of {}", entry.qualified())?,
    }
    Ok(())
}

pub fn auto(
    store: &Store,
    lives: &[Live],
    path: &Path,
    snapshot: &Path,
    out: &mut dyn Write,
) -> Result<()> {
    let config = crate::config::load(path)?.config;
    if config.auto.is_empty() && config.warm.is_empty() {
        writeln!(
            out,
            "auto mode is set up for no CLI: open the page, or add an [auto.<cli>] section to {}",
            path.display()
        )?;
        return Ok(());
    }
    let mut usage = crate::gauge::read(snapshot);
    let switches = remuda_core::switches::switches(store);
    let now = jiff::Zoned::now();
    let at = now.timestamp().as_millisecond();
    let plans = if usage.is_some() && config.auto.values().any(|auto| auto.balance) {
        crate::planned::read(store, at)
    } else {
        Ok(Vec::new())
    };
    let mut first = true;
    for (id, auto) in &config.auto {
        let Some(live) = lives.iter().find(|l| l.provider.id() == id) else {
            continue;
        };
        if !first {
            writeln!(out)?;
        }
        first = false;
        let switched_at = switches.get(id).copied();
        if let (Ok(plans), Some(usage)) = (&plans, &mut usage) {
            crate::planned::forecast(plans, usage, at, id, Some(&live.state), switched_at);
        }
        let in_use = |name: &str| session::in_use(store, id, name);
        let cx = crate::auto::Context {
            schedules: &config.schedules,
            usage: usage.as_ref(),
            switched_at,
            now: &now,
            in_use: &in_use,
        };
        let decision = match &plans {
            Err(error) if auto.balance => crate::auto::Decision::hold(format!("{error:#}")),
            _ => crate::auto::assess(auto, live.provider, &live.state, &cx),
        };
        crate::auto::describe(
            live.provider.name(),
            auto,
            live.state.active_name(),
            &decision,
            out,
        )?;
    }
    if !config.warm.is_empty() {
        if !first {
            writeln!(out)?;
        }
        let active = |id: &str| -> Result<Option<String>, String> {
            let live = lives
                .iter()
                .find(|l| l.provider.id() == id)
                .ok_or_else(|| format!("remuda has no provider {id:?}"))?;
            crate::warm::active(&live.state)
        };
        for planned in crate::warm::plan(
            &config.warm,
            usage.as_ref(),
            &switches,
            &active,
            &|_, _| None,
            now.timestamp(),
        ) {
            writeln!(out, "{}", crate::warm::describe(&planned))?;
        }
    }
    Ok(())
}

/// The latest `lines` events, oldest first, in local time.
pub fn log(
    store: &Store,
    spec: Option<&str>,
    lines: usize,
    json: bool,
    tz: &jiff::tz::TimeZone,
    out: &mut dyn Write,
) -> Result<()> {
    let events = logbook::recent(store, spec, lines);
    if json {
        writeln!(out, "{}", serde_json::to_string_pretty(&events)?)?;
        return Ok(());
    }
    if events.is_empty() {
        match spec {
            Some(spec) => writeln!(out, "nothing logged about {spec}")?,
            None => writeln!(out, "nothing logged yet")?,
        }
        return Ok(());
    }
    let width = events.iter().map(|e| e.subject().len()).max().unwrap_or(0);
    for e in &events {
        let when = jiff::Timestamp::from_millisecond(e.at)
            .map(|t| {
                t.to_zoned(tz.clone())
                    .strftime("%Y-%m-%d %H:%M:%S")
                    .to_string()
            })
            .unwrap_or_default();
        let failed = if e.ok { "" } else { "failed: " };
        let by = match e.by {
            Some(logbook::By::Cli) => "  [cli]",
            Some(logbook::By::Page) => "  [page]",
            Some(logbook::By::Auto) => "  [auto mode]",
            Some(logbook::By::Hook) => "  [artifact hook]",
            None => "",
        };
        writeln!(
            out,
            "{when}  {:<7}  {:<width$}  {failed}{}{by}",
            e.kind.as_str(),
            e.subject(),
            e.message
        )?;
    }
    Ok(())
}

pub fn rename(
    store: &Store,
    config: &Path,
    p: &dyn Provider,
    from: &str,
    to: &str,
    out: &mut dyn Write,
) -> Result<()> {
    session::recover(store, &[p]);
    refuse_in_use(store, p, from)?;
    refuse_in_use(store, p, to)?;
    store.rename(p.id(), from, to)?;
    let profile = |name| crate::browser::profile_dir(store.root(), p.id(), name);
    if profile(from).exists() {
        let _ = std::fs::remove_dir_all(profile(to));
        if let Err(e) = std::fs::rename(profile(from), profile(to)) {
            eprintln!("warning: {from}'s browser profile stays under its old name: {e}");
        }
    }
    let message = format!("renamed {0}/{from} to {0}/{to}", p.id());
    logbook::note(
        store,
        Event::new(Kind::Store, true, &message).about(p.id(), Some(to)),
    );
    writeln!(out, "{message}")?;
    if let Err(e) = crate::config::rename_login(config, p.id(), from, to) {
        writeln!(
            out,
            "warning: {} still names {}/{from}: {e:#}",
            config.display(),
            p.id()
        )?;
    }
    Ok(())
}

pub fn remove(
    store: &Store,
    config: &Path,
    p: &dyn Provider,
    state: &LiveState,
    name: &str,
    out: &mut dyn Write,
) -> Result<()> {
    if state.active_name() == Some(name) {
        bail!(
            "{}/{name} is active; switch to another credential first",
            p.id()
        );
    }
    if let LiveState::Unreadable { error } = state {
        bail!(
            "not removing {}/{name}: which one is active is unknown: {error}",
            p.id()
        );
    }
    refuse_in_use(store, p, name)?;
    store.remove(p.id(), name)?;
    let profile = crate::browser::profile_dir(store.root(), p.id(), name);
    if let Err(e) = std::fs::remove_dir_all(&profile)
        && e.kind() != std::io::ErrorKind::NotFound
    {
        eprintln!("warning: could not remove {}: {e}", profile.display());
    }
    let message = format!("removed {}/{name}", p.id());
    logbook::note(
        store,
        Event::new(Kind::Store, true, &message).about(p.id(), Some(name)),
    );
    writeln!(out, "{message}")?;
    if let Err(e) = crate::config::forget_login(config, p.id(), name) {
        writeln!(
            out,
            "warning: {} still names {}/{name}: {e:#}",
            config.display(),
            p.id()
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {

    #[test]
    fn freshness_reads_in_one_unit() {
        assert_eq!(ago(20_000), "just now");
        assert_eq!(ago(5 * 60_000), "5m ago");
        assert_eq!(ago(2 * 3_600_000 + 1), "2h ago");
        assert_eq!(ago(3 * 86_400_000), "3d ago");
        assert_eq!(ago(-5), "just now");
    }
    use super::*;
    use crate::claude::OAUTH_KEY;
    use crate::fsx::write_json;
    use crate::ops::testing::*;
    use mockito::Matcher;

    fn text(buf: Vec<u8>) -> String {
        String::from_utf8(buf).unwrap()
    }

    fn live<'a>(e: &'a Env, state: LiveState) -> Vec<Live<'a>> {
        vec![Live {
            provider: &e.claude,
            state,
        }]
    }

    fn active(name: &str) -> LiveState {
        LiveState::Stored {
            name: name.into(),
            synced: true,
        }
    }

    #[test]
    fn durations_read_in_the_largest_whole_unit() {
        assert_eq!(human(30_000), "in 30s");
        assert_eq!(human(5 * 60_000), "in 5m");
        assert_eq!(human(3 * HOUR), "in 3h");
        assert_eq!(human(49 * HOUR), "in 2d");
        assert_eq!(human(-2 * HOUR), "expired 2h ago");
    }

    #[test]
    fn the_list_marks_the_active_credential_and_its_expiries() {
        let e = env(&OFFLINE);
        e.stored("perso", "u-perso", 2 * HOUR + 60_000);
        e.stored("work", "u-work", -HOUR);
        let mut out = Vec::new();
        list(&e.store, &live(&e, active("work")), false, &mut out).unwrap();
        let out = text(out);
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines[0], "Claude Code", "{out}");
        assert!(lines[1].starts_with("  perso"), "{out}");
        assert!(lines[1].contains("max "), "{out}");
        assert!(lines[1].contains("token in 2h, refresh in 20d"), "{out}");
        assert!(lines[2].starts_with("* work"), "{out}");
        assert!(lines[2].contains("token expired 1h ago"), "{out}");
        assert_eq!(lines.len(), 3, "{out}");
    }

    #[test]
    fn the_table_marks_a_login_it_cannot_be_sure_of() {
        let e = env(&OFFLINE);
        e.stored("perso", "u-perso", HOUR);
        e.stored("work", "u-work", HOUR);
        let table = |state: LiveState| {
            let mut out = Vec::new();
            status(&e.store, &live(&e, state), false, &mut out).unwrap();
            text(out)
        };

        let sure = table(active("work"));
        assert!(sure.contains("work   ●"), "{sure}");
        assert!(!sure.contains('?'), "{sure}");

        let unconfirmed = table(LiveState::Stored {
            name: "work".into(),
            synced: false,
        });
        assert!(unconfirmed.contains("work   ?"), "{unconfirmed}");
        assert!(unconfirmed.contains("perso         "), "{unconfirmed}");
        assert!(
            unconfirmed.ends_with("`remuda ls` says why\n"),
            "{unconfirmed}"
        );

        let unreadable = table(LiveState::Unreadable {
            error: "bad json".into(),
        });
        assert!(
            unreadable.contains("perso  ?") && unreadable.contains("work   ?"),
            "{unreadable}"
        );
    }

    #[test]
    fn the_list_says_when_the_live_login_is_not_accounted_for() {
        let e = env(&OFFLINE);
        let mut out = Vec::new();
        list(&e.store, &live(&e, LiveState::SignedOut), false, &mut out).unwrap();
        assert!(text(out).starts_with("no stored credentials in "));

        for (state, says) in [
            (
                LiveState::Unstored {
                    email: Some("x@example.com".into()),
                },
                "signed into x@example.com, which is not stored: `remuda import <name>`",
            ),
            (LiveState::Unstored { email: None }, "an unknown account"),
            (
                LiveState::Foreign {
                    what: "an API key".into(),
                },
                "signed in with an API key, which remuda cannot store",
            ),
            (
                LiveState::Stored {
                    name: "work".into(),
                    synced: false,
                },
                "could not be confirmed",
            ),
        ] {
            let mut out = Vec::new();
            list(&e.store, &live(&e, state), false, &mut out).unwrap();
            let out = text(out);
            assert!(out.starts_with("Claude Code\n"), "{out}");
            assert!(out.contains(says), "{out}");
        }

        e.stored("work", "u-work", HOUR);
        let mut out = Vec::new();
        list(&e.store, &live(&e, LiveState::SignedOut), false, &mut out).unwrap();
        assert!(text(out).ends_with("  signed out\n"));
    }

    #[test]
    fn the_json_list_is_what_other_tools_read() {
        let e = env(&OFFLINE);
        e.stored("work", "u-work", HOUR);
        let mut out = Vec::new();
        list(&e.store, &live(&e, active("work")), true, &mut out).unwrap();
        let v: Value = serde_json::from_slice(&out).unwrap();
        let row = &v["credentials"][0];
        assert_eq!(row["provider"], "claude");
        assert_eq!(row["name"], "work");
        assert_eq!(row["accountId"], crate::ops::testing::id("u-work"));
        assert_eq!(row["plan"], "max");
        assert_eq!(row["active"], true);
        assert!(row["expiresAt"].is_i64());
        assert_eq!(v["live"][0]["state"], "stored");
        assert!(v["store"].as_str().unwrap().ends_with("store"));
    }

    #[test]
    fn import_stores_the_live_login_once() {
        let e = env(&OFFLINE);
        e.sign_in(oauth("a1", "r1", HOUR), account("u-work"));
        let mut out = Vec::new();
        import(
            &e.store,
            &e.claude,
            &LiveState::Unstored { email: None },
            "work",
            false,
            &mut out,
        )
        .unwrap();
        assert_eq!(text(out), "stored claude/work (u-work@example.com, max)\n");
        assert_eq!(e.stored_refresh_token("work").as_deref(), Some("r1"));
        let stored = e.store.get("claude", "work").unwrap().unwrap();
        assert!(stored.creds.get("mcpOAuth").is_none());
        let logged = logbook::read(&e.store);
        assert_eq!(logged.len(), 1);
        assert_eq!(
            (logged[0].kind, logged[0].subject().as_str()),
            (Kind::Store, "claude/work")
        );

        let err = import(
            &e.store,
            &e.claude,
            &active("work"),
            "again",
            false,
            &mut Vec::new(),
        )
        .unwrap_err();
        assert!(err.to_string().contains("already stored as work"), "{err}");
    }

    fn profile_server(uuid: &str) -> mockito::ServerGuard {
        let mut server = mockito::Server::new();
        server
            .mock("GET", "/api/oauth/profile")
            .with_body(profile_body(uuid))
            .create();
        server
    }

    #[test]
    fn import_refuses_a_taken_name_or_a_second_copy_of_an_account() {
        let server = profile_server("u-perso");
        let e = env(&server.url());
        e.stored("work", "u-work", HOUR);
        e.stored("perso", "u-perso", HOUR);
        e.sign_in(oauth("new", "new", HOUR), account("u-perso"));
        let unstored = LiveState::Unstored { email: None };
        let run = |name: &str, force: bool| {
            import(&e.store, &e.claude, &unstored, name, force, &mut Vec::new())
                .unwrap_err()
                .to_string()
        };

        assert!(run("work", false).contains("--force"));
        assert!(run("work", true).contains("already stored as claude/perso"));
        assert!(run("../x", false).contains("not a usable name"));
    }

    #[test]
    fn the_same_account_on_another_team_is_another_login() {
        let mut server = mockito::Server::new();
        server
            .mock("GET", "/api/oauth/profile")
            .with_body(
                json!({"account": {"uuid": "u-perso", "email": "u-perso@example.com"},
                       "organization": {"uuid": "o-team", "organization_type": "claude_team"}})
                .to_string(),
            )
            .create();
        let e = env(&server.url());
        e.stored("perso", "u-perso", HOUR);
        let mut team = account("u-perso");
        team["organizationUuid"] = json!("o-team");
        e.sign_in(oauth("new", "new", HOUR), team);

        let unstored = LiveState::Unstored { email: None };
        import(
            &e.store,
            &e.claude,
            &unstored,
            "team",
            false,
            &mut Vec::new(),
        )
        .unwrap();

        let ids: Vec<String> = e
            .store
            .list("claude")
            .unwrap()
            .into_iter()
            .map(|e| e.meta.account_id)
            .collect();
        assert_eq!(ids, ["u-perso__o-1", "u-perso__o-team"]);
    }

    #[test]
    fn import_needs_a_signed_in_cli_that_says_who_it_is() {
        let e = env(&OFFLINE);
        let run = |state: LiveState| {
            import(&e.store, &e.claude, &state, "work", false, &mut Vec::new())
                .unwrap_err()
                .to_string()
        };
        assert!(run(LiveState::SignedOut).contains("not signed in"));

        write_json(
            &e.tmp.path().join(".credentials.json"),
            &oauth("a", "r", HOUR),
        )
        .unwrap();
        assert!(run(LiveState::Unstored { email: None }).contains("could not confirm whose"));
    }

    #[test]
    fn import_files_the_tokens_under_the_account_they_belong_to() {
        let server = profile_server("u-real");
        let e = env(&server.url());
        e.sign_in(oauth("a1", "r1", HOUR), account("u-stale"));
        let mut out = Vec::new();
        import(
            &e.store,
            &e.claude,
            &LiveState::Unstored { email: None },
            "work",
            false,
            &mut out,
        )
        .unwrap();
        let stored = e.store.get("claude", "work").unwrap().unwrap();
        assert_eq!(stored.meta.account_id, crate::ops::testing::id("u-real"));
        assert_eq!(stored.meta.oauth_account.unwrap()["accountUuid"], "u-real");
    }

    #[test]
    fn import_beside_stored_credentials_needs_a_confirmation() {
        let e = env(&OFFLINE);
        e.stored("perso", "u-perso", HOUR);
        e.sign_in(oauth("a1", "r1", HOUR), account("u-work"));
        let err = import(
            &e.store,
            &e.claude,
            &LiveState::Unstored { email: None },
            "work",
            false,
            &mut Vec::new(),
        )
        .unwrap_err();
        assert!(format!("{err:#}").contains("retry online"), "{err:#}");
        assert!(e.store.get("claude", "work").unwrap().is_none());
    }

    #[test]
    fn refresh_skips_the_active_and_the_fresh_and_renews_the_rest() {
        let mut server = mockito::Server::new();
        let token = server
            .mock("POST", "/v1/oauth/token")
            .match_body(Matcher::PartialJson(json!({
                "grant_type": "refresh_token",
                "refresh_token": "r-stale",
                "scope": "user:inference user:profile",
            })))
            .with_body(
                json!({
                    "access_token": "a-new", "refresh_token": "r-new", "expires_in": 28800,
                    "account": {"uuid": "u-stale"}
                })
                .to_string(),
            )
            .expect(1)
            .create();
        let e = env(&server.url());
        e.stored("active", "u-active", -HOUR);
        e.stored("fresh", "u-fresh", 5 * HOUR);
        e.stored("stale", "u-stale", 10 * 60_000);
        let mut out = Vec::new();
        let mut report = Report::default();
        refresh(
            &e.store,
            &live(&e, active("active")),
            RefreshScope {
                only: None,
                force: false,
                snapshot: Path::new(""),
                within_min: 60,
                active_after_ms: None,
            },
            &mut out,
            &mut Vec::new(),
            &mut report,
        )
        .unwrap();

        token.assert();
        assert_eq!(text(out), "claude/stale: refreshed\n");
        assert_eq!(report.refreshed, ["claude/stale"]);
        assert_eq!(e.stored_refresh_token("stale").as_deref(), Some("r-new"));
        let stale = e.store.get("claude", "stale").unwrap().unwrap();
        assert!(ops::expires_in_ms(&e.claude, &stale).unwrap() > 7 * HOUR);
        assert_eq!(
            e.stored_refresh_token("active").as_deref(),
            Some("r-active")
        );
        let logged = logbook::read(&e.store);
        assert_eq!(logged.len(), 1);
        assert_eq!(
            (
                logged[0].subject().as_str(),
                logged[0].ok,
                logged[0].message.as_str()
            ),
            ("claude/stale", true, "refreshed")
        );
    }

    fn renewing(server: &mut mockito::Server, expect: usize) -> mockito::Mock {
        server
            .mock("GET", "/api/oauth/profile")
            .with_body(ops::testing::profile_body("u-work"))
            .create();
        server
            .mock("POST", "/v1/oauth/token")
            .match_body(Matcher::PartialJson(
                json!({"grant_type": "refresh_token", "refresh_token": "r-work"}),
            ))
            .with_body(
                json!({
                    "access_token": "a-new", "refresh_token": "r-new", "expires_in": 28800,
                    "account": {"uuid": "u-work"}
                })
                .to_string(),
            )
            .expect(expect)
            .create()
    }

    fn refresh_live(e: &Env, active_after_ms: Option<i64>) -> (String, Report) {
        let providers: [&dyn Provider; 1] = [&e.claude];
        let lives = sync_all(&e.store, &providers).unwrap();
        assert_eq!(lives[0].state.active_name(), Some("work"));
        let (mut out, mut report) = (Vec::new(), Report::default());
        refresh(
            &e.store,
            &lives,
            RefreshScope {
                only: None,
                force: false,
                snapshot: Path::new(""),
                within_min: 60,
                active_after_ms,
            },
            &mut out,
            &mut Vec::new(),
            &mut report,
        )
        .unwrap();
        (text(out), report)
    }

    #[test]
    fn an_active_login_expired_past_the_grace_is_renewed_in_the_store_and_the_cli() {
        let mut server = mockito::Server::new();
        let token = renewing(&mut server, 1);
        let e = env(&server.url());
        e.stored("work", "u-work", -HOUR);
        e.sign_in(oauth("a-work", "r-work", -HOUR), account("u-work"));

        let (out, report) = refresh_live(&e, Some(15 * 60_000));

        token.assert();
        assert_eq!(out, "claude/work: refreshed while active\n");
        assert_eq!(report.refreshed, ["claude/work"]);
        assert_eq!(e.stored_refresh_token("work").as_deref(), Some("r-new"));
        assert_eq!(e.live_refresh_token().as_deref(), Some("r-new"));
        let file = crate::fsx::read_json(&e.tmp.path().join(".credentials.json"))
            .unwrap()
            .unwrap();
        assert_eq!(file["mcpOAuth"], json!({"srv": {"t": 1}}));
        let providers: [&dyn Provider; 1] = [&e.claude];
        let lives = sync_all(&e.store, &providers).unwrap();
        assert_eq!(lives[0].state.active_name(), Some("work"));
    }

    #[test]
    fn an_active_login_inside_the_grace_or_with_renewal_off_is_left_to_its_cli() {
        let mut server = mockito::Server::new();
        let token = renewing(&mut server, 0);
        let e = env(&server.url());
        e.stored("work", "u-work", -5 * 60_000);
        e.sign_in(oauth("a-work", "r-work", -5 * 60_000), account("u-work"));
        assert_eq!(refresh_live(&e, Some(15 * 60_000)).0, "");

        e.stored("work", "u-work", -HOUR);
        e.sign_in(oauth("a-work", "r-work", -HOUR), account("u-work"));
        assert_eq!(refresh_live(&e, None).0, "");

        e.stored("work", "u-work", 10 * 60_000);
        e.sign_in(oauth("a-work", "r-work", 10 * 60_000), account("u-work"));
        assert_eq!(refresh_live(&e, Some(0)).0, "");

        token.assert();
        assert_eq!(e.live_refresh_token().as_deref(), Some("r-work"));
    }

    #[test]
    fn newer_tokens_left_in_the_store_go_into_an_expired_live_login_without_refreshing() {
        let mut server = mockito::Server::new();
        let token = renewing(&mut server, 0);
        let e = env(&server.url());
        e.store
            .save(&Entry::new(
                "claude",
                "work",
                oauth("a-new", "r-new", 7 * HOUR),
                identity("u-work"),
                1,
            ))
            .unwrap();
        e.sign_in(oauth("a-work", "r-work", -HOUR), account("u-work"));

        let (out, report) = refresh_live(&e, Some(15 * 60_000));

        token.assert();
        assert_eq!(out, "claude/work: refreshed while active\n");
        assert_eq!(report.refreshed, ["claude/work"]);
        assert_eq!(e.live_refresh_token().as_deref(), Some("r-new"));
    }

    #[test]
    fn a_live_login_that_could_not_be_confirmed_is_never_renewed() {
        let e = env(&OFFLINE);
        e.stored("work", "u-work", -HOUR);
        e.sign_in(oauth("a-other", "r-other", -HOUR), account("u-work"));
        let providers: [&dyn Provider; 1] = [&e.claude];
        let lives = sync_all(&e.store, &providers).unwrap();
        assert!(matches!(
            &lives[0].state,
            LiveState::Stored { name, synced: false } if name == "work"
        ));

        assert!(!ops::refresh_active(&e.store, &e.claude, "work", 0).unwrap());
        assert_eq!(e.live_refresh_token().as_deref(), Some("r-other"));
        assert_eq!(e.stored_refresh_token("work").as_deref(), Some("r-work"));
    }

    #[test]
    fn an_active_login_a_run_session_holds_is_never_renewed() {
        let e = env(&OFFLINE);
        e.stored("work", "u-work", HOUR);
        let (_held, _, _) = session::start(&e.store, &e.claude, "work").unwrap();
        e.stored("work", "u-work", -HOUR);
        e.sign_in(oauth("a-work", "r-work", -HOUR), account("u-work"));

        assert!(!ops::refresh_active(&e.store, &e.claude, "work", 0).unwrap());
        assert_eq!(e.live_refresh_token().as_deref(), Some("r-work"));
    }

    #[test]
    fn an_unreadable_cli_is_listed_as_such_and_never_refreshed() {
        let e = env(&OFFLINE);
        e.stored("work", "u-work", -HOUR);
        std::fs::write(e.tmp.path().join(".credentials.json"), "{ torn").unwrap();
        let providers: [&dyn Provider; 1] = [&e.claude];
        let lives = sync_all(&e.store, &providers).unwrap();
        assert!(matches!(lives[0].state, LiveState::Unreadable { .. }));

        let mut out = Vec::new();
        list(&e.store, &lives, false, &mut out).unwrap();
        assert!(text(out).contains("cannot read its login"));

        let mut err = Vec::new();
        let result = refresh(
            &e.store,
            &lives,
            RefreshScope {
                only: None,
                force: true,
                snapshot: Path::new(""),
                within_min: 60,
                active_after_ms: None,
            },
            &mut Vec::new(),
            &mut err,
            &mut Report::default(),
        );
        assert!(result.is_err());
        assert!(text(err).contains("not refreshing"));
        assert_eq!(e.stored_refresh_token("work").as_deref(), Some("r-work"));
        let logged = logbook::read(&e.store);
        assert_eq!(
            (logged[0].subject().as_str(), logged[0].ok),
            ("claude", false)
        );
    }

    #[test]
    fn refresh_by_name_leaves_the_same_name_under_another_cli_alone() {
        use crate::codex::{Api as CodexApi, Codex};
        let mut server = mockito::Server::new();
        let token = server
            .mock("POST", "/v1/oauth/token")
            .with_body(json!({"access_token": "a-new", "expires_in": 28800}).to_string())
            .expect(1)
            .create();
        let e = env(&server.url());
        let codex = Codex::at(e.tmp.path(), CodexApi::local(&OFFLINE), 0);
        e.stored("work", "u-work", HOUR);
        let codex_work = json!({"tokens": {"access_token": "x", "refresh_token": "cr"}});
        e.store
            .save(&Entry::new(
                "codex",
                "work",
                codex_work.clone(),
                identity("seat"),
                1,
            ))
            .unwrap();
        let lives = vec![
            Live {
                provider: &e.claude,
                state: LiveState::SignedOut,
            },
            Live {
                provider: &codex,
                state: LiveState::SignedOut,
            },
        ];
        let mut out = Vec::new();
        refresh(
            &e.store,
            &lives,
            RefreshScope {
                only: Some((&e.claude, "work")),
                force: true,
                snapshot: Path::new(""),
                within_min: 60,
                active_after_ms: None,
            },
            &mut out,
            &mut Vec::new(),
            &mut Report::default(),
        )
        .unwrap();
        token.assert();
        assert_eq!(text(out), "claude/work: refreshed\n");
        assert_eq!(
            e.store.get("codex", "work").unwrap().unwrap().creds,
            codex_work
        );
    }

    #[test]
    fn a_credential_with_no_known_expiry_is_always_due() {
        let mut server = mockito::Server::new();
        let token = server
            .mock("POST", "/v1/oauth/token")
            .with_body(json!({"access_token": "a-new", "expires_in": 28800}).to_string())
            .expect(1)
            .create();
        let e = env(&server.url());
        let mut creds = oauth("a", "r", HOUR);
        creds[OAUTH_KEY]
            .as_object_mut()
            .unwrap()
            .remove("expiresAt");
        e.store
            .save(&Entry::new("claude", "old", creds, identity("u-old"), 1))
            .unwrap();
        let mut out = Vec::new();
        refresh(
            &e.store,
            &live(&e, LiveState::SignedOut),
            RefreshScope {
                only: None,
                force: false,
                snapshot: Path::new(""),
                within_min: 60,
                active_after_ms: None,
            },
            &mut out,
            &mut Vec::new(),
            &mut Report::default(),
        )
        .unwrap();
        token.assert();
        assert_eq!(text(out), "claude/old: refreshed\n");
    }

    #[test]
    fn refresh_by_name_says_why_it_leaves_the_active_one_alone() {
        let e = env(&OFFLINE);
        e.stored("active", "u-active", -HOUR);
        e.stored("other", "u-other", -HOUR);
        let mut out = Vec::new();
        let mut report = Report::default();
        refresh(
            &e.store,
            &live(&e, active("active")),
            RefreshScope {
                only: Some((&e.claude, "active")),
                force: true,
                snapshot: Path::new(""),
                within_min: 60,
                active_after_ms: None,
            },
            &mut out,
            &mut Vec::new(),
            &mut report,
        )
        .unwrap();
        assert_eq!(
            text(out),
            "claude/active: active, Claude Code refreshes it\n"
        );
        assert!(report.refreshed.is_empty() && report.problems.is_empty());
    }

    #[test]
    fn a_rejected_refresh_is_reported_and_the_run_fails() {
        let mut server = mockito::Server::new();
        server
            .mock("POST", "/v1/oauth/token")
            .with_status(400)
            .with_body(r#"{"error":"invalid_grant"}"#)
            .create();
        let e = env(&server.url());
        e.stored("dead", "u-dead", HOUR);
        let (mut err, mut report) = (Vec::new(), Report::default());
        let result = refresh(
            &e.store,
            &live(&e, LiveState::SignedOut),
            RefreshScope {
                only: Some((&e.claude, "dead")),
                force: true,
                snapshot: Path::new(""),
                within_min: 60,
                active_after_ms: None,
            },
            &mut Vec::new(),
            &mut err,
            &mut report,
        );
        assert!(result.unwrap_err().downcast_ref::<Failed>().is_some());
        assert_eq!(report.problems.len(), 1);
        assert!(report.problems[0].starts_with("claude/dead: the refresh token was rejected"));
        assert!(text(err).contains("claude/dead: the refresh token was rejected"));
        assert_eq!(e.stored_refresh_token("dead").as_deref(), Some("r-dead"));
        let lives = live(&e, LiveState::SignedOut);
        let state = list_json(&e.store, &lives).unwrap();
        assert_eq!(state["credentials"][0]["needsSignIn"], true);
        let mut out = vec![];
        list(&e.store, &lives, false, &mut out).unwrap();
        assert!(text(out).contains("needs sign-in. Run `remuda login dead`"));
        let mut entry = e.store.get("claude", "dead").unwrap().unwrap();
        entry.creds[OAUTH_KEY]["refreshToken"] = json!("rotated");
        assert!(!ops::needs_sign_in(&e.store, &e.claude, &entry, now_ms()));
        entry.creds[OAUTH_KEY]["refreshToken"] = json!("r-dead");
        entry.meta.captured_at += 1;
        assert!(!ops::needs_sign_in(&e.store, &e.claude, &entry, now_ms()));
    }

    #[test]
    fn temporary_refresh_failures_leave_the_warning_deadline_alone() {
        let mut server = mockito::Server::new();
        server
            .mock("POST", "/v1/oauth/token")
            .with_status(503)
            .with_body(r#"{"error":"invalid_grant"}"#)
            .create();
        let e = env(&server.url());
        e.stored("work", "u-work", HOUR);
        let mut entry = e.store.get("claude", "work").unwrap().unwrap();
        assert!(ops::refresh_saved(&e.store, &e.claude, &mut entry).is_err());
        let end = e.claude.refresh_expires_at(&entry.creds).unwrap();
        let at = |now| sign_in_warning(&e.store, &e.claude, &entry, now);
        assert!(at(end - 168 * HOUR - 1).is_none());
        assert_eq!(
            at(end - 168 * HOUR).unwrap(),
            "sign-in ends in 7d. Run `remuda login work`"
        );
        assert!(at(end).unwrap().starts_with("needs sign-in"));
    }

    /// The verifier each code exchange sent, for checking against the
    /// challenge the authorize URL carried.
    type Verifiers = std::sync::Arc<std::sync::Mutex<Vec<String>>>;

    fn login_server(uuid: &str) -> (mockito::ServerGuard, Verifiers) {
        let mut server = mockito::Server::new();
        let verifiers = Verifiers::default();
        let seen = verifiers.clone();
        server
            .mock("POST", "/v1/oauth/token")
            .match_body(Matcher::PartialJson(json!({
                "grant_type": "authorization_code",
                "code": "the-code",
                "redirect_uri": "https://platform.claude.com/oauth/code/callback",
            })))
            .with_body_from_request(move |req| {
                let body: Value = serde_json::from_slice(req.body().unwrap()).unwrap();
                seen.lock().unwrap().push(
                    body["code_verifier"]
                        .as_str()
                        .unwrap_or_default()
                        .to_owned(),
                );
                json!({
                    "access_token": "a-login", "refresh_token": "r-login", "expires_in": 28800,
                    "refresh_token_expires_in": 2_592_000, "scope": "user:inference user:profile"
                })
                .to_string()
                .into_bytes()
            })
            .create();
        server
            .mock("GET", "/api/oauth/profile")
            .match_header("authorization", "Bearer a-login")
            .with_body(profile_body(uuid))
            .create();
        (server, verifiers)
    }

    fn state_of(url: &str) -> String {
        let url = reqwest::Url::parse(url).unwrap();
        url.query_pairs()
            .find(|(k, _)| k == "state")
            .unwrap()
            .1
            .into_owned()
    }

    /// Lines that press Enter, and an opener that answers with the code the
    /// page it opened would show.
    fn pasting() -> (
        std::sync::mpsc::Receiver<String>,
        impl Fn(&str, &Path) -> bool,
    ) {
        let (tx, lines) = std::sync::mpsc::channel();
        tx.send(String::new()).unwrap();
        let open = move |url: &str, _: &Path| {
            tx.send(format!("the-code#{}", state_of(url))).unwrap();
            true
        };
        (lines, open)
    }

    #[test]
    fn a_login_another_machine_named_must_be_the_same_account() {
        let (server, _) = login_server("u-new");
        let e = env(&server.url());
        let (lines, open) = pasting();
        let prompt = |expect| Prompt {
            open: &open,
            opens_in: Some("a test browser".into()),
            lines: &lines,
            paste: true,
            expect,
        };

        let error = login(
            &e.store,
            &e.claude,
            "work",
            false,
            prompt(Some(("u-old", "old@example.com"))),
            &mut Vec::new(),
        )
        .unwrap_err();
        let error = error.to_string();
        let (said, kept) = error
            .split_once(", and its tokens are set aside in ")
            .unwrap();
        assert_eq!(
            said,
            "that is u-new@example.com, not old@example.com, the account claude/work was; nothing was stored"
        );
        assert!(e.store.get("claude", "work").unwrap().is_none());
        let kept: Value = serde_json::from_str(&std::fs::read_to_string(kept).unwrap()).unwrap();
        assert!(kept[OAUTH_KEY]["refreshToken"].is_string(), "{kept}");
    }

    #[test]
    fn login_exchanges_the_pasted_code_and_stores_the_account() {
        let (server, verifiers) = login_server("u-new");
        let e = env(&server.url());
        let opened = std::cell::RefCell::new(String::new());
        let (tx, lines) = std::sync::mpsc::channel();
        tx.send(String::new()).unwrap();
        let open = |url: &str, _: &Path| {
            *opened.borrow_mut() = url.to_owned();
            tx.send(format!("the-code#{}\n", state_of(url))).unwrap();
            true
        };
        let mut out = Vec::new();

        login(
            &e.store,
            &e.claude,
            "new",
            false,
            Prompt {
                open: &open,
                opens_in: Some("a test browser".into()),
                lines: &lines,
                paste: true,
                expect: None,
            },
            &mut out,
        )
        .unwrap();

        let out = text(out);
        assert!(out.starts_with("Sign in to "), "{out}");
        assert!(
            out.contains("https://claude.com/cai/oauth/authorize?"),
            "{out}"
        );
        assert!(
            out.ends_with("stored claude/new (u-new@example.com, pro)\n"),
            "{out}"
        );
        let challenge = reqwest::Url::parse(&opened.borrow())
            .unwrap()
            .query_pairs()
            .find(|(k, _)| k == "code_challenge")
            .unwrap()
            .1
            .into_owned();
        assert_eq!(
            verifiers
                .lock()
                .unwrap()
                .iter()
                .map(|v| crate::pkce::challenge(v))
                .collect::<Vec<_>>(),
            [challenge]
        );
        let entry = e.store.get("claude", "new").unwrap().unwrap();
        assert_eq!(e.stored_refresh_token("new").as_deref(), Some("r-login"));
        let logged = logbook::read(&e.store);
        assert_eq!(
            (logged[0].kind, logged[0].subject().as_str()),
            (Kind::Store, "claude/new")
        );
        assert!(
            logged[0]
                .message
                .starts_with("signed in and stored claude/new")
        );
        assert_eq!(
            entry.meta.oauth_account.as_ref().unwrap()["fullName"],
            "Someone"
        );
        assert_eq!(
            entry.creds[OAUTH_KEY]["rateLimitTier"],
            "default_claude_pro"
        );
    }

    #[test]
    fn a_codex_device_login_prints_the_code_to_enter() {
        let mut server = mockito::Server::new();
        server
            .mock("POST", "/api/accounts/deviceauth/usercode")
            .with_body(
                json!({"device_auth_id": "da-1", "user_code": "ABCD-1234", "interval": 1})
                    .to_string(),
            )
            .create();
        server
            .mock("POST", "/api/accounts/deviceauth/token")
            .with_status(400)
            .create();
        let e = env(&OFFLINE);
        let codex =
            crate::codex::Codex::at(e.tmp.path(), crate::codex::Api::local(&server.url()), 0);
        let (_, lines) = std::sync::mpsc::channel();
        let mut out = Vec::new();

        let err = login(
            &e.store,
            &codex,
            "new",
            false,
            Prompt {
                open: &|_, _| false,
                opens_in: None,
                lines: &lines,
                paste: true,
                expect: None,
            },
            &mut out,
        )
        .unwrap_err();

        let out = text(out);
        assert!(out.contains("in any browser:"), "{out}");
        assert!(out.contains("/codex/device"), "{out}");
        assert!(out.contains("Enter the code ABCD-1234 there."), "{out}");
        assert!(err.to_string().contains("400"), "{err}");
        assert!(e.store.get("codex", "new").unwrap().is_none());
    }

    #[test]
    fn login_refuses_a_code_from_another_attempt() {
        let (server, _) = login_server("u-new");
        let e = env(&server.url());
        let (tx, lines) = std::sync::mpsc::channel();
        tx.send("the-code#forged".to_owned()).unwrap();
        let err = login(
            &e.store,
            &e.claude,
            "new",
            false,
            Prompt {
                open: &|_, _| false,
                opens_in: None,
                lines: &lines,
                paste: true,
                expect: None,
            },
            &mut Vec::new(),
        )
        .unwrap_err();
        assert!(err.to_string().contains("another login attempt"), "{err}");
        assert!(e.store.get("claude", "new").unwrap().is_none());
    }

    #[test]
    fn login_will_not_store_an_account_twice() {
        let (server, _) = login_server("u-work");
        let e = env(&server.url());
        e.stored("work", "u-work", HOUR);
        let (lines, open) = pasting();

        let err = login(
            &e.store,
            &e.claude,
            "again",
            false,
            Prompt {
                open: &open,
                opens_in: Some("a test browser".into()),
                lines: &lines,
                paste: true,
                expect: None,
            },
            &mut Vec::new(),
        )
        .unwrap_err();
        assert!(
            err.to_string().contains("already stored as claude/work"),
            "{err}"
        );
    }

    #[test]
    fn signing_a_login_in_again_keeps_its_label_for_the_same_account_only() {
        let again = |uuid: &str| {
            let (server, _) = login_server(uuid);
            let e = env(&server.url());
            e.stored("work", "u-work", HOUR);
            label(
                &e.store,
                &e.claude,
                "work",
                Some("day job"),
                &mut Vec::new(),
            )
            .unwrap();
            let (lines, open) = pasting();
            login(
                &e.store,
                &e.claude,
                "work",
                true,
                Prompt {
                    open: &open,
                    opens_in: Some("a test browser".into()),
                    lines: &lines,
                    paste: true,
                    expect: None,
                },
                &mut Vec::new(),
            )
            .unwrap();
            assert_eq!(e.stored_refresh_token("work").as_deref(), Some("r-login"));
            let stored = e.store.get("claude", "work").unwrap().unwrap();
            assert_eq!(stored.meta.account_id, crate::ops::testing::id(uuid));
            stored.meta.label
        };
        assert_eq!(again("u-work").as_deref(), Some("day job"));
        assert_eq!(again("u-other"), None);
    }

    #[test]
    fn signing_in_updates_only_the_matching_active_account() {
        for (account_id, force, active, success) in [
            ("u-work", false, "work", true),
            ("u-work", true, "work", true),
            ("u-other", true, "work", false),
            ("u-other", false, "home", false),
            ("u-work", false, "home", true),
        ] {
            let (server, _) = login_server(account_id);
            let e = env(&server.url());
            e.stored("work", "u-work", -HOUR);
            e.stored("home", "u-home", HOUR);
            let old = e.store.get("claude", active).unwrap().unwrap();
            e.sign_in(old.creds, account(&format!("u-{active}")));
            let (lines, open) = pasting();
            let result = login(
                &e.store,
                &e.claude,
                "work",
                force,
                Prompt {
                    open: &open,
                    opens_in: Some("test".into()),
                    lines: &lines,
                    paste: true,
                    expect: None,
                },
                &mut Vec::new(),
            );
            assert_eq!(result.is_ok(), success, "{result:?}");
            let expected = if success { "r-login" } else { "r-work" };
            assert_eq!(e.stored_refresh_token("work").as_deref(), Some(expected));
            assert_eq!(
                e.live_refresh_token().as_deref(),
                Some(if active == "work" { expected } else { "r-home" })
            );
            let file = |name| {
                crate::fsx::read_json(&e.tmp.path().join(name))
                    .unwrap()
                    .unwrap()
            };
            assert_eq!(file(".credentials.json")["mcpOAuth"]["srv"]["t"], 1);
            assert_eq!(file(".claude.json")["numStartups"], 7);
        }
    }

    #[test]
    fn a_changed_target_stops_sign_in_even_with_force() {
        let e = env(&OFFLINE);
        let target = || LoginTarget::read(&e.store, &e.claude, "work", true).unwrap();
        let create = target();
        e.stored("work", "u-work", HOUR);
        let replace = target();
        e.stored("work", "u-other", HOUR);
        for pending in [create, replace] {
            let done = crate::provider::Login {
                creds: oauth("new", "new", HOUR),
                identity: identity("u-work"),
            };
            let error = pending
                .save(&e.store, &e.claude, done, || Ok(()))
                .unwrap_err();
            assert!(error.to_string().contains("changed while signing in"));
            assert_eq!(e.stored_refresh_token("work").as_deref(), Some("r-work"));
        }
    }

    #[test]
    fn remove_keeps_the_active_credential() {
        let e = env(&OFFLINE);
        e.stored("work", "u-work", HOUR);
        let err = remove(
            &e.store,
            &e.tmp.path().join("config.toml"),
            &e.claude,
            &active("work"),
            "work",
            &mut Vec::new(),
        )
        .unwrap_err();
        assert!(err.to_string().contains("is active"), "{err}");

        let mut out = Vec::new();
        remove(
            &e.store,
            &e.tmp.path().join("config.toml"),
            &e.claude,
            &LiveState::SignedOut,
            "work",
            &mut out,
        )
        .unwrap();
        assert_eq!(text(out), "removed claude/work\n");
        assert!(e.store.get("claude", "work").unwrap().is_none());
    }

    #[test]
    fn a_team_login_lists_the_seat_its_tiers_say() {
        let e = env(&OFFLINE);
        e.stored("work", "u-work", HOUR);
        let shown = |token_tier: &str, account: Value| {
            let mut entry = e.store.get("claude", "work").unwrap().unwrap();
            entry.creds[OAUTH_KEY]["subscriptionType"] = json!("team");
            entry.creds[OAUTH_KEY]["rateLimitTier"] = json!(token_tier);
            entry.meta.oauth_account = Some(account);
            plan_shown(&e.claude, &entry)
        };
        assert_eq!(
            shown(
                "default_raven",
                json!({"seatTier": "team_tier_1", "userRateLimitTier": "default_claude_max_5x"})
            ),
            "team premium",
            "Claude Code's account block names the seat's own tier"
        );
        assert_eq!(
            shown("default_claude_max_5x", json!({"seatTier": "team_tier_1"})),
            "team premium",
            "remuda's sign-in puts the seat's tier on the token"
        );
        assert_eq!(
            shown("default_raven", json!({"seatTier": "team_standard"})),
            "team standard"
        );
        assert_eq!(
            shown("default_raven", json!({"seatTier": "team_tier_1"})),
            "team",
            "a seat tier nothing explains is not shown"
        );

        let mut bare = e.store.get("claude", "work").unwrap().unwrap();
        bare.creds[OAUTH_KEY]
            .as_object_mut()
            .unwrap()
            .remove("subscriptionType");
        bare.meta.oauth_account = Some(json!({"seatTier": "team_standard"}));
        assert_eq!(
            plan_shown(&e.claude, &bare),
            "team standard",
            "a token that names no plan, on a Team seat its profile reports"
        );

        let mut max = e.store.get("claude", "work").unwrap().unwrap();
        max.creds[OAUTH_KEY]["rateLimitTier"] = json!("default_claude_max_20x");
        assert_eq!(plan_shown(&e.claude, &max), "ultra");
        max.creds[OAUTH_KEY]["subscriptionType"] = json!("max");
        max.meta.oauth_account = Some(json!({"seatTier": "team_premium"}));
        assert_eq!(
            plan_shown(&e.claude, &max),
            "ultra",
            "a login that left Team keeps no seat its profile last reported"
        );
        max.creds[OAUTH_KEY]["subscriptionType"] = json!("enterprise");
        max.creds[OAUTH_KEY]["rateLimitTier"] = json!("default_claude_max_5x");
        assert_eq!(
            plan_shown(&e.claude, &max),
            "enterprise 5x",
            "only a Max subscription is renamed after its tier"
        );

        let mut team = max;
        team.creds[OAUTH_KEY]["subscriptionType"] = json!("team");
        team.creds[OAUTH_KEY]["rateLimitTier"] = json!("default_raven");
        team.meta.oauth_account = Some(json!({"seatTier": "team_standard"}));
        e.store.save(&team).unwrap();
        let mut out = Vec::new();
        list(&e.store, &live(&e, active("work")), true, &mut out).unwrap();
        let v: Value = serde_json::from_slice(&out).unwrap();
        let row = &v["credentials"][0];
        assert_eq!(
            (&row["plan"], &row["team"], &row["seat"]),
            (&json!("team standard"), &json!(true), &json!("standard"))
        );
        assert!(row.get("reportedSeat").is_none());
    }

    #[test]
    fn a_label_shows_beside_the_name_until_it_is_cleared() {
        let e = env(&OFFLINE);
        e.stored("work", "u-work", HOUR);
        let mut out = Vec::new();
        label(&e.store, &e.claude, "work", Some("  Job Max  "), &mut out).unwrap();
        assert_eq!(text(out), "labelled claude/work \"Job Max\"\n");

        let mut out = Vec::new();
        list(&e.store, &live(&e, active("work")), false, &mut out).unwrap();
        assert!(text(out).contains("* work (Job Max)  "));
        let mut out = Vec::new();
        list(&e.store, &live(&e, active("work")), true, &mut out).unwrap();
        let v: Value = serde_json::from_slice(&out).unwrap();
        assert_eq!(v["credentials"][0]["label"], "Job Max");

        let mut out = Vec::new();
        label(&e.store, &e.claude, "work", Some(" "), &mut out).unwrap();
        assert_eq!(text(out), "cleared the label of claude/work\n");
        assert!(
            e.store
                .get("claude", "work")
                .unwrap()
                .unwrap()
                .meta
                .label
                .is_none()
        );
        assert!(label(&e.store, &e.claude, "nope", None, &mut Vec::new()).is_err());
    }

    #[test]
    fn an_unverified_credential_is_marked_and_neither_refreshed_nor_labelled() {
        let e = env(&OFFLINE);
        e.stored("work", "u-work", -HOUR);
        crate::fsx::write_json(
            &e.store.root().join("claude/work.json"),
            &oauth("a-torn", "r-torn", -HOUR),
        )
        .unwrap();
        let lives = live(&e, LiveState::SignedOut);

        let mut out = Vec::new();
        list(&e.store, &lives, false, &mut out).unwrap();
        assert!(text(out).contains("work [unverified]"));

        let mut err = Vec::new();
        let result = refresh(
            &e.store,
            &lives,
            RefreshScope {
                only: None,
                force: true,
                snapshot: Path::new(""),
                within_min: 60,
                active_after_ms: None,
            },
            &mut Vec::new(),
            &mut err,
            &mut Report::default(),
        );
        assert!(result.is_err());
        assert!(text(err).contains("does not match its sidecar"));

        let err = label(&e.store, &e.claude, "work", Some("x"), &mut Vec::new()).unwrap_err();
        assert!(
            err.to_string().contains("does not match its sidecar"),
            "{err}"
        );
        assert!(!e.store.get("claude", "work").unwrap().unwrap().verified);
    }

    #[test]
    fn a_config_rename_and_rm_cannot_update_is_said_after_their_message() {
        let e = env(&OFFLINE);
        e.stored("work", "u-work", HOUR);
        let config = e.tmp.path().join("config.toml");
        std::fs::create_dir(&config).unwrap();
        let mut out = Vec::new();
        rename(&e.store, &config, &e.claude, "work", "job", &mut out).unwrap();
        let said = text(out);
        assert!(
            said.starts_with("renamed claude/work to claude/job\nwarning: "),
            "{said}"
        );
        assert!(said.contains("still names claude/work"), "{said}");
        let mut out = Vec::new();
        remove(
            &e.store,
            &config,
            &e.claude,
            &LiveState::SignedOut,
            "job",
            &mut out,
        )
        .unwrap();
        assert!(text(out).starts_with("removed claude/job\nwarning: "));
        assert!(e.store.get("claude", "job").unwrap().is_none());
    }

    #[test]
    fn a_logins_browser_profile_follows_its_rename_and_goes_with_it() {
        let e = env(&OFFLINE);
        e.stored("work", "u-work", HOUR);
        let config = e.tmp.path().join("config.toml");
        let profile = |name| crate::browser::profile_dir(e.store.root(), "claude", name);
        std::fs::create_dir_all(profile("work")).unwrap();
        std::fs::write(profile("work").join("Cookies"), "c").unwrap();

        rename(&e.store, &config, &e.claude, "work", "job", &mut Vec::new()).unwrap();
        assert!(!profile("work").exists());
        assert_eq!(
            std::fs::read_to_string(profile("job").join("Cookies")).unwrap(),
            "c"
        );

        let gone = LiveState::SignedOut;
        remove(&e.store, &config, &e.claude, &gone, "job", &mut Vec::new()).unwrap();
        assert!(!profile("job").exists());
    }

    #[test]
    fn the_link_is_printed_and_enter_offered_only_when_something_can_open_it() {
        let (server, _) = login_server("u-new");
        let e = env(&server.url());
        let (tx, lines) = std::sync::mpsc::channel();
        tx.send(String::new()).unwrap();
        drop(tx);
        let mut out = Vec::new();

        let err = login(
            &e.store,
            &e.claude,
            "new",
            false,
            Prompt {
                open: &|_, _| unreachable!(),
                opens_in: None,
                lines: &lines,
                paste: true,
                expect: None,
            },
            &mut out,
        )
        .unwrap_err();

        let out = text(out);
        assert!(
            out.contains(
                "store as new, in any browser:\n\nhttps://claude.com/cai/oauth/authorize?"
            ),
            "{out}"
        );
        assert!(!out.contains("press Enter"), "{out}");
        assert_eq!(out.matches("Paste the code").count(), 2, "{out}");
        assert!(err.to_string().contains("input ended"), "{err}");
    }

    #[test]
    fn rename_says_where_the_credential_went() {
        let e = env(&OFFLINE);
        e.stored("work", "u-work", HOUR);
        let mut out = Vec::new();
        rename(
            &e.store,
            &e.tmp.path().join("config.toml"),
            &e.claude,
            "work",
            "job",
            &mut out,
        )
        .unwrap();
        assert_eq!(text(out), "renamed claude/work to claude/job\n");
        assert!(
            rename(
                &e.store,
                &e.tmp.path().join("config.toml"),
                &e.claude,
                "job",
                "../x",
                &mut Vec::new()
            )
            .is_err()
        );
    }

    #[test]
    fn a_failing_refresh_is_logged_once_and_store_changes_every_time() {
        let mut server = mockito::Server::new();
        server
            .mock("POST", "/v1/oauth/token")
            .with_status(400)
            .with_body(r#"{"error":"invalid_grant"}"#)
            .create();
        let e = env(&server.url());
        e.stored("dead", "u-dead", HOUR);
        e.stored("spare", "u-spare", HOUR);
        for _ in 0..2 {
            let _ = refresh(
                &e.store,
                &live(&e, LiveState::SignedOut),
                RefreshScope {
                    only: Some((&e.claude, "dead")),
                    force: true,
                    snapshot: Path::new(""),
                    within_min: 60,
                    active_after_ms: None,
                },
                &mut Vec::new(),
                &mut Vec::new(),
                &mut Report::default(),
            );
        }
        let config = e.tmp.path().join("config.toml");
        rename(
            &e.store,
            &config,
            &e.claude,
            "spare",
            "job",
            &mut Vec::new(),
        )
        .unwrap();
        remove(
            &e.store,
            &config,
            &e.claude,
            &LiveState::SignedOut,
            "job",
            &mut Vec::new(),
        )
        .unwrap();

        let events = logbook::read(&e.store);
        let seen: Vec<(Kind, String, bool)> =
            events.iter().map(|e| (e.kind, e.subject(), e.ok)).collect();
        assert_eq!(
            seen,
            [
                (Kind::Refresh, "claude/dead".to_owned(), false),
                (Kind::Store, "claude/job".to_owned(), true),
                (Kind::Store, "claude/job".to_owned(), true),
            ]
        );
        assert!(
            events[0]
                .message
                .starts_with("the refresh token was rejected")
        );
        assert_eq!(events[1].message, "renamed claude/spare to claude/job");
        assert_eq!(events[2].message, "removed claude/job");
        let line = std::fs::read_to_string(e.store.root().join(".log.jsonl")).unwrap();
        assert!(
            !line.contains("r-dead") && !line.contains("a-dead"),
            "{line}"
        );
    }

    #[test]
    fn the_log_prints_each_event_on_a_line_with_who_did_it() {
        let e = env(&OFFLINE);
        let mut out = Vec::new();
        log(
            &e.store,
            None,
            10,
            false,
            &jiff::tz::TimeZone::UTC,
            &mut out,
        )
        .unwrap();
        assert_eq!(text(out), "nothing logged yet\n");

        e.stored("work", "u-work", HOUR);
        let at = |ms, event: Event| Event { at: ms, ..event };
        logbook::note(
            &e.store,
            at(
                0,
                Event::new(Kind::Switch, true, "switched Claude Code to work")
                    .about("claude", Some("work"))
                    .by(logbook::By::Auto),
            ),
        );
        logbook::note(
            &e.store,
            at(
                61_000,
                Event::new(Kind::Proxy, false, "Codex is signed out").about("codex", None),
            ),
        );
        let mut out = Vec::new();
        log(
            &e.store,
            None,
            10,
            false,
            &jiff::tz::TimeZone::UTC,
            &mut out,
        )
        .unwrap();
        assert_eq!(
            text(out),
            "1970-01-01 00:00:00  switch   claude/work  switched Claude Code to work  [auto mode]\n\
             1970-01-01 00:01:01  proxy    codex        failed: Codex is signed out\n"
        );

        let mut out = Vec::new();
        log(
            &e.store,
            Some("codex"),
            1,
            true,
            &jiff::tz::TimeZone::UTC,
            &mut out,
        )
        .unwrap();
        let shown: Value = serde_json::from_slice(&out).unwrap();
        assert_eq!(shown.as_array().unwrap().len(), 1);
        assert_eq!(shown[0]["kind"], "proxy");

        let mut out = Vec::new();
        log(
            &e.store,
            Some("perso"),
            10,
            false,
            &jiff::tz::TimeZone::UTC,
            &mut out,
        )
        .unwrap();
        assert_eq!(text(out), "nothing logged about perso\n");
    }

    #[test]
    fn a_login_in_a_run_session_is_neither_refreshed_switched_to_renamed_nor_removed() {
        let e = env(&OFFLINE);
        e.stored("work", "u-work", HOUR);
        let _held = session::start(&e.store, &e.claude, "work").unwrap();
        let mut out = Vec::new();
        refresh(
            &e.store,
            &live(&e, LiveState::SignedOut),
            RefreshScope {
                only: Some((&e.claude, "work")),
                force: true,
                snapshot: Path::new(""),
                within_min: 60,
                active_after_ms: None,
            },
            &mut out,
            &mut Vec::new(),
            &mut Report::default(),
        )
        .unwrap();
        assert!(text(out).contains("in a `remuda run` session"));
        assert_eq!(e.stored_refresh_token("work").as_deref(), Some("r-work"));

        let err = ops::switch(&e.store, &e.claude, "work", false).unwrap_err();
        assert!(err.to_string().contains("`remuda run` session"), "{err}");
        let config = e.tmp.path().join("config.toml");
        for err in [
            rename(&e.store, &config, &e.claude, "work", "job", &mut Vec::new()).unwrap_err(),
            remove(
                &e.store,
                &config,
                &e.claude,
                &LiveState::SignedOut,
                "work",
                &mut Vec::new(),
            )
            .unwrap_err(),
        ] {
            assert!(err.to_string().contains("end it first"), "{err}");
        }
        let listed = list_json(&e.store, &live(&e, LiveState::SignedOut)).unwrap();
        assert_eq!(listed["credentials"][0]["running"], true);
    }

    #[test]
    fn a_name_resolves_bare_or_qualified() {
        let e = env(&OFFLINE);
        e.stored("work", "u-work", HOUR);
        let providers: [&dyn Provider; 1] = [&e.claude];
        let (p, name) = resolve(&e.store, &providers, "work").unwrap();
        assert_eq!((p.id(), name.as_str()), ("claude", "work"));
        let (p, name) = resolve(&e.store, &providers, "claude/other").unwrap();
        assert_eq!((p.id(), name.as_str()), ("claude", "other"));
        let err = resolve(&e.store, &providers, "nope").err().unwrap();
        assert!(err.to_string().contains("no credential named nope"));
        let err = resolve(&e.store, &providers, "gemini/work").err().unwrap();
        assert!(err.to_string().contains("no CLI called gemini"), "{err}");
    }
}

#[cfg(test)]
mod codex_tests;
