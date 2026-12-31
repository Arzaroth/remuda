pub mod firewall;
pub mod scoped;
pub mod settings;
pub mod traffic;

pub use remuda_proxy::{Attempt, Backend, Control, route};

use anyhow::Result;
use serde_json::Value;
use std::net::{IpAddr, Ipv4Addr, UdpSocket};
use std::path::Path;

mod providers;
use crate::provider::Provider;
pub use providers::Inference;
use remuda_proxy::{Format, Upstream};

impl remuda_proxy::Provider for dyn Inference + '_ {
    type Login = Value;
    fn id(&self) -> &'static str {
        Provider::id(self)
    }
    fn name(&self) -> &'static str {
        Provider::name(self)
    }
    fn live(&self) -> Result<Option<Value>> {
        Provider::live(self)
    }
    fn expires_at(&self, creds: &Value) -> Option<i64> {
        Provider::expires_at(self, creds)
    }
    fn signed_out_message(&self) -> String {
        format!(
            "{} is signed out; `remuda use {}/<name>` makes a stored login active",
            Provider::name(self),
            Provider::id(self)
        )
    }
    fn expired_message(&self) -> String {
        let name = Provider::name(self);
        format!("the active {name} login has expired. Check `remuda doctor` on the proxy server")
    }
    fn formats(&self, model: &str) -> Vec<Format> {
        Inference::formats(self, model)
    }
    fn upstream(&self, creds: &Value, format: Format, model: &str) -> Option<Upstream> {
        Inference::upstream(self, creds, format, model)
    }
    fn shape(&self, format: Format, body: &mut Value, user_agent: Option<&str>) -> Result<()> {
        Inference::shape(self, format, body, user_agent)
    }
    fn cache_prompt(&self, body: &mut Value, session_id: Option<&str>, upstream: &mut Upstream) {
        Inference::cache_prompt(self, body, session_id, upstream);
    }
}

pub fn ping(p: &dyn Inference, creds: &Value) -> Result<&'static str> {
    remuda_proxy::ping(p, creds)
}

/// The address other machines reach this one at, the one the default route
/// leaves from. Connecting a UDP socket sends nothing.
pub fn lan_address() -> Option<IpAddr> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
    let ip = socket.local_addr().ok()?.ip();
    (!ip.is_unspecified() && !ip.is_loopback()).then_some(ip)
}

/// The interface the default route leaves by, read from `/proc/net/route`
/// at `route`.
pub fn default_interface(route: &Path) -> Option<String> {
    let table = std::fs::read_to_string(route).ok()?;
    table.lines().skip(1).find_map(|l| {
        let mut fields = l.split_whitespace();
        let name = fields.next()?;
        (fields.next()? == "00000000").then(|| name.to_owned())
    })
}

#[cfg(test)]
mod ping_tests;

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpStream;
    use std::sync::{Arc, Mutex};

    use mockito::Matcher;
    use serde_json::{Value, json};

    use super::*;
    use crate::claude::{self, Claude};
    use crate::codex::{self, Codex};
    use crate::oauth::fake_jwt;
    use crate::ops::testing::*;

    const KEY: &str = "rmd-test";

    struct Test {
        providers: Vec<Box<dyn Inference>>,
        settings: settings::Settings,
        spent: Mutex<Vec<(String, Option<String>)>>,
        recorded: Mutex<Vec<inferfolio::usage::requests::Request>>,
    }

    impl Backend for Test {
        type Provider = dyn Inference;
        fn authenticate(&self, presented: &str) -> Option<String> {
            self.settings.matching(presented).map(|key| key.id.clone())
        }
        fn providers(&self) -> Vec<&Self::Provider> {
            self.providers.iter().map(|p| p.as_ref()).collect()
        }
        fn spent(&self, provider: &str, refused: Option<&str>) {
            self.spent
                .lock()
                .unwrap()
                .push((provider.to_owned(), refused.map(str::to_owned)));
        }
        fn whose(&self, p: &Self::Provider, creds: &Value) -> Option<(String, String)> {
            (p.access_token(creds) == Some("a-live")).then(|| ("u-1".into(), "work".into()))
        }
        fn record(&self, request: inferfolio::usage::requests::Request) {
            self.recorded.lock().unwrap().push(request);
        }
    }

    fn on() -> settings::Settings {
        settings::Settings {
            enabled: true,
            port: 0,
            lan: false,
            https: None,
            public_url: None,
            keys: vec![settings::Key {
                id: "k".into(),
                name: "test".into(),
                key: KEY.into(),
                scope: None,
                relogin: false,
                created: 0,
            }],
        }
    }

    struct Running {
        backend: Arc<Test>,
        control: Control,
        port: u16,
    }

    fn run(providers: Vec<Box<dyn Inference>>) -> Running {
        let backend = Arc::new(Test {
            providers,
            settings: on(),
            spent: Mutex::default(),
            recorded: Mutex::default(),
        });
        let control = Control::default();
        let weak = Arc::downgrade(&backend);
        control.apply(weak, backend.settings.bind());
        let port = control.status().0.expect("the proxy did not start").port();
        Running {
            backend,
            control,
            port,
        }
    }

    fn send(port: u16, raw: &str) -> (u16, String, String) {
        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.write_all(raw.as_bytes()).unwrap();
        let mut answer = String::new();
        s.read_to_string(&mut answer).unwrap();
        let (head, body) = answer.split_once("\r\n\r\n").unwrap_or((&answer, ""));
        let status = head.split(' ').nth(1).unwrap().parse().unwrap();
        (status, head.to_owned(), body.to_owned())
    }

    fn post(port: u16, path: &str, headers: &str, body: &Value) -> (u16, String, String) {
        let body = body.to_string();
        send(
            port,
            &format!(
                "POST {path} HTTP/1.1\r\nHost: x\r\n{headers}Content-Length: {}\r\n\r\n{body}",
                body.len()
            ),
        )
    }

    fn signed_in_claude(server: &mockito::Server, expires_in: i64) -> (tempfile::TempDir, Claude) {
        let e = env(&server.url());
        e.sign_in(oauth("a-live", "r-live", expires_in), account("u-1"));
        let claude = Claude::at(e.tmp.path(), claude::Api::local(&server.url()));
        (e.tmp, claude)
    }

    #[test]
    fn a_request_without_a_key_is_refused_in_the_clients_shape() {
        let p = run(Vec::new());
        let (status, _, body) = post(p.port, "/v1/messages", "", &json!({}));
        assert_eq!(status, 401);
        let body: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(body["error"]["type"], "authentication_error");
        let (status, _, body) = post(
            p.port,
            "/v1/chat/completions",
            "Authorization: Bearer rmd-wrong\r\n",
            &json!({}),
        );
        assert_eq!(status, 401);
        let body: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(body["error"]["code"], 401);
    }

    #[test]
    fn a_refused_client_reads_the_refusal_rather_than_a_reset() {
        let p = run(Vec::new());
        let body = "x".repeat(2 * 1024 * 1024);
        let mut s = TcpStream::connect(("127.0.0.1", p.port)).unwrap();
        write!(
            s,
            "POST /v1/messages HTTP/1.1\r\nContent-Length: {}\r\n\r\n",
            body.len()
        )
        .unwrap();
        let _ = s.write_all(body.as_bytes());
        let mut answer = Vec::new();
        let _ = s.read_to_end(&mut answer);
        let answer = String::from_utf8_lossy(&answer);
        assert!(answer.starts_with("HTTP/1.1 401"), "{answer}");
        assert!(answer.contains("nosniff"), "{answer}");
    }

    #[test]
    fn a_client_waiting_for_continue_is_told_to_go_on() {
        let mut server = mockito::Server::new();
        server
            .mock("POST", "/v1/messages")
            .match_query(Matcher::Any)
            .with_body("{}")
            .create();
        let (_tmp, claude) = signed_in_claude(&server, HOUR);
        let p = run(vec![Box::new(claude)]);
        let body = json!({"model": "claude-x", "messages": []}).to_string();
        let mut s = TcpStream::connect(("127.0.0.1", p.port)).unwrap();
        write!(
            s,
            "POST /v1/messages HTTP/1.1\r\nx-api-key: {KEY}\r\nExpect: 100-continue\r\nContent-Length: {}\r\n\r\n",
            body.len()
        )
        .unwrap();
        let mut first = [0u8; 25];
        s.read_exact(&mut first).unwrap();
        assert_eq!(&first, b"HTTP/1.1 100 Continue\r\n\r\n");
        s.write_all(body.as_bytes()).unwrap();
        let mut rest = String::new();
        s.read_to_string(&mut rest).unwrap();
        assert!(rest.starts_with("HTTP/1.1 200"), "{rest}");
    }

    #[test]
    fn claude_requests_go_out_on_the_active_login_as_claude_code() {
        let mut server = mockito::Server::new();
        let upstream = server
            .mock("POST", "/v1/messages")
            .match_query(Matcher::UrlEncoded("beta".into(), "true".into()))
            .match_header("authorization", "Bearer a-live")
            .match_header("x-app", "cli")
            .match_header(
                "anthropic-beta",
                Matcher::Regex("oauth-2025-04-20.*,extra-beta$".into()),
            )
            .match_body(Matcher::PartialJson(json!({
                "model": "claude-sonnet-4-5",
                "system": [
                    {"type": "text", "text": "You are Claude Code, Anthropic's official CLI for Claude."},
                    {"type": "text", "text": "be brief"},
                ],
            })))
            .with_status(200)
            .with_header("content-type", "text/event-stream")
            .with_header("request-id", "req-1")
            .with_body("event: message_start\ndata: {}\n\n")
            .create();
        let (_tmp, claude) = signed_in_claude(&server, HOUR);
        let p = run(vec![Box::new(claude)]);
        let (status, head, body) = post(
            p.port,
            "/v1/messages",
            &format!("x-api-key: {KEY}\r\nanthropic-beta: extra-beta\r\nUser-Agent: some-sdk\r\n"),
            &json!({"model": "claude-sonnet-4-5", "system": "be brief", "stream": true, "messages": []}),
        );
        upstream.assert();
        assert_eq!(status, 200);
        assert!(head.contains("text/event-stream"), "{head}");
        assert!(head.contains("request-id: req-1"), "{head}");
        assert_eq!(body, "event: message_start\ndata: {}\n\n");
    }

    #[test]
    fn claude_codes_own_requests_pass_untouched() {
        let mut server = mockito::Server::new();
        let request = json!({"model": "claude-haiku-4-5", "system": "mine", "messages": [
            {"role":"user","content":[{"type":"text","text":"hello","cache_control":{"type":"ephemeral","ttl":"1h"}}]}
        ]});
        let upstream = server
            .mock("POST", "/v1/messages")
            .match_query(Matcher::Any)
            .match_body(Matcher::Json(request.clone()))
            .with_body("{}")
            .create();
        let (_tmp, claude) = signed_in_claude(&server, HOUR);
        let p = run(vec![Box::new(claude)]);
        let (status, _, _) = post(
            p.port,
            "/v1/messages",
            &format!("x-api-key: {KEY}\r\nUser-Agent: claude-cli/2.1.304 (external, cli)\r\n"),
            &request,
        );
        assert_eq!(status, 200);
        upstream.assert();
    }

    #[test]
    fn native_messages_keep_their_own_cache_breakpoints() {
        let mut server = mockito::Server::new();
        let marked = json!({"type":"text","text":"prefix","cache_control":{"type":"ephemeral"}});
        let request = json!({"model":"claude-x","system":[marked, marked],
            "messages":[{"role":"user","content":[marked, marked, {"type":"text","text":"new"}]}]});
        let mut expected = request.clone();
        expected["system"] = json!([
            {"type":"text","text":"You are Claude Code, Anthropic's official CLI for Claude."},
            marked, marked
        ]);
        let upstream = server
            .mock("POST", "/v1/messages")
            .match_query(Matcher::Any)
            .match_body(Matcher::Json(expected))
            .with_body("{}")
            .create();
        let (_tmp, claude) = signed_in_claude(&server, HOUR);
        let p = run(vec![Box::new(claude)]);
        let (status, _, body) = post(
            p.port,
            "/v1/messages",
            &format!("x-api-key: {KEY}\r\n"),
            &request,
        );
        assert_eq!(status, 200, "{body}");
        upstream.assert();
    }

    #[test]
    fn upstream_errors_come_back_as_they_are() {
        let mut server = mockito::Server::new();
        server
            .mock("POST", "/v1/messages")
            .match_query(Matcher::Any)
            .with_status(429)
            .with_header("retry-after", "30")
            .with_body(r#"{"type":"error"}"#)
            .create();
        let (_tmp, claude) = signed_in_claude(&server, HOUR);
        let p = run(vec![Box::new(claude)]);
        let (status, head, body) = post(
            p.port,
            "/v1/messages",
            &format!("x-api-key: {KEY}\r\n"),
            &json!({"model": "claude-x", "messages": []}),
        );
        assert_eq!(status, 429);
        assert_eq!(
            *p.backend.spent.lock().unwrap(),
            [("claude".to_owned(), None)],
            "an upstream's own refusal is not the login's"
        );
        assert!(head.contains("retry-after: 30"), "{head}");
        assert_eq!(body, r#"{"type":"error"}"#);
    }

    #[test]
    fn the_active_login_is_spent_but_never_refreshed() {
        let mut server = mockito::Server::new();
        let refresh = server.mock("POST", "/v1/oauth/token").expect(0).create();
        let (tmp, claude) = signed_in_claude(&server, -HOUR);
        let p = run(vec![Box::new(claude)]);
        let auth = format!("Authorization: Bearer {KEY}\r\n");
        let (status, _, body) = post(
            p.port,
            "/v1/messages",
            &auth,
            &json!({"model": "claude-x", "messages": []}),
        );
        assert_eq!(status, 401);
        assert!(body.contains("expired"), "{body}");
        refresh.assert();

        std::fs::remove_file(tmp.path().join(".credentials.json")).unwrap();
        let (status, _, body) = post(
            p.port,
            "/v1/messages",
            &auth,
            &json!({"model": "claude-x", "messages": []}),
        );
        assert_eq!(status, 503);
        assert!(body.contains("signed out"), "{body}");
        let told = p.backend.spent.lock().unwrap().clone();
        assert_eq!(told.len(), 2);
        assert!(told.iter().all(|(id, _)| id == "claude"));
        assert!(told[0].1.as_deref().unwrap().contains("expired"));
        assert!(told[1].1.as_deref().unwrap().contains("signed out"));
    }

    const CLAUDE_HELLO: &str = "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"id\":\"m1\",\"usage\":{\"input_tokens\":3}}}\n\n\
event: content_block_start\ndata: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"text\",\"text\":\"\"}}\n\n\
event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"hello\"}}\n\n\
event: message_delta\ndata: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\"},\"usage\":{\"output_tokens\":1}}\n\n\
event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n";

    #[test]
    fn a_chat_client_reaches_claude_through_translation() {
        let mut server = mockito::Server::new();
        let upstream = server
            .mock("POST", "/v1/messages")
            .match_query(Matcher::Any)
            .match_header("authorization", "Bearer a-live")
            .match_body(Matcher::PartialJson(json!({
                "model": "claude-x",
                "stream": true,
                "messages": [{"role": "user", "content": [{"type": "text", "text": "hi"}]}],
                "system": [
                    {"type": "text", "text": "You are Claude Code, Anthropic's official CLI for Claude."},
                    {"type": "text", "text": "rules"},
                ],
            })))
            .with_header("content-type", "text/event-stream")
            .with_body(CLAUDE_HELLO)
            .expect(2)
            .create();
        let (_tmp, claude) = signed_in_claude(&server, HOUR);
        let p = run(vec![Box::new(claude)]);
        let auth = format!("Authorization: Bearer {KEY}\r\n");
        let chat = json!({"model": "claude-x", "messages": [
            {"role": "system", "content": "rules"},
            {"role": "user", "content": "hi"},
        ]});
        let (status, head, body) = post(p.port, "/v1/chat/completions", &auth, &chat);
        assert_eq!(status, 200, "{body}");
        assert!(head.contains("application/json"), "{head}");
        let body: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(body["choices"][0]["message"]["content"], "hello");
        assert_eq!(body["choices"][0]["finish_reason"], "stop");
        assert_eq!(body["model"], "claude-x");

        let mut streamed = chat.clone();
        streamed["stream"] = json!(true);
        let (status, head, body) = post(p.port, "/v1/chat/completions", &auth, &streamed);
        assert_eq!(status, 200);
        assert!(head.contains("text/event-stream"), "{head}");
        assert!(body.contains(r#""content":"hello""#), "{body}");
        assert!(body.trim_end().ends_with("data: [DONE]"), "{body}");
        upstream.assert();
    }

    #[test]
    fn claude_caches_translated_prefixes_and_reports_reads_separately() {
        let mut server = mockito::Server::new();
        let cached = CLAUDE_HELLO.replace(
            r#""input_tokens":3"#,
            r#""input_tokens":3,"cache_read_input_tokens":5000,"cache_creation_input_tokens":200"#,
        );
        let upstream = server
            .mock("POST", "/v1/messages")
            .match_query(Matcher::Any)
            .match_request(|req| {
                let body: Value = serde_json::from_slice(req.body().unwrap()).unwrap();
                let mark = json!({"type":"ephemeral"});
                body["system"][1]["text"] == "rules"
                    && body["system"][1]["cache_control"] == mark
                    && body["messages"][0]["content"][0]["text"] == "hi"
                    && body["messages"][0]["content"][0]["cache_control"] == mark
                    && body.to_string().matches("cache_control").count() == 2
            })
            .with_header("content-type", "text/event-stream")
            .with_body(cached)
            .expect(3)
            .create();
        let (_tmp, claude) = signed_in_claude(&server, HOUR);
        let p = run(vec![Box::new(claude)]);
        let ask = |path, request| {
            let (status, _, body) = post(p.port, path, &format!("x-api-key: {KEY}\r\n"), &request);
            assert_eq!(status, 200, "{body}");
            serde_json::from_str::<Value>(&body).unwrap()
        };
        let chat = ask(
            "/v1/chat/completions",
            json!({"model":"claude-x","messages":[
            {"role":"system","content":"rules"},{"role":"user","content":"hi"}]}),
        );
        assert_eq!(chat["usage"]["prompt_tokens"], 5203);
        assert_eq!(
            chat["usage"]["prompt_tokens_details"]["cached_tokens"],
            5000
        );
        let responses = ask(
            "/v1/responses",
            json!({"model":"claude-x","instructions":"rules","input":"hi"}),
        );
        assert_eq!(responses["usage"]["input_tokens"], 5203);
        assert_eq!(
            responses["usage"]["input_tokens_details"]["cached_tokens"],
            5000
        );
        let gemini = ask(
            "/v1beta/models/claude-x:generateContent",
            json!({
                "systemInstruction":{"parts":[{"text":"rules"}]},
                "contents":[{"parts":[{"text":"hi"}]}]
            }),
        );
        assert_eq!(gemini["usageMetadata"]["promptTokenCount"], 5203);
        assert_eq!(gemini["usageMetadata"]["cachedContentTokenCount"], 5000);
        upstream.assert();
        let requests = recorded(&p);
        assert_eq!(requests.len(), 3);
        for r in requests {
            assert_eq!(
                (r.tokens.input, r.tokens.cache_read, r.tokens.cache_write_5m),
                (3, 5000, 200)
            );
        }
    }

    #[test]
    fn an_upstream_error_reaches_a_translated_client_in_its_shape() {
        let mut server = mockito::Server::new();
        server
            .mock("POST", "/v1/messages")
            .match_query(Matcher::Any)
            .with_status(529)
            .with_body(
                r#"{"type":"error","error":{"type":"overloaded_error","message":"Overloaded"}}"#,
            )
            .create();
        let (_tmp, claude) = signed_in_claude(&server, HOUR);
        let p = run(vec![Box::new(claude)]);
        let (status, _, body) = post(
            p.port,
            "/v1/chat/completions",
            &format!("Authorization: Bearer {KEY}\r\n"),
            &json!({"model": "claude-x", "messages": [{"role": "user", "content": "hi"}]}),
        );
        assert_eq!(status, 529);
        let body: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(
            body["error"]["message"],
            "Claude Code answered 529: Overloaded"
        );
    }

    const SESSION: &str = "af21312e-3837-41bb-b709-a0d37a95327d";

    fn claude_code_request(model: &str) -> Value {
        let user = json!({"device_id": "private-device", "account_uuid": "private-account",
                          "session_id": SESSION, "cc_entrypoint": "sdk-cli"});
        json!({"model": model, "max_tokens": 100, "metadata": {"user_id": user.to_string()},
               "system": [{"type":"text","text":"first"}, {"type":"text","text":"second"}],
               "messages": [{"role":"user","content":"hi"}]})
    }

    #[test]
    fn codex_caches_only_the_session_and_translated_prompt() {
        let mut server = mockito::Server::new();
        let upstream = server.mock("POST", "/responses")
            .match_header("session-id", SESSION)
            .match_header("thread-id", Matcher::Missing)
            .match_header("session_id", Matcher::Missing)
            .match_request(|req| {
                let body: Value = serde_json::from_slice(req.body().unwrap()).unwrap();
                body["instructions"] == ""
                    && body["input"][0] == json!({"type":"message","role":"developer",
                        "content":[{"type":"input_text","text":"first\n\nsecond"}]})
                    && body["input"][1]["role"] == "user"
                    && !body.to_string().contains("private-")
                    && body.get("metadata").is_none()
            })
            .with_body("data: {\"type\":\"response.completed\",\"response\":{\"usage\":{\"input_tokens\":5010,\"input_tokens_details\":{\"cached_tokens\":5000},\"output_tokens\":1}}}\n\n")
            .expect(2).create();
        let (_tmp, codex) = signed_in_codex(&server);
        let p = run(vec![Box::new(codex)]);
        let mut request = claude_code_request("gpt-5");
        for _ in 0..2 {
            let (status, _, body) = post(
                p.port,
                "/v1/messages",
                &format!("x-api-key: {KEY}\r\nsession-id: ignored\r\nthread-id: ignored\r\n"),
                &request,
            );
            assert_eq!(status, 200, "{body}");
            let body: Value = serde_json::from_str(&body).unwrap();
            assert_eq!(body["usage"]["input_tokens"], 10);
            assert_eq!(body["usage"]["cache_read_input_tokens"], 5000);
            request["messages"] = json!([{"role":"user","content":"hi"},
                {"role":"assistant","content":"hey"},{"role":"user","content":"again"}]);
        }
        upstream.assert();
    }

    #[test]
    fn invalid_session_metadata_is_ignored() {
        let mut server = mockito::Server::new();
        let upstream = server
            .mock("POST", "/responses")
            .match_header("session-id", Matcher::Missing)
            .match_body(Matcher::PartialJson(
                json!({"instructions":"first\n\nsecond"}),
            ))
            .with_body("data: {\"type\":\"response.completed\",\"response\":{}}\n\n")
            .expect(4)
            .create();
        let (_tmp, codex) = signed_in_codex(&server);
        let p = run(vec![Box::new(codex)]);
        for user in [
            "not JSON",
            "{}",
            r#"{"session_id":"bad\r\nX-Test: 1"}"#,
            r#"{"session_id":"not-a-uuid"}"#,
        ] {
            let mut request = claude_code_request("gpt-5");
            request["metadata"]["user_id"] = json!(user);
            let (status, _, body) = post(
                p.port,
                "/v1/messages",
                &format!("x-api-key: {KEY}\r\n"),
                &request,
            );
            assert_eq!(status, 200, "{body}");
        }
        upstream.assert();
    }

    #[test]
    fn claude_code_reaches_codex_through_translation() {
        let mut server = mockito::Server::new();
        let upstream = server
            .mock("POST", "/responses")
            .match_header("chatgpt-account-id", "ws-1")
            .match_body(Matcher::PartialJson(json!({
                "model": "gpt-5",
                "stream": true,
                "store": false,
                "instructions": "sys",
                "input": [{"type": "message", "role": "user", "content": [{"type": "input_text", "text": "hi"}]}],
            })))
            .with_header("content-type", "text/event-stream")
            .with_body(concat!(
                "data: {\"type\":\"response.created\",\"response\":{\"id\":\"r1\"}}\n\n",
                "data: {\"type\":\"response.output_text.delta\",\"delta\":\"hey\"}\n\n",
                "data: {\"type\":\"response.completed\",\"response\":{\"usage\":{\"input_tokens\":5,\"output_tokens\":1}}}\n\n",
            ))
            .create();
        let (_tmp, codex) = signed_in_codex(&server);
        let p = run(vec![Box::new(codex)]);
        let (status, _, body) = post(
            p.port,
            "/v1/messages",
            &format!("x-api-key: {KEY}\r\nUser-Agent: claude-cli/2.1.304 (external, cli)\r\n"),
            &json!({"model": "gpt-5", "max_tokens": 100, "system": "sys", "messages": [{"role": "user", "content": "hi"}]}),
        );
        assert_eq!(status, 200, "{body}");
        upstream.assert();
        let body: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(body["type"], "message");
        assert_eq!(body["content"], json!([{"type": "text", "text": "hey"}]));
        assert_eq!(body["stop_reason"], "end_turn");
        assert_eq!(body["usage"]["input_tokens"], 5);
    }

    #[test]
    fn what_the_proxy_cannot_answer_is_named() {
        let server = mockito::Server::new();
        let (_tmp, claude) = signed_in_claude(&server, HOUR);
        let p = run(vec![Box::new(claude)]);
        let auth = format!("Authorization: Bearer {KEY}\r\n");
        let (status, _, body) = post(
            p.port,
            "/v1/chat/completions",
            &auth,
            &json!({"model": "llama"}),
        );
        assert_eq!(status, 404);
        assert!(body.contains("provider/model"), "{body}");
        let (status, _, _) = post(p.port, "/v1/chat/completions", &auth, &json!({}));
        assert_eq!(status, 400);
        let (status, _, _) = post(p.port, "/v1/nothing", &auth, &json!({}));
        assert_eq!(status, 404);
    }

    #[test]
    fn a_chunked_request_is_read() {
        let mut server = mockito::Server::new();
        let upstream = server
            .mock("POST", "/v1/messages")
            .match_query(Matcher::Any)
            .with_body("{}")
            .create();
        let (_tmp, claude) = signed_in_claude(&server, HOUR);
        let p = run(vec![Box::new(claude)]);
        let body = json!({"model": "claude-x", "messages": []}).to_string();
        let (half, rest) = body.split_at(10);
        let (status, _, _) = send(
            p.port,
            &format!(
                "POST /v1/messages HTTP/1.1\r\nx-api-key: {KEY}\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n{half}\r\n{:x}\r\n{rest}\r\n0\r\n\r\n",
                half.len(),
                rest.len()
            ),
        );
        assert_eq!(status, 200);
        upstream.assert();
    }

    fn signed_in_codex(server: &mockito::Server) -> (tempfile::TempDir, Codex) {
        let tmp = tempfile::tempdir().unwrap();
        let exp = crate::fsx::now_ms() / 1000 + 3600;
        let claims = json!({"exp": exp, "https://api.openai.com/auth": {"chatgpt_account_user_id": "user-1__ws-1"}});
        crate::fsx::write_json(
            &tmp.path().join("auth.json"),
            &json!({"tokens": {
                "access_token": fake_jwt(claims.clone()),
                "id_token": fake_jwt(claims),
                "refresh_token": "r",
                "account_id": "ws-1",
            }}),
        )
        .unwrap();
        let codex = Codex::at(tmp.path(), codex::Api::local(&server.url()), 0);
        (tmp, codex)
    }

    #[test]
    fn codex_gets_a_streamed_unstored_request_for_its_workspace() {
        let mut server = mockito::Server::new();
        let upstream = server
            .mock("POST", "/responses")
            .match_header("chatgpt-account-id", "ws-1")
            .match_header("authorization", Matcher::Regex("^Bearer ey".into()))
            .match_body(Matcher::PartialJson(
                json!({"store": false, "stream": true, "instructions": ""}),
            ))
            .with_header("content-type", "text/event-stream")
            .with_body(concat!(
                "data: {\"type\":\"response.output_text.delta\",\"delta\":\"hi\"}\n\n",
                "data: {\"type\":\"response.output_item.done\",\"output_index\":0,\"item\":{\"type\":\"message\",\"content\":[{\"type\":\"output_text\",\"text\":\"hi\"}]}}\n\n",
                "data: {\"type\":\"response.completed\",\"response\":{\"object\":\"response\",\"status\":\"completed\",\"output\":[]}}\n\n",
            ))
            .expect(2)
            .create();
        let (_tmp, codex) = signed_in_codex(&server);
        let p = run(vec![Box::new(codex)]);
        let auth = format!("Authorization: Bearer {KEY}\r\n");
        let (status, _, body) = post(
            p.port,
            "/v1/responses",
            &auth,
            &json!({"model": "gpt-5", "input": "hi", "stream": true, "temperature": 1}),
        );
        assert_eq!(status, 200, "{body}");
        assert!(body.contains("response.output_text.delta"), "{body}");
        let (status, _, body) = post(
            p.port,
            "/v1/responses",
            &auth,
            &json!({"model": "gpt-5", "input": "hi"}),
        );
        assert_eq!(status, 200, "{body}");
        let body: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(body["object"], "response");
        assert_eq!(body["status"], "completed");
        assert_eq!(body["output"][0]["content"][0]["text"], "hi");
        upstream.assert();
    }

    #[test]
    fn models_lists_the_providers_with_an_active_login() {
        let server = mockito::Server::new();
        let (_tmp, claude) = signed_in_claude(&server, HOUR);
        let p = run(vec![Box::new(claude)]);
        let get = |extra: &str| {
            send(
                p.port,
                &format!("GET /v1/models HTTP/1.1\r\nAuthorization: Bearer {KEY}\r\n{extra}\r\n"),
            )
        };
        let (status, _, body) = get("");
        assert_eq!(status, 200);
        let body: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(body["object"], "list");
        let (_, _, body) = get("anthropic-version: 2023-06-01\r\n");
        let body: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(body["data"][0]["type"], "model");
        assert_eq!(body["data"][0]["id"], "claude-opus-4-5");
        assert_eq!(body["has_more"], false);
    }

    #[test]
    fn turning_it_off_frees_the_port() {
        let p = run(Vec::new());
        let backend = Arc::new(Test {
            providers: Vec::new(),
            settings: on(),
            spent: Mutex::default(),
            recorded: Mutex::default(),
        });
        let off = settings::Settings {
            enabled: false,
            ..on()
        };
        p.control.apply(Arc::downgrade(&backend), off.bind());
        assert_eq!(p.control.status(), (None, None));
        assert!(std::net::TcpListener::bind(("127.0.0.1", p.port)).is_ok());

        let taken = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let busy = settings::Settings {
            port: taken.local_addr().unwrap().port(),
            ..on()
        };
        p.control.apply(Arc::downgrade(&backend), busy.bind());
        let (running, error) = p.control.status();
        assert_eq!(running, None);
        assert!(error.unwrap().contains("cannot listen"));
    }

    #[test]
    fn lan_listens_on_every_interface_and_back() {
        let backend = Arc::new(Test {
            providers: Vec::new(),
            settings: on(),
            spent: Mutex::default(),
            recorded: Mutex::default(),
        });
        let control = Control::default();
        let lan = settings::Settings { lan: true, ..on() };
        control.apply(Arc::downgrade(&backend), lan.bind());
        let addr = control.status().0.expect("the proxy did not start");
        assert!(addr.ip().is_unspecified(), "{addr}");
        assert!(TcpStream::connect(("127.0.0.1", addr.port())).is_ok());

        let local = settings::Settings {
            port: addr.port(),
            ..on()
        };
        control.apply(Arc::downgrade(&backend), local.bind());
        let addr = control.status().0.expect("the proxy did not restart");
        assert!(addr.ip().is_loopback(), "{addr}");
    }

    #[test]
    fn the_default_route_names_its_interface() {
        let dir = tempfile::tempdir().unwrap();
        let route = dir.path().join("route");
        std::fs::write(
            &route,
            "Iface\tDestination\tGateway\n\
             docker0\t000011AC\t00000000\n\
             eth0\t00000000\t0101A8C0\n",
        )
        .unwrap();
        assert_eq!(default_interface(&route).as_deref(), Some("eth0"));
        std::fs::write(&route, "Iface\tDestination\n").unwrap();
        assert_eq!(default_interface(&route), None);
        assert_eq!(default_interface(&dir.path().join("none")), None);
    }

    #[test]
    fn an_api_key_goes_to_the_path_its_plan_draws_on() {
        let mut server = mockito::Server::new();
        let chat = server
            .mock("POST", "/coding/paas/v4/chat/completions")
            .match_header("authorization", "Bearer zk-1")
            .with_body("{}")
            .create();
        let messages = server
            .mock("POST", "/anthropic/v1/messages")
            .match_request(|req| !req.utf8_lossy_body().unwrap().contains("cache_control"))
            .match_header("x-api-key", "zk-1")
            .match_header("anthropic-version", "2023-06-01")
            .with_body(CLAUDE_HELLO)
            .expect(2)
            .create();
        let glm = crate::apikey::ApiKey::glm()
            .with(None, |name| {
                (name == "Z_AI_API_KEY").then(|| "zk-1".to_owned())
            })
            .inferring_at(&server.url());
        let p = run(vec![Box::new(glm)]);
        let auth = format!("Authorization: Bearer {KEY}\r\n");
        let model = json!({"model": "glm-4.6", "messages": []});
        assert_eq!(post(p.port, "/v1/chat/completions", &auth, &model).0, 200);
        assert_eq!(post(p.port, "/v1/messages", &auth, &model).0, 200);
        let (status, _, body) = post(
            p.port,
            "/v1/responses",
            &auth,
            &json!({"model": "glm-4.6", "input": "hi"}),
        );
        assert_eq!(status, 200, "{body}");
        let body: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(body["output"][0]["content"][0]["text"], "hello");
        chat.assert();
        messages.assert();
    }

    #[test]
    fn opencode_is_reached_by_name_in_each_models_own_format() {
        let opencode = crate::apikey::ApiKey::opencode().with(None, |_| None);
        assert_eq!(
            opencode.formats("claude-sonnet-4-5"),
            vec![remuda_proxy::Format::Messages]
        );
        assert_eq!(
            opencode.formats("gpt-5"),
            vec![remuda_proxy::Format::Responses]
        );
        assert_eq!(
            opencode.formats("glm-4.6"),
            vec![remuda_proxy::Format::Chat]
        );
        assert_eq!(
            route::route("opencode/claude-sonnet-4-5", &["claude", "opencode"]),
            Some(("opencode".to_owned(), "claude-sonnet-4-5"))
        );
    }

    #[test]
    fn grok_goes_out_as_the_grok_cli() {
        let mut server = mockito::Server::new();
        let upstream = server
            .mock("POST", "/responses")
            .match_header("authorization", Matcher::Regex("^Bearer ey".into()))
            .match_header("x-xai-token-auth", "xai-grok-cli")
            .match_header("x-grok-client-identifier", "grok-shell")
            .match_header(
                "x-grok-client-version",
                Matcher::Regex(r"^\d+\.\d+\.\d+$".into()),
            )
            .match_header("user-agent", Matcher::Regex("^xai-grok-workspace/".into()))
            .with_body("{}")
            .create();
        let tmp = tempfile::tempdir().unwrap();
        let exp = crate::fsx::now_ms() / 1000 + 3600;
        crate::fsx::write_json(
            &tmp.path().join("auth.json"),
            &json!({"https://auth.x.ai::client": {"key": fake_jwt(json!({"exp": exp, "sub": "u"})), "refresh_token": "r"}}),
        )
        .unwrap();
        let grok = crate::grok::Grok::at(tmp.path(), crate::grok::Api::local(&server.url()));
        let p = run(vec![Box::new(grok)]);
        let (status, _, body) = post(
            p.port,
            "/v1/responses",
            &format!("Authorization: Bearer {KEY}\r\n"),
            &json!({"model": "grok-4.7", "input": "hi"}),
        );
        assert_eq!(status, 200, "{body}");
        upstream.assert();
    }

    #[test]
    fn kimi_takes_every_format_on_its_own_path() {
        let mut server = mockito::Server::new();
        let mocks: Vec<_> = ["/chat/completions", "/responses", "/messages"]
            .iter()
            .map(|path| {
                server
                    .mock("POST", *path)
                    .match_header("authorization", "Bearer k-live")
                    .match_header("x-msh-platform", "kimi_code_cli")
                    .with_body("{}")
                    .create()
            })
            .collect();
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(tmp.path().join("credentials")).unwrap();
        crate::fsx::write_json(
            &tmp.path().join("credentials/kimi-code.json"),
            &json!({"access_token": "k-live", "refresh_token": "r", "expires_at": crate::fsx::now_ms() / 1000 + 3600}),
        )
        .unwrap();
        let kimi = crate::kimi::Kimi::at(tmp.path(), crate::kimi::Api::local(&server.url()));
        let p = run(vec![Box::new(kimi)]);
        let auth = format!("Authorization: Bearer {KEY}\r\n");
        for path in ["/v1/chat/completions", "/v1/responses", "/v1/messages"] {
            let (status, _, body) = post(p.port, path, &auth, &json!({"model": "kimi-for-coding"}));
            assert_eq!(status, 200, "{path}: {body}");
        }
        for m in mocks {
            m.assert();
        }
    }

    #[test]
    fn opencode_sends_each_family_to_its_makers_path() {
        let mut server = mockito::Server::new();
        let translated = server
            .mock("POST", "/openai/v1/responses")
            .match_header("session-id", Matcher::Missing)
            .match_body(Matcher::PartialJson(
                json!({"instructions":"first\n\nsecond"}),
            ))
            .with_body("data: {\"type\":\"response.completed\",\"response\":{}}\n\n")
            .create();
        let mocks = [
            server
                .mock("POST", "/anthropic/v1/messages")
                .match_header("x-api-key", "oc-1")
                .with_body("{}")
                .create(),
            server
                .mock("POST", "/openai/v1/responses")
                .match_header("authorization", "Bearer oc-1")
                .with_body("{}")
                .create(),
            server
                .mock("POST", "/openai/v1/chat/completions")
                .match_header("authorization", "Bearer oc-1")
                .with_body("{}")
                .create(),
        ];
        let opencode = crate::apikey::ApiKey::opencode()
            .with(None, |name| {
                (name == "OPENCODE_API_KEY").then(|| "oc-1".to_owned())
            })
            .inferring_at(&server.url());
        let p = run(vec![Box::new(opencode)]);
        let auth = format!("Authorization: Bearer {KEY}\r\n");
        let (status, _, body) = post(
            p.port,
            "/v1/messages",
            &auth,
            &claude_code_request("opencode/gpt-5"),
        );
        assert_eq!(status, 200, "{body}");
        translated.assert();
        let send = |path: &str, model: &str| post(p.port, path, &auth, &json!({"model": model})).0;
        assert_eq!(send("/v1/messages", "opencode/claude-sonnet-4-5"), 200);
        assert_eq!(send("/v1/responses", "opencode/gpt-5"), 200);
        assert_eq!(send("/v1/chat/completions", "opencode/glm-4.6"), 200);
        assert_eq!(send("/v1/chat/completions", "opencode/gemini-3-pro"), 400);
        for m in mocks {
            m.assert();
        }
    }

    #[test]
    fn codex_is_sent_none_of_the_fields_it_refuses() {
        let mut server = mockito::Server::new();
        let upstream = server
            .mock("POST", "/responses")
            .match_header("session_id", "s-1")
            .match_body(Matcher::PartialJson(
                json!({"input":"hi","instructions":"native"}),
            ))
            .match_request(|req| {
                let body: Value = serde_json::from_slice(req.body().unwrap()).unwrap();
                [
                    "temperature",
                    "top_p",
                    "max_output_tokens",
                    "previous_response_id",
                    "stream_options",
                ]
                .iter()
                .all(|f| body.get(f).is_none())
                    && req.header("chatgpt-account-id").is_empty()
            })
            .with_body("data: {}\n\n")
            .create();
        let tmp = tempfile::tempdir().unwrap();
        let exp = crate::fsx::now_ms() / 1000 + 3600;
        let claims = json!({"exp": exp, "https://api.openai.com/auth": {"chatgpt_account_user_id": "user-1"}});
        crate::fsx::write_json(
            &tmp.path().join("auth.json"),
            &json!({"tokens": {"access_token": fake_jwt(claims.clone()), "id_token": fake_jwt(claims), "refresh_token": "r"}}),
        )
        .unwrap();
        let codex = Codex::at(tmp.path(), codex::Api::local(&server.url()), 0);
        let p = run(vec![Box::new(codex)]);
        let (status, _, body) = post(
            p.port,
            "/v1/responses",
            &format!("Authorization: Bearer {KEY}\r\nsession_id: s-1\r\n"),
            &json!({"model": "gpt-5", "input": "hi", "instructions": "native", "stream": true, "temperature": 1, "top_p": 1,
                    "max_output_tokens": 9, "previous_response_id": "r0", "stream_options": {}}),
        );
        assert_eq!(status, 200, "{body}");
        upstream.assert();
    }

    #[test]
    fn gemini_uses_the_upstream_token_counter_without_generating() {
        let mut server = mockito::Server::new();
        let upstream = server.mock("POST","/v1/messages/count_tokens")
            .match_request(|req| !req.utf8_lossy_body().unwrap().contains("cache_control"))
            .match_query(Matcher::UrlEncoded("beta".into(),"true".into()))
            .match_body(Matcher::PartialJson(json!({"model":"claude-x","messages":[{"role":"user","content":[{"type":"text","text":"test"}]}]})))
            .with_body(r#"{"input_tokens":13}"#).expect(2).create();
        let (_tmp, claude) = signed_in_claude(&server, HOUR);
        let p = run(vec![Box::new(claude)]);
        for field in ["generateContentRequest", "generate_content_request"] {
            let (status, _, body) = post(
                p.port,
                "/v1beta/models/claude-x:countTokens",
                &format!("x-goog-api-key: {KEY}\r\n"),
                &json!({(field):{"contents":[{"parts":[{"text":"test"}]}]}}),
            );
            assert_eq!(status, 200, "{body}");
            assert_eq!(body, r#"{"totalTokens":13}"#);
        }
        upstream.assert();
        assert!(p.backend.recorded.lock().unwrap().is_empty());
    }

    #[test]
    fn claude_counts_tokens_on_its_own_endpoint() {
        let mut server = mockito::Server::new();
        let upstream = server
            .mock("POST", "/v1/messages/count_tokens")
            .match_query(Matcher::UrlEncoded("beta".into(), "true".into()))
            .with_body(r#"{"input_tokens":3}"#)
            .create();
        let (_tmp, claude) = signed_in_claude(&server, HOUR);
        let p = run(vec![Box::new(claude)]);
        let (status, _, body) = post(
            p.port,
            "/v1/messages/count_tokens",
            &format!("x-api-key: {KEY}\r\n"),
            &json!({"model": "claude-x", "messages": []}),
        );
        assert_eq!(status, 200);
        assert_eq!(body, r#"{"input_tokens":3}"#);
        upstream.assert();
    }

    #[test]
    fn every_client_is_offered_every_model_it_can_reach() {
        let server = mockito::Server::new();
        let (_tmp, claude) = signed_in_claude(&server, HOUR);
        let (_ctmp, codex) = signed_in_codex(&server);
        let p = run(vec![Box::new(claude), Box::new(codex)]);
        let (_, _, mixed) = send(
            p.port,
            &format!(
                "GET /v1/models HTTP/1.1\r\nx-api-key: {KEY}\r\nanthropic-version: 2023-06-01\r\nx-goog-api-client: gl-python/3.12\r\n\r\n"
            ),
        );
        assert_eq!(
            serde_json::from_str::<Value>(&mixed).unwrap()["has_more"],
            false
        );
        let get = |extra: &str| {
            let (_, _, body) = send(
                p.port,
                &format!("GET /v1/models HTTP/1.1\r\nAuthorization: Bearer {KEY}\r\n{extra}\r\n"),
            );
            let v: Value = serde_json::from_str(&body).unwrap();
            v["data"]
                .as_array()
                .unwrap()
                .iter()
                .map(|m| m["id"].as_str().unwrap().to_owned())
                .collect::<Vec<_>>()
        };
        let anthropic = get("anthropic-version: 2023-06-01\r\n");
        assert!(anthropic.contains(&"gpt-5".to_owned()), "{anthropic:?}");
        assert_eq!(anthropic, get(""));
    }

    #[test]
    fn claude_code_reaches_a_chat_only_model() {
        let mut server = mockito::Server::new();
        let upstream = server
            .mock("POST", "/openai/v1/chat/completions")
            .match_body(Matcher::PartialJson(
                json!({"model": "glm-4.6", "stream": true}),
            ))
            .with_header("content-type", "text/event-stream")
            .with_body(concat!(
                "data: {\"id\":\"c\",\"choices\":[{\"delta\":{\"content\":\"ok\"}}]}\n\n",
                "data: {\"id\":\"c\",\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n",
                "data: [DONE]\n\n",
            ))
            .create();
        let opencode = crate::apikey::ApiKey::opencode()
            .with(None, |name| {
                (name == "OPENCODE_API_KEY").then(|| "oc-1".to_owned())
            })
            .inferring_at(&server.url());
        let p = run(vec![Box::new(opencode)]);
        let (status, _, body) = post(
            p.port,
            "/v1/messages",
            &format!("x-api-key: {KEY}\r\nUser-Agent: claude-cli/2.1.304 (external, cli)\r\n"),
            &json!({"model": "opencode/glm-4.6", "max_tokens": 10, "messages": [{"role": "user", "content": "hi"}]}),
        );
        assert_eq!(status, 200, "{body}");
        upstream.assert();
        let body: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(body["content"], json!([{"type": "text", "text": "ok"}]));
        assert_eq!(body["stop_reason"], "end_turn");
    }

    fn recorded(p: &Running) -> Vec<inferfolio::usage::requests::Request> {
        p.backend.recorded.lock().unwrap().clone()
    }

    #[test]
    fn a_passed_through_answer_is_logged_with_the_ids_the_client_got() {
        use inferfolio::usage::requests::Outcome;
        let mut server = mockito::Server::new();
        server
            .mock("POST", "/v1/messages")
            .match_query(Matcher::Any)
            .with_header("request-id", "req_1")
            .with_body(
                r#"{"id":"msg_1","usage":{"input_tokens":4,"cache_read_input_tokens":10,"cache_creation_input_tokens":2,"output_tokens":7}}"#,
            )
            .create();
        let (_tmp, claude) = signed_in_claude(&server, HOUR);
        let p = run(vec![Box::new(claude)]);
        let (status, _, _) = post(
            p.port,
            "/v1/messages",
            &format!("x-api-key: {KEY}\r\n"),
            &json!({"model": "claude-x", "messages": []}),
        );
        assert_eq!(status, 200);

        let logged = recorded(&p);
        assert_eq!(logged.len(), 1);
        let r = &logged[0];
        assert_eq!(
            (r.provider.as_str(), r.model.as_str()),
            ("claude", "claude-x")
        );
        assert_eq!(r.account_id.as_deref(), Some("u-1"));
        assert_eq!(r.name.as_deref(), Some("work"));
        assert_eq!(r.key.as_deref(), Some("k"));
        assert_eq!((r.format.as_str(), r.stream), ("messages", false));
        assert_eq!((r.outcome, r.status), (Outcome::Ok, 200));
        assert_eq!(r.dedup_parts(), Some(("msg_1", "req_1")));
        assert_eq!(
            (
                r.tokens.input,
                r.tokens.cache_read,
                r.tokens.cache_write_5m,
                r.tokens.output
            ),
            (4, 10, 2, 7)
        );
        assert!(r.first_byte_ms.is_some_and(|ms| ms <= r.latency_ms));
    }

    #[test]
    fn a_passed_through_stream_reaches_the_client_whole_and_is_read_for_usage() {
        let mut server = mockito::Server::new();
        server
            .mock("POST", "/v1/messages")
            .match_query(Matcher::Any)
            .with_header("content-type", "text/event-stream")
            .with_body(CLAUDE_HELLO)
            .create();
        let (_tmp, claude) = signed_in_claude(&server, HOUR);
        let p = run(vec![Box::new(claude)]);
        let (status, _, body) = post(
            p.port,
            "/v1/messages",
            &format!("x-api-key: {KEY}\r\n"),
            &json!({"model": "claude-x", "messages": [], "stream": true}),
        );
        assert_eq!(status, 200);
        assert_eq!(body, CLAUDE_HELLO);

        let r = &recorded(&p)[0];
        assert!(r.stream);
        assert_eq!(r.message_id.as_deref(), Some("m1"));
        assert_eq!((r.tokens.input, r.tokens.output), (3, 1));
    }

    #[test]
    fn a_translated_answer_is_logged_with_the_id_the_encoder_wrote() {
        let mut server = mockito::Server::new();
        server
            .mock("POST", "/v1/messages")
            .match_query(Matcher::Any)
            .with_header("content-type", "text/event-stream")
            .with_body(CLAUDE_HELLO)
            .create();
        let (_tmp, claude) = signed_in_claude(&server, HOUR);
        let p = run(vec![Box::new(claude)]);
        let (_, _, body) = post(
            p.port,
            "/v1/chat/completions",
            &format!("Authorization: Bearer {KEY}\r\n"),
            &json!({"model": "claude-x", "messages": [{"role": "user", "content": "hi"}]}),
        );
        let body: Value = serde_json::from_str(&body).unwrap();

        let r = &recorded(&p)[0];
        assert_eq!(r.format, "chat");
        assert_eq!(r.message_id.as_deref(), body["id"].as_str());
        assert_eq!(r.message_id.as_deref(), Some("chatcmpl-m1"));
    }

    #[test]
    fn a_translated_answer_that_failed_is_logged_with_the_status_the_client_got() {
        use inferfolio::usage::requests::Outcome;
        let mut server = mockito::Server::new();
        server
            .mock("POST", "/v1/messages")
            .match_query(Matcher::Any)
            .with_header("content-type", "text/event-stream")
            .with_body("event: error\ndata: {\"type\":\"error\",\"error\":{\"type\":\"overloaded_error\",\"message\":\"busy\"}}\n\n")
            .create();
        let (_tmp, claude) = signed_in_claude(&server, HOUR);
        let p = run(vec![Box::new(claude)]);
        let (status, _, _) = post(
            p.port,
            "/v1/chat/completions",
            &format!("Authorization: Bearer {KEY}\r\n"),
            &json!({"model": "claude-x", "messages": [{"role": "user", "content": "hi"}]}),
        );

        assert_eq!(status, 529);
        let r = &recorded(&p)[0];
        assert_eq!((r.outcome, r.status), (Outcome::Failed, 529));
    }

    #[test]
    fn failures_are_logged_and_a_token_count_is_not() {
        use inferfolio::usage::requests::Outcome;
        let mut server = mockito::Server::new();
        server
            .mock("POST", "/v1/messages")
            .match_query(Matcher::Any)
            .with_status(429)
            .with_body(r#"{"type":"error"}"#)
            .create();
        server
            .mock("POST", "/v1/messages/count_tokens")
            .match_query(Matcher::Any)
            .with_body(r#"{"input_tokens":3}"#)
            .create();
        let (tmp, claude) = signed_in_claude(&server, HOUR);
        let p = run(vec![Box::new(claude)]);
        let auth = format!("x-api-key: {KEY}\r\n");
        let ask = json!({"model": "claude-x", "messages": []});
        post(p.port, "/v1/messages", &auth, &ask);
        post(p.port, "/v1/messages/count_tokens", &auth, &ask);
        std::fs::remove_file(tmp.path().join(".credentials.json")).unwrap();
        post(p.port, "/v1/messages", &auth, &ask);

        let logged = recorded(&p);
        assert_eq!(logged.len(), 2);
        assert_eq!(
            (logged[0].outcome, logged[0].status),
            (Outcome::Failed, 429)
        );
        assert_eq!(
            (logged[1].outcome, logged[1].status),
            (Outcome::Failed, 503)
        );
        assert_eq!(logged[1].account_id, None);
    }
}
