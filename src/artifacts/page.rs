use std::fs::{self, OpenOptions};
use std::io::{self, IsTerminal, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;

use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};

use super::{load, owner_logins};
use crate::claude::Claude;
use crate::fsx::now_ms;
use crate::provider::Provider;
use crate::store::Store;
use crate::{ops, paths, routing};

mod api;
use api::{Client, Page};

#[derive(clap::Args)]
pub struct Args {
    /// Stored Claude login. Defaults to a known owner, then the session login.
    #[arg(long, global = true)]
    account: Option<String>,
    #[command(subcommand)]
    action: Action,
}

#[derive(clap::Subcommand)]
enum Action {
    /// Check the selected local login without listing pages.
    Check,
    /// List one page of results.
    List {
        #[arg(long, default_value = "mine", value_parser = ["mine","shared","all"])]
        scope: String,
        #[arg(long, default_value_t = 25, value_parser = clap::value_parser!(u8).range(1..=100))]
        limit: u8,
        #[arg(long)]
        page_token: Option<String>,
    },
    /// Read metadata or save index.html to a new private file.
    Read {
        url: String,
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Publish a new page.
    Create {
        #[command(flatten)]
        html: Html,
        #[arg(long, default_value = "code")]
        icon: String,
    },
    /// Patch index.html at the current version and verify the result.
    Update {
        url: String,
        #[command(flatten)]
        html: Html,
        /// Refuse to publish if index.html differs from this saved copy.
        #[arg(long)]
        base: Option<PathBuf>,
    },
    /// Permanently delete an owned page after confirmation in a terminal.
    Delete {
        url: String,
        #[arg(long, required = true)]
        interactive: bool,
    },
}

#[derive(clap::Args)]
struct Html {
    file: PathBuf,
    #[arg(long)]
    title: Option<String>,
    #[arg(long)]
    description: Option<String>,
}

pub(super) fn segment(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
}

fn slug(url: &str) -> Result<&str> {
    url.strip_prefix("https://claude.ai/artifact/")
        .or_else(|| url.strip_prefix("https://claude.ai/code/artifact/"))
        .and_then(|s| s.split(['?', '#']).next())
        .map(|s| s.trim_end_matches('/'))
        .filter(|s| segment(s))
        .context("expected a https://claude.ai/artifact/ link")
}

fn select(
    store: &Store,
    claude: &Claude,
    account: Option<&str>,
    target: Option<&str>,
) -> Result<crate::store::Entry> {
    let _lock = store.lock()?;
    let live = ops::sync_live(store, claude)?;
    let enclosing = crate::run_login(store);
    let name = if let Some(name) = account {
        name.to_owned()
    } else if let Some(owner) = target.and_then(|k| load(store).owners.remove(k)) {
        let names = owner_logins(store, claude, &owner)?;
        let [name] = names.as_slice() else {
            bail!(
                "recorded owner unavailable or ambiguous. Select a verified login with --account"
            );
        };
        name.clone()
    } else {
        enclosing
            .as_deref()
            .or_else(|| live.active_name())
            .context("no stored Claude login in use. Choose --account")?
            .to_owned()
    };
    if routing::configured(store)? {
        let (rules, _) = routing::load(store)?;
        let decision = rules.preview(
            store,
            claude.id(),
            &routing::Location {
                path: std::env::current_dir()?,
                repository: None,
                login: Some(name.clone()),
            },
            &paths::config_file(),
            &paths::tokengauge_snapshot(),
        )?;
        if decision.managed {
            ensure!(decision.selection()? == name, "login disallowed by routing");
        }
    }
    let mut entry = store
        .get(claude.id(), &name)?
        .context("unknown Claude login")?;
    ensure!(entry.has_verified_identity(), "unverified Claude login");
    if enclosing.as_deref() == Some(&name) {
        let home = crate::session::home(store, claude.id(), &name);
        entry.creds = claude
            .relocated(&home)
            .context("cannot read Claude session")?
            .live()?
            .context("Claude session is signed out")?;
    }
    ensure!(
        !claude
            .expires_at(&entry.creds)
            .is_some_and(|at| at <= now_ms()),
        "Claude access expired. Refresh the selected login first"
    );
    Ok(entry)
}

fn remember(store: &Store, account: &str, keys: Vec<String>) -> Result<()> {
    if !keys.is_empty() {
        let _lock = store.lock()?;
        let mut ledger = load(store);
        for key in keys {
            ledger.owners.insert(key, account.to_owned());
        }
        crate::fsx::write_json(&super::path(store), &serde_json::to_value(ledger)?)?;
    }
    Ok(())
}

pub fn run(store: &Store, claude: &Claude, args: &Args) -> Result<()> {
    let result = execute(store, claude, args)?;
    if let Some(path) = result.as_str() {
        println!("{path}");
    } else {
        println!("{}", serde_json::to_string_pretty(&result)?);
    }
    Ok(())
}

fn execute(store: &Store, claude: &Claude, args: &Args) -> Result<Value> {
    let target = match &args.action {
        Action::Read { url, .. } | Action::Update { url, .. } | Action::Delete { url, .. } => {
            Some(slug(url)?)
        }
        _ => None,
    };
    if matches!(args.action, Action::Delete { .. }) {
        ensure!(
            io::stdin().is_terminal() && io::stdout().is_terminal(),
            "delete requires an interactive terminal"
        );
    }
    let entry = select(store, claude, args.account.as_deref(), target)?;
    if !matches!(args.action, Action::Check) {
        entry.confirm_identity(claude, &entry.creds)?;
    }
    let account = &entry.meta.account_id;
    let token = claude
        .access_token(&entry.creds)
        .filter(|s| !s.is_empty())
        .context("missing Claude access token")?;
    let client = Client::new(
        claude.api_base(),
        token,
        inferfolio::accounts::claude_account(account),
    )?;
    let record = |mut result: Value, keys: Vec<String>| {
        if !keys.is_empty() {
            let saved = remember(store, account, keys);
            if result.is_object() {
                result["owner_recorded"] = json!(saved.is_ok());
            }
            if let Err(error) = saved {
                eprintln!(
                    "warning: owner recording failed ({error:#}). Once the store is writable, read the page or list owned pages with --account {}. Do not republish.",
                    entry.name
                );
            }
        }
        result
    };
    let resolve = || client.resolve(target.context("missing link")?);
    let page = match &args.action {
        Action::Check => {
            return Ok(
                json!({"remuda":env!("CARGO_PKG_VERSION"),"account":entry.name,"transport":"frame"}),
            );
        }
        Action::List {
            scope,
            limit,
            page_token,
        } => {
            let (listing, keys) = client.list(scope, *limit, page_token.as_deref())?;
            return Ok(record(listing, keys));
        }
        Action::Read { out, .. } => {
            let page = resolve()?;
            if let Some(path) = out {
                let content = client.source(&page)?;
                OpenOptions::new()
                    .create_new(true)
                    .write(true)
                    .mode(0o600)
                    .open(path)?
                    .write_all(&content)?;
                return Ok(record(json!(path.display().to_string()), page.keys()));
            }
            page
        }
        Action::Create { html, icon } => publish(&client, html, None, Some(icon))?,
        Action::Update { html, base, .. } => {
            let page = resolve()?;
            ensure!(page.writable(), "this login cannot edit the page");
            if let Some(path) = base {
                ensure!(
                    fs::read(path)? == client.source(&page)?,
                    "index.html changed. Read it again and merge your edits"
                );
            }
            publish(&client, html, Some(&page), None)?
        }
        Action::Delete { .. } => {
            let page = resolve()?;
            ensure!(page.owned, "only the owner can delete a page");
            println!(
                "Permanently delete {} as {}? Type {} to confirm.",
                page.url, entry.name, page.id
            );
            let mut answer = String::new();
            io::stdin().read_line(&mut answer)?;
            ensure!(answer.trim() == page.id, "deletion cancelled");
            client.delete(&page)?;
            return Ok(json!({"deleted":page.url}));
        }
    };
    Ok(record(page.metadata(), page.keys()))
}

fn publish(client: &Client, html: &Html, prior: Option<&Page>, icon: Option<&str>) -> Result<Page> {
    let file = &html.file;
    ensure!(
        file.is_file()
            && file
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("html")),
        "expected a regular .html file"
    );
    let content = fs::read_to_string(file)?;
    let title = html
        .title
        .as_deref()
        .or_else(|| prior.map(|p| p.title.as_str()))
        .or_else(|| file.file_stem()?.to_str())
        .context("missing title")?;
    let mut body = json!({"title":title,"manifest":{"index.html":{"contentType":"text/html","content":content}}});
    let description = match (&html.description, prior) {
        (None, Some(page)) => client.description(page)?,
        (given, _) => given.clone(),
    };
    if let Some(desc) = description {
        body["description"] = json!(desc);
    }
    if let Some(page) = prior {
        body["slug"] = json!(page.id);
        body["baseVersion"] = json!(page.version);
        body["mode"] = json!("patch");
    } else {
        body["mode"] = json!("replace");
        body["icon"] = json!(icon);
        body["favicon"] = json!("📄");
    }
    client
        .deploy(&body, prior, content.as_bytes())
        .context("publish failed or could not be verified. Check the live page before retrying")
}

#[cfg(test)]
mod tests;
