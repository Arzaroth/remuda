use std::io::{Read, Write};
use std::time::Duration;

use anyhow::{Context, Result, bail, ensure};
use reqwest::{Url, blocking::Client, redirect::Policy};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Machine, load, save};
use crate::{Store, browser, commands, fsx, store};

fn machine(store: &Store, name: &str) -> Result<Machine> {
    load(store)?.remove(name).context("unknown watched machine")
}

fn binding(machine: &Machine, id: &str) -> String {
    inferfolio::credentials::digest(
        json!([machine.origin, id, machine.key])
            .to_string()
            .as_bytes(),
    )
}

fn send(machine: &Machine, request: Value, wait: u64) -> Result<Value> {
    let response = Client::builder()
        .redirect(Policy::none())
        .timeout(Duration::from_secs(wait))
        .build()?
        .post(format!("{}/remuda/v1/login", machine.origin))
        .bearer_auth(&machine.key)
        .json(&request)
        .send()
        .map_err(|_| anyhow::anyhow!("could not reach the proxy or verify its certificate"))?;
    match response.status().as_u16() {
        200 => {}
        401 => bail!("the proxy key was refused"),
        403 => bail!("check Remote sign-in on this proxy key and its access to the existing login"),
        404 => bail!("the proxy does not support remote sign-in"),
        409 => bail!(
            "sign-in could not be saved. Check the account, permissions and active sessions on the server"
        ),
        status => bail!("remote sign-in failed (HTTP {status})"),
    }
    let mut body = Vec::new();
    response.take(32769).read_to_end(&mut body)?;
    ensure!(body.len() <= 32768, "oversized sign-in reply");
    serde_json::from_slice(&body).map_err(|_| anyhow::anyhow!("invalid sign-in reply"))
}

fn provider_link(provider: &str, input: &str) -> Result<Url> {
    let url = Url::parse(input)?;
    let host = url.host_str().unwrap_or_default();
    let allowed = match provider {
        "claude" => host == "claude.com" && url.path() == "/cai/oauth/authorize",
        "codex" => host == "auth.openai.com" && url.path() == "/codex/device",
        "grok" => matches!(host, "accounts.x.ai" | "auth.x.ai"),
        "kimi" => matches!(host, "www.kimi.com" | "auth.kimi.com" | "kimi.com"),
        "cursor" => host == "cursor.com" && url.path() == "/loginDeepControl",
        "antigravity" => host == "accounts.google.com",
        _ => false,
    };
    ensure!(
        allowed
            && url.scheme() == "https"
            && url.port().is_none()
            && url.username().is_empty()
            && url.password().is_none(),
        "unexpected provider sign-in URL"
    );
    Ok(url)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Begun {
    id: String,
    url: String,
    user_code: Option<String>,
    needs_code: bool,
}

pub fn begin(
    store: &Store,
    on: &str,
    provider: &str,
    name: &str,
    registration: Option<&str>,
) -> Result<Value> {
    store::validate_name(name)?;
    let remote = machine(store, on)?;
    if let Some(expected) = registration {
        ensure!(
            remote.registration() == expected,
            "the watched machine changed, reload Status"
        );
    }
    let reply = send(
        &remote,
        json!({"action":"begin","provider":provider,"name":name}),
        40,
    )?;
    let login: Begun =
        serde_json::from_value(reply).map_err(|_| anyhow::anyhow!("invalid sign-in reply"))?;
    let link = provider_link(provider, &login.url)?;
    ensure!(
        login
            .user_code
            .as_ref()
            .is_none_or(|s| s.len() <= 128 && s.bytes().all(|b| b.is_ascii_graphic() || b == b' ')),
        "invalid device code"
    );
    Ok(
        json!({"url":link.as_str(),"userCode":login.user_code,"needsCode":login.needs_code,"id":login.id,"binding":binding(&remote,&login.id)}),
    )
}

pub fn finish(store: &Store, on: &str, id: &str, expected: &str, code: Option<&str>) -> Result<()> {
    let remote = machine(store, on)?;
    ensure!(
        binding(&remote, id) == expected,
        "the watched machine changed, start again"
    );
    let reply = send(&remote, json!({"action":"finish","id":id,"code":code}), 960)?;
    let partial = reply["saved"] == true && reply["installed"] == false;
    ensure!(
        partial || reply["renewed"] == true,
        "the proxy did not confirm sign-in"
    );
    if let Err(error) = refresh(store, on, expected, id) {
        eprintln!("warning: signed in, but cannot update watch status: {error}");
    }
    ensure!(
        !partial,
        "Sign-in saved on {on}, but the active CLI update failed. Close the CLI and check remuda doctor and the login files on {on} before using the saved login."
    );
    Ok(())
}

fn refresh(store: &Store, on: &str, expected: &str, id: &str) -> Result<()> {
    let _lock = fsx::lock_file(&store.root().join(".watch.lock"))?;
    let mut machines = load(store)?;
    if let Some(machine) = machines.get_mut(on)
        && binding(machine, id) == expected
    {
        machine.check(fsx::now_ms());
        save(store, &machines)?;
    }
    Ok(())
}

pub fn cli(
    store: &Store,
    on: &str,
    provider: &str,
    name: &str,
    prompt: commands::Prompt,
    out: &mut dyn Write,
) -> Result<()> {
    let begun = begin(store, on, provider, name, None)?;
    let url = begun["url"].as_str().context("missing sign-in URL")?;
    writeln!(
        out,
        "Sign in to {provider}/{name} on {on} with the same account.\n\n{url}\n"
    )?;
    if let Some(code) = begun["userCode"].as_str() {
        writeln!(out, "Enter {code} on the provider page.")?;
    }
    let profile = browser::profile_dir(&store.root().join(".watched").join(on), provider, name);
    if prompt.opens_in.is_some() && !(prompt.open)(url, &profile) {
        writeln!(out, "Open the link in your browser.")?;
    }
    let code = if begun["needsCode"] == true {
        write!(out, "Paste the authorization code: ")?;
        out.flush()?;
        let line = prompt.lines.recv().context("no authorization code")?;
        ensure!(!line.trim().is_empty(), "no authorization code");
        Some(line)
    } else {
        writeln!(out, "Waiting for the provider...")?;
        None
    };
    finish(
        store,
        on,
        begun["id"].as_str().context("missing sign-in ID")?,
        begun["binding"]
            .as_str()
            .context("missing sign-in binding")?,
        code.as_deref().map(str::trim),
    )?;
    writeln!(out, "Signed in to {provider}/{name} on {on}.")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::testing::{OFFLINE, env};

    #[test]
    fn remote_login_checks_provider_links_and_binds_the_original_destination() {
        for link in [
            "http://claude.com/cai/oauth/authorize",
            "https://claude.com.evil.example/cai/oauth/authorize",
            "https://example.com@claude.com/cai/oauth/authorize",
            "https://claude.com/elsewhere",
            "file:///etc/hosts",
        ] {
            assert!(provider_link("claude", link).is_err());
        }
        assert!(provider_link("codex", "https://auth.openai.com/codex/device").is_ok());
        let e = env(&OFFLINE);
        let mut server = mockito::Server::new();
        let reply = server.mock("POST","/remuda/v1/login")
            .with_body(json!({"url":"https://claude.com/cai/oauth/authorize?state=s","id":"id","needsCode":true,"private":"server-only"}).to_string())
            .expect(1).create();
        let file = super::super::path(&e.store);
        let mut settings = json!({"box":{"origin":server.url(),"key":"rmd-test","delivered":{},"updated":1,"logins":[],"offline":false}});
        fsx::write_json(&file, &settings).unwrap();
        let login = begin(&e.store, "box", "claude", "work", None).unwrap();
        assert!(!login.to_string().contains("server-only"));
        assert!(!login.to_string().contains("rmd-test"));
        settings["box"]["key"] = json!("rmd-replaced");
        fsx::write_json(&file, &settings).unwrap();
        let error = finish(
            &e.store,
            "box",
            "id",
            login["binding"].as_str().unwrap(),
            Some("secret"),
        )
        .unwrap_err();
        assert!(error.to_string().contains("changed"));
        reply.assert();
    }
}
