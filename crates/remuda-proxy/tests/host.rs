//! A host with no Remuda store or CLI providers.
use std::net::TcpListener;
use std::sync::{Arc, mpsc};
use std::time::Duration;

use inferfolio::usage::requests::Request;
use remuda_proxy::{Backend, Bind, Control, Format, Provider, Upstream};
use serde_json::json;

struct Local {
    url: String,
}

struct Login(u32);

impl Provider for Local {
    type Login = Login;
    fn id(&self) -> &'static str {
        "local"
    }
    fn name(&self) -> &'static str {
        "Local"
    }
    fn live(&self) -> anyhow::Result<Option<Login>> {
        Ok(Some(Login(7)))
    }
    fn formats(&self, _: &str) -> Vec<Format> {
        vec![Format::Chat]
    }
    fn upstream(&self, login: &Login, _: Format, _: &str) -> Option<Upstream> {
        Some(Upstream {
            url: format!("{}/chat", self.url),
            headers: vec![("x-account", login.0.to_string())],
        })
    }
}

struct Host {
    provider: Local,
    key: &'static str,
    journal: mpsc::Sender<Request>,
}

impl Backend for Host {
    type Provider = Local;
    fn authenticate(&self, presented: &str) -> Option<String> {
        (presented == self.key).then(|| "client-id".to_owned())
    }
    fn providers(&self) -> Vec<&Local> {
        vec![&self.provider]
    }
    fn record(&self, request: Request) {
        self.journal.send(request).unwrap();
    }
}

#[test]
fn losing_the_backend_is_distinct_from_disabling_the_listener() {
    let host = Arc::new(Host {
        provider: Local { url: String::new() },
        key: "test",
        journal: mpsc::channel().0,
    });
    let backend = Arc::downgrade(&host);
    let control = Control::default();
    control.apply(
        backend.clone(),
        Some(Bind {
            port: 0,
            lan: false,
        }),
    );
    assert!(control.status().0.is_some());

    drop(host);
    let (addr, error) = control.status();
    assert_eq!(addr, None);
    assert!(error.unwrap().contains("backend"));

    control.apply(backend, None);
    assert_eq!(control.status(), (None, None));
}

#[test]
fn an_independent_host_authenticates_routes_and_records() {
    let mut server = mockito::Server::new();
    let upstream = server
        .mock("POST", "/chat")
        .match_header("x-account", "7")
        .match_header("authorization", mockito::Matcher::Missing)
        .match_body(mockito::Matcher::PartialJson(json!({"model":"example"})))
        .with_header("content-type", "application/json")
        .with_body(r#"{"id":"answer","choices":[]}"#)
        .create();
    let (journal, records) = mpsc::channel();
    let host = Arc::new(Host {
        provider: Local { url: server.url() },
        key: "first",
        journal,
    });
    let control = Control::default();
    let bind = Some(Bind {
        port: 0,
        lan: false,
    });
    control.apply(Arc::downgrade(&host), bind);
    let addr = control.status().0.unwrap();
    assert!(addr.ip().is_loopback());
    let client = reqwest::blocking::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(5))
        .build()
        .unwrap();
    let call = |key| {
        client
            .post(format!("http://{addr}/v1/chat/completions"))
            .bearer_auth(key)
            .body(r#"{"model":"local/example","messages":[]}"#)
            .send()
            .unwrap()
    };
    assert_eq!(call("invalid").status(), 401);
    let ok = call("first");
    assert_eq!(ok.status(), 200);
    assert!(ok.text().unwrap().contains("answer"));
    upstream.assert();
    let record = records.recv_timeout(Duration::from_secs(3)).unwrap();
    assert_eq!(record.key.as_deref(), Some("client-id"));
    assert_eq!(record.provider, "local");
    assert_eq!(record.model, "example");
    assert!(records.try_recv().is_err());

    // Replacing a host on the same address must revoke the old key.
    let moved = Arc::new(Host {
        provider: Local { url: server.url() },
        key: "second",
        journal: host.journal.clone(),
    });
    let fixed = Some(Bind {
        port: addr.port(),
        lan: false,
    });
    control.apply(Arc::downgrade(&host), fixed);
    control.apply(Arc::downgrade(&moved), fixed);
    assert_eq!(control.status(), (Some(addr), None));
    assert_eq!(call("first").status(), 401);
    drop(control);
    TcpListener::bind(addr).unwrap();
}

#[test]
fn scoped_attempts_use_host_logins_and_recheck_permission_after_a_refusal() {
    use remuda_proxy::{Access, Feedback, Refusal, RouteRequest, Scope, Selection};
    use std::sync::atomic::{AtomicBool, Ordering};

    struct Scoped {
        local: Local,
        revoked: AtomicBool,
    }

    impl Backend for Scoped {
        type Provider = Local;
        fn providers(&self) -> Vec<&Local> {
            vec![&self.local]
        }
        fn authorize(&self, presented: &str) -> Option<Access> {
            (presented == "test-key").then(|| Access {
                id: "client".into(),
                scope: Some(Scope {
                    aliases: vec!["review".into()],
                    fallback: None,
                }),
            })
        }
        fn select(&self, request: RouteRequest<'_>) -> Result<Selection<'_, Local>, Refusal> {
            assert_eq!(request.presented(), Some("test-key"));
            assert_eq!(request.key_id, "client");
            assert_eq!(request.alias, "review");
            if self.revoked.load(Ordering::SeqCst) {
                assert_eq!(request.attempted, ["local/first"]);
                return Err(Refusal {
                    status: 403,
                    message: "revoked".into(),
                    retry_after_secs: None,
                });
            }
            assert!(request.attempted.is_empty());
            Ok(Selection {
                provider: &self.local,
                model: "first".into(),
                login: Login(42),
                account_id: "team".into(),
                name: "work".into(),
                feedback: Box::new(|result| {
                    assert!(matches!(
                        result,
                        Feedback::Temporary {
                            retry_after_secs: Some(12)
                        }
                    ));
                    self.revoked.store(true, Ordering::SeqCst);
                }),
            })
        }
    }

    let mut server = mockito::Server::new();
    let upstream = server
        .mock("POST", "/chat")
        .match_header("x-account", "42")
        .match_header("authorization", mockito::Matcher::Missing)
        .match_body(mockito::Matcher::PartialJson(json!({"model":"first"})))
        .with_status(503)
        .with_header("retry-after", "12")
        .expect(1)
        .create();
    let host = Arc::new(Scoped {
        local: Local { url: server.url() },
        revoked: AtomicBool::new(false),
    });
    let control = Control::default();
    control.apply(
        Arc::downgrade(&host),
        Some(Bind {
            port: 0,
            lan: false,
        }),
    );
    let addr = control.status().0.unwrap();
    let client = reqwest::blocking::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(5))
        .build()
        .unwrap();
    let url = format!("http://{addr}/v1beta/models");
    let models = client
        .get(&url)
        .header("x-goog-api-key", "test-key")
        .send()
        .unwrap();
    let list: serde_json::Value = serde_json::from_str(&models.text().unwrap()).unwrap();
    assert_eq!(list["models"].as_array().unwrap().len(), 1);
    assert_eq!(list["models"][0]["name"], "models/review");
    let hidden = client
        .get(format!("{url}/local/first"))
        .header("x-goog-api-key", "test-key")
        .send()
        .unwrap();
    assert_eq!(hidden.status(), 404);
    let denied = client
        .post(format!("{url}/other:generateContent"))
        .header("x-goog-api-key", "test-key")
        .body(r#"{"model":"review","contents":[]}"#)
        .send()
        .unwrap();
    assert_eq!(denied.status(), 403);
    assert!(denied.text().unwrap().contains("PERMISSION_DENIED"));
    let call = |model| {
        client
            .post(format!("http://{addr}/v1/chat/completions"))
            .bearer_auth("test-key")
            .body(json!({"model":model, "messages":[]}).to_string())
            .send()
            .unwrap()
    };
    assert_eq!(call("local/first").status(), 403);
    assert!(!host.revoked.load(Ordering::SeqCst));
    let refused = call("review");
    assert_eq!(refused.status(), 403);
    assert!(refused.text().unwrap().contains("revoked"));
    upstream.assert();
}

#[test]
fn a_scoped_key_names_any_of_its_aliases_and_its_fallback_answers_the_rest() {
    use remuda_proxy::{Access, Feedback, Refusal, RouteRequest, Scope, Selection};
    use std::sync::Mutex;

    struct Scoped {
        local: Local,
        fallback: Option<String>,
        asked: Mutex<Vec<String>>,
    }

    impl Backend for Scoped {
        type Provider = Local;
        fn providers(&self) -> Vec<&Local> {
            vec![&self.local]
        }
        fn authorize(&self, presented: &str) -> Option<Access> {
            (presented == "test-key").then(|| Access {
                id: "client".into(),
                scope: Some(Scope {
                    aliases: vec!["opus".into(), "quick".into()],
                    fallback: self.fallback.clone(),
                }),
            })
        }
        fn select(&self, request: RouteRequest<'_>) -> Result<Selection<'_, Local>, Refusal> {
            self.asked.lock().unwrap().push(request.alias.to_owned());
            Ok(Selection {
                provider: &self.local,
                model: format!("{}-model", request.alias),
                login: Login(42),
                account_id: "team".into(),
                name: "work".into(),
                feedback: Box::new(|result| assert!(matches!(result, Feedback::Accepted))),
            })
        }
    }

    let mut server = mockito::Server::new();
    let [quick, opus] = [("quick-model", 1), ("opus-model", 2)].map(|(model, times)| {
        server
            .mock("POST", "/chat")
            .match_body(mockito::Matcher::PartialJson(json!({"model":model})))
            .with_header("content-type", "application/json")
            .with_body(r#"{"id":"answer","choices":[]}"#)
            .expect(times)
            .create()
    });
    let client = reqwest::blocking::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(5))
        .build()
        .unwrap();
    let run = |fallback: Option<&str>, models: &[&str]| {
        let host = Arc::new(Scoped {
            local: Local { url: server.url() },
            fallback: fallback.map(str::to_owned),
            asked: Mutex::default(),
        });
        let control = Control::default();
        control.apply(
            Arc::downgrade(&host),
            Some(Bind {
                port: 0,
                lan: false,
            }),
        );
        let addr = control.status().0.unwrap();
        let statuses: Vec<u16> = models
            .iter()
            .map(|model| {
                client
                    .post(format!("http://{addr}/v1/chat/completions"))
                    .bearer_auth("test-key")
                    .body(json!({"model":model, "messages":[]}).to_string())
                    .send()
                    .unwrap()
                    .status()
                    .as_u16()
            })
            .collect();
        let listed: serde_json::Value = serde_json::from_str(
            &client
                .get(format!("http://{addr}/v1/models"))
                .bearer_auth("test-key")
                .send()
                .unwrap()
                .text()
                .unwrap(),
        )
        .unwrap();
        let listed: Vec<String> = listed["data"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["id"].as_str().unwrap().to_owned())
            .collect();
        (statuses, host.asked.lock().unwrap().clone(), listed)
    };

    let (statuses, asked, listed) = run(None, &["quick", "opus", "claude-haiku-4-5"]);
    assert_eq!(statuses, [200, 200, 403]);
    assert_eq!(asked, ["quick", "opus"]);
    assert_eq!(listed, ["opus", "quick"]);

    let (statuses, asked, _) = run(Some("opus"), &["claude-haiku-4-5"]);
    assert_eq!(statuses, [200]);
    assert_eq!(asked, ["opus"]);
    quick.assert();
    opus.assert();
}

#[test]
fn gemini_routes_by_path_and_keeps_keys_local() {
    let mut server = mockito::Server::new();
    let upstream=server.mock("POST","/chat")
        .match_header("x-goog-api-key",mockito::Matcher::Missing)
        .match_body(mockito::Matcher::PartialJson(json!({"model":"example","stream":true})))
        .with_header("content-type","text/event-stream")
        .with_body(concat!(
            "data: {\"id\":\"abc\",\"choices\":[{\"delta\":{\"content\":\"hello\"},\"finish_reason\":\"length\"}]}\n\n",
            "data: [DONE]\n\n"
        )).expect(4).create();
    let (journal, records) = mpsc::channel();
    let host = Arc::new(Host {
        provider: Local { url: server.url() },
        key: "synthetic",
        journal,
    });
    let control = Control::default();
    control.apply(
        Arc::downgrade(&host),
        Some(Bind {
            port: 0,
            lan: false,
        }),
    );
    let addr = control.status().0.unwrap();
    let client = reqwest::blocking::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(5))
        .build()
        .unwrap();
    let url = format!("http://{addr}/v1/models/local%2Fexample");
    for version in ["v1", "v1beta"] {
        let models = format!("http://{addr}/{version}/models");
        let body = client
            .get(&models)
            .header("x-goog-api-key", "synthetic")
            .send()
            .unwrap()
            .text()
            .unwrap();
        assert_eq!(body, r#"{"models":[]}"#);
        let auth = client
            .get(&models)
            .bearer_auth("synthetic")
            .send()
            .unwrap()
            .text()
            .unwrap();
        if version == "v1" {
            assert!(auth.contains(r#""object":"list""#));
        } else {
            assert_eq!(auth, body);
        }
    }
    let request = |method: &str, key: &str| {
        client
            .post(format!("{url}:{method}"))
            .header("x-goog-api-key", key)
            .body(r#"{"model":"wrong","stream":true,"contents":[{"parts":[{"text":"hello"}]}]}"#)
            .send()
            .unwrap()
    };
    let denied = request("generateContent", "wrong");
    assert_eq!(denied.status(), 401);
    assert!(denied.text().unwrap().contains("UNAUTHENTICATED"));
    assert_eq!(request("embedContent", "synthetic").status(), 404);
    for stream in [false, true] {
        let response = if stream {
            request("streamGenerateContent?alt=sse", "synthetic")
        } else {
            client
                .post(format!("{url}:generateContent?key=synthetic"))
                .body(r#"{"contents":[{"parts":[{"text":"hello"}]}]}"#)
                .send()
                .unwrap()
        };
        assert_eq!(response.status(), 200);
        assert_eq!(
            response.headers()["content-type"],
            if stream {
                "text/event-stream"
            } else {
                "application/json"
            }
        );
        let text = response.text().unwrap();
        assert!(
            text.contains("hello") && text.contains("MAX_TOKENS"),
            "{text}"
        );
        let record = records.recv_timeout(Duration::from_secs(3)).unwrap();
        assert_eq!(record.format, "gemini");
        assert_eq!(record.stream, stream);
        assert_eq!(record.message_id.as_deref(), Some("abc"));
    }
    for suffix in ["", "?alt=json"] {
        let response = request(&format!("streamGenerateContent{suffix}"), "synthetic");
        assert_eq!(response.headers()["content-type"], "application/json");
        let frames: Vec<serde_json::Value> =
            serde_json::from_str(&response.text().unwrap()).unwrap();
        assert_eq!(
            frames[0]["candidates"][0]["content"]["parts"][0]["text"],
            "hello"
        );
        assert_eq!(
            frames.last().unwrap()["candidates"][0]["finishReason"],
            "MAX_TOKENS"
        );
    }
    upstream.assert();
    assert_eq!(request("countTokens", "synthetic").status(), 501);
}
