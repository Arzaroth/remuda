use std::time::Duration;

use anyhow::{Context, Result, bail};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::Value;

pub fn client() -> Result<reqwest::blocking::Client> {
    reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(30))
        .user_agent(concat!("remuda/", env!("CARGO_PKG_VERSION")))
        .build()
        .context("failed to build the HTTP client")
}

#[derive(Debug)]
pub(crate) struct Rejected(pub String);

impl std::fmt::Display for Rejected {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Rejected {}

pub fn token_request(request: reqwest::blocking::RequestBuilder) -> Result<Value> {
    let resp = request.send().context("token request failed")?;
    let status = resp.status();
    let body = resp.text().unwrap_or_default();
    if !status.is_success() {
        let answer = serde_json::from_str::<Value>(&body).unwrap_or_default();
        let code = answer["error"]
            .as_str()
            .or_else(|| answer["error"]["code"].as_str())
            .or_else(|| answer["code"].as_str())
            .unwrap_or(body.trim());
        if matches!(status.as_u16(), 400 | 401 | 403)
            && matches!(
                code,
                "invalid_grant"
                    | "refresh_token_reused"
                    | "refresh_token_expired"
                    | "refresh_token_revoked"
            )
        {
            return Err(Rejected(format!(
                "the refresh token was rejected ({status}): sign this credential in again"
            ))
            .into());
        }
        bail!("token endpoint answered {status}");
    }
    serde_json::from_str(&body).context("malformed token response")
}

pub fn excerpt(body: &str) -> String {
    body.chars().take(200).collect()
}

pub fn text(answer: &Value, key: &str) -> Option<String> {
    answer
        .get(key)
        .and_then(Value::as_str)
        .filter(|t| !t.is_empty())
        .map(str::to_owned)
}

/// A JWT's payload, unverified: what the token says about itself.
pub fn claims(jwt: &str) -> Option<Value> {
    let payload = jwt.split('.').nth(1)?;
    let bytes = URL_SAFE_NO_PAD.decode(payload.trim_end_matches('=')).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// An unsigned JWT carrying `claims`, for tests.
#[cfg(any(test, feature = "test-support"))]
pub fn fake_jwt(claims: Value) -> String {
    let enc = |v: &Value| URL_SAFE_NO_PAD.encode(v.to_string());
    format!(
        "{}.{}.sig",
        enc(&serde_json::json!({"alg": "none"})),
        enc(&claims)
    )
}
