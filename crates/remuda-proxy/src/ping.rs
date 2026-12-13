use std::io::{BufReader, Read};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};

use super::forward::client;
use super::route;
use super::translate;
use crate::provider::{Format, Provider};

const DEADLINE: Duration = Duration::from_secs(60);
const PROMPT: &str = ".";

/// The smallest request that counts as use: one short prompt on the
/// cheapest model, for as few tokens as the format lets a client ask for.
fn body(format: Format, model: &str) -> Value {
    match format {
        Format::Messages => json!({
            "model": model,
            "max_tokens": 1,
            "stream": true,
            "messages": [{"role": "user", "content": PROMPT}],
        }),
        Format::Responses => json!({
            "model": model,
            "stream": true,
            "reasoning": {"effort": "low"},
            "input": [{"type": "message", "role": "user", "content": [{"type": "input_text", "text": PROMPT}]}],
        }),
        Format::Chat => json!({
            "model": model,
            "max_tokens": 1,
            "stream": true,
            "messages": [{"role": "user", "content": PROMPT}],
        }),
    }
}

/// Sends `creds`' provider the smallest request it counts, and reads the
/// answer to its end. Returns the model it went to.
pub fn ping<P: Provider + ?Sized>(p: &P, creds: &P::Login) -> Result<&'static str> {
    let model = route::cheapest(p.id())
        .with_context(|| format!("{} has no model to keep warm with", p.name()))?;
    let format = *p
        .formats(model)
        .first()
        .with_context(|| format!("{} takes no request the proxy can send", p.name()))?;
    let mut body = body(format, model);
    p.shape(format, &mut body, None)?;
    let upstream = p
        .upstream(creds, format, model)
        .with_context(|| format!("the {} login holds no token", p.name()))?;
    let client = client().context("no HTTP client")?;
    let mut request = client
        .post(&upstream.url)
        .timeout(DEADLINE)
        .header("content-type", "application/json");
    for (name, value) in &upstream.headers {
        request = request.header(*name, value);
    }
    if format == Format::Messages
        && !upstream
            .headers
            .iter()
            .any(|(n, _)| n.eq_ignore_ascii_case("anthropic-version"))
    {
        request = request.header("anthropic-version", "2023-06-01");
    }
    let mut resp = request
        .body(body.to_string())
        .send()
        .with_context(|| format!("{} could not be reached", p.name()))?;
    let status = resp.status();
    if !status.is_success() {
        let mut text = String::new();
        let _ = (&mut resp).take(64 * 1024).read_to_string(&mut text);
        bail!(
            "{} answered {status}: {}",
            p.name(),
            translate::error_message(&text)
        );
    }
    translate::finished(format, BufReader::new(resp))
        .map_err(|e| anyhow::anyhow!("{}: {e}", p.name()))?;
    Ok(model)
}
