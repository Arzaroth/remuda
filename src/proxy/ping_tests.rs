use mockito::Matcher;
use serde_json::json;

use super::*;
use crate::claude::{self, Claude};
use crate::ops::testing::*;

#[test]
fn claude_is_sent_one_token_on_haiku_as_claude_code() {
    let mut server = mockito::Server::new();
    let upstream = server
            .mock("POST", "/v1/messages")
            .match_query(Matcher::Any)
            .match_header("authorization", "Bearer a-live")
            .match_body(Matcher::PartialJson(json!({
                "model": "claude-haiku-4-5",
                "max_tokens": 1,
                "system": [{"type": "text", "text": "You are Claude Code, Anthropic's official CLI for Claude."}],
            })))
            .with_body("event: message_delta\ndata: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"max_tokens\"}}\n\n")
            .create();
    let claude = Claude::at(
        std::path::Path::new("/nonexistent"),
        claude::Api::local(&server.url()),
    );
    let creds = oauth("a-live", "r", HOUR);
    assert_eq!(ping(&claude, &creds).unwrap(), "claude-haiku-4-5");
    upstream.assert();
}

#[test]
fn a_refused_or_broken_answer_is_an_error() {
    let mut server = mockito::Server::new();
    let claude = Claude::at(
        std::path::Path::new("/nonexistent"),
        claude::Api::local(&server.url()),
    );
    let creds = oauth("a-live", "r", HOUR);
    let refused = server
        .mock("POST", "/v1/messages")
        .match_query(Matcher::Any)
        .with_status(429)
        .with_body(r#"{"error":{"message":"rate limited"}}"#)
        .create();
    let e = ping(&claude, &creds).unwrap_err().to_string();
    assert!(e.contains("429") && e.contains("rate limited"), "{e}");
    refused.remove();
    server
        .mock("POST", "/v1/messages")
        .match_query(Matcher::Any)
        .with_body("event: message_start\ndata: {\"type\":\"message_start\",\"message\":{}}\n\n")
        .create();
    let e = ping(&claude, &creds).unwrap_err().to_string();
    assert!(e.contains("ended before"), "{e}");
}

#[test]
fn a_chat_provider_is_sent_one_token_too() {
    let mut server = mockito::Server::new();
    let upstream = server
        .mock("POST", "/anthropic/v1/messages")
        .match_header("anthropic-version", "2023-06-01")
        .match_body(Matcher::PartialJson(
            json!({"model": "glm-4.6", "max_tokens": 1}),
        ))
        .with_body(
            "data: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\"}}\n\n",
        )
        .create();
    let glm = crate::apikey::ApiKey::glm()
        .with(None, |_| None)
        .inferring_at(&server.url());
    ping(&glm, &json!({"key": "zk"})).unwrap();
    upstream.assert();
    let cursor_like = crate::cursor::Cursor::at(
        std::path::Path::new("/nonexistent"),
        crate::cursor::Api::local(&server.url()),
    );
    let e = ping(&cursor_like, &json!({})).unwrap_err().to_string();
    assert!(e.contains("no model to keep warm with"), "{e}");
}

#[test]
fn codex_is_sent_a_short_low_effort_response() {
    let mut server = mockito::Server::new();
    let upstream = server
            .mock("POST", "/responses")
            .match_header("chatgpt-account-id", "ws-1")
            .match_header("originator", "codex_cli_rs")
            .match_body(Matcher::PartialJson(json!({
                "model": "gpt-5", "stream": true, "store": false,
                "reasoning": {"effort": "low"},
            })))
            .with_body(
                "data: {\"type\":\"response.completed\",\"response\":{\"status\":\"completed\",\"output\":[]}}\n\n",
            )
            .create();
    let codex = crate::codex::Codex::at(
        std::path::Path::new("/nonexistent"),
        crate::codex::Api::local(&server.url()),
        0,
    );
    let creds =
        json!({"tokens": {"access_token": "a", "refresh_token": "r", "account_id": "ws-1"}});
    assert_eq!(ping(&codex, &creds).unwrap(), "gpt-5");
    upstream.assert();
}
