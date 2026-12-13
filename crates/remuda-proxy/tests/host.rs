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
