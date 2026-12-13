//! Optional Claude Code inference handling. The host supplies the endpoint
//! and access token. This module has no access to the credential store.

use crate::{Format, Upstream};
use anyhow::{Result, bail};
use serde_json::{Value, json};

const INFERENCE_BETAS: &str =
    "claude-code-20250219,oauth-2025-04-20,interleaved-thinking-2025-05-14";
const IDENTITY: &str = "You are Claude Code, Anthropic's official CLI for Claude.";

pub fn upstream(base: &str, token: &str, format: Format, user_agent: &str) -> Option<Upstream> {
    if format != Format::Messages {
        return None;
    }
    Some(Upstream {
        url: format!("{}/v1/messages?beta=true", base),
        headers: vec![
            ("authorization", format!("Bearer {token}")),
            ("anthropic-version", "2023-06-01".to_owned()),
            ("anthropic-beta", INFERENCE_BETAS.to_owned()),
            (
                "anthropic-dangerous-direct-browser-access",
                "true".to_owned(),
            ),
            ("x-app", "cli".to_owned()),
            ("user-agent", user_agent.to_owned()),
        ],
    })
}

/// A subscription token is taken for Claude Code's own requests only, so
/// another client's request opens with Claude Code's system line.
pub fn shape(body: &mut Value, user_agent: Option<&str>) -> Result<()> {
    let Value::Object(body) = body else {
        bail!("request body must be a JSON object");
    };
    if user_agent.is_some_and(|ua| ua.starts_with("claude-cli/")) {
        return Ok(());
    }
    let identity = json!({"type": "text", "text": IDENTITY});
    let system = match body.get_mut("system").map(Value::take) {
        None | Some(Value::Null) => vec![identity],
        Some(Value::String(s)) if s.is_empty() => vec![identity],
        Some(Value::String(s)) => vec![identity, json!({"type": "text", "text": s})],
        Some(Value::Array(blocks)) => {
            let already = blocks
                .first()
                .and_then(|b| b.get("text"))
                .and_then(Value::as_str)
                == Some(IDENTITY);
            if already {
                blocks
            } else {
                std::iter::once(identity).chain(blocks).collect()
            }
        }
        Some(_) => bail!("system must be a string or a list of blocks"),
    };
    body.insert("system".to_owned(), Value::Array(system));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn non_object_bodies_are_rejected_without_mutation() {
        for original in [
            json!([]),
            json!(42),
            json!(null),
            json!("text"),
            json!(true),
        ] {
            for agent in [None, Some("claude-cli/test")] {
                let mut body = original.clone();
                assert!(shape(&mut body, agent).is_err());
                assert_eq!(body, original);
            }
        }
    }

    #[test]
    fn another_clients_request_opens_with_claude_codes_line() {
        let shaped = |system: Option<Value>, ua: Option<&str>| {
            let mut body = json!({"model": "claude-x"});
            if let Some(s) = system {
                body["system"] = s;
            }
            shape(&mut body, ua).map(|()| body["system"].clone())
        };
        let identity = json!({"type": "text", "text": IDENTITY});
        assert_eq!(shaped(None, None).unwrap(), json!([identity]));
        assert_eq!(shaped(Some(Value::Null), None).unwrap(), json!([identity]));
        assert_eq!(shaped(Some(json!("")), None).unwrap(), json!([identity]));
        assert_eq!(
            shaped(Some(json!("mine")), None).unwrap(),
            json!([identity, {"type": "text", "text": "mine"}])
        );
        let cached =
            json!({"type": "text", "text": "mine", "cache_control": {"type": "ephemeral"}});
        assert_eq!(
            shaped(Some(json!([cached])), None).unwrap(),
            json!([identity, cached])
        );
        assert_eq!(
            shaped(Some(json!([identity, cached])), None).unwrap(),
            json!([identity, cached])
        );
        assert!(shaped(Some(json!(7)), None).is_err());
        assert_eq!(
            shaped(
                Some(json!("mine")),
                Some("claude-cli/2.1.304 (external, cli)")
            )
            .unwrap(),
            json!("mine")
        );
    }
}
