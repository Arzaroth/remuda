//! What a host is told about the attempts of one client request.
use std::sync::{Arc, Barrier, mpsc};
use std::time::Duration;

use inferfolio::usage::requests::{Outcome, Request};
use remuda_proxy::{
    Access, Attempt, Backend, Bind, Control, Feedback, Format, Provider, Refusal, RouteRequest,
    Scope, Selection, Upstream,
};
use serde_json::json;

struct Local {
    url: String,
}

impl Provider for Local {
    type Login = ();
    fn id(&self) -> &'static str {
        "local"
    }
    fn name(&self) -> &'static str {
        "Local"
    }
    fn live(&self) -> anyhow::Result<Option<()>> {
        Ok(Some(()))
    }
    fn formats(&self, _: &str) -> Vec<Format> {
        vec![Format::Chat]
    }
    fn upstream(&self, (): &(), _: Format, model: &str) -> Option<Upstream> {
        Some(Upstream {
            url: format!("{}/{model}", self.url),
            headers: Vec::new(),
        })
    }
}

/// Tries its targets in order, for a key named after nothing secret.
struct Host {
    provider: Local,
    targets: Vec<&'static str>,
    scoped: bool,
    told: mpsc::Sender<(Attempt, Request)>,
    feedback: mpsc::Sender<Feedback>,
}

impl Backend for Host {
    type Provider = Local;
    fn providers(&self) -> Vec<&Local> {
        vec![&self.provider]
    }
    fn authorize(&self, presented: &str) -> Option<Access> {
        (presented == "secret").then(|| Access {
            id: "client".into(),
            scope: self.scoped.then(|| Scope {
                aliases: vec!["review".into()],
                fallback: None,
            }),
        })
    }
    fn select(&self, request: RouteRequest<'_>) -> Result<Selection<'_, Local>, Refusal> {
        let model = self.targets.get(request.attempted.len()).ok_or(Refusal {
            status: 503,
            message: "nothing left".into(),
            retry_after_secs: None,
        })?;
        Ok(Selection {
            provider: &self.provider,
            model: (*model).into(),
            login: (),
            account_id: format!("account-{model}"),
            name: format!("login-{model}"),
            feedback: Box::new(|result| {
                let _ = self.feedback.send(result);
            }),
        })
    }
    fn journal(&self, attempt: Attempt, entry: inferfolio::usage::requests::Entry) {
        assert_eq!(
            entry.attribution.and_then(|a| a.alias).as_deref(),
            self.scoped.then_some("review")
        );
        self.attempted(attempt, entry.request);
    }
    fn attempted(&self, attempt: Attempt, request: Request) {
        self.told.send((attempt, request)).unwrap();
    }
}

struct Running {
    url: String,
    told: mpsc::Receiver<(Attempt, Request)>,
    feedback: mpsc::Receiver<Feedback>,
    _host: Arc<Host>,
    _control: Control,
}

fn run(server: &mockito::Server, targets: &[&'static str], scoped: bool) -> Running {
    let (told, heard) = mpsc::channel();
    let (feedback, reports) = mpsc::channel();
    let host = Arc::new(Host {
        provider: Local { url: server.url() },
        targets: targets.to_vec(),
        scoped,
        told,
        feedback,
    });
    let control = Control::default();
    control.apply(
        Arc::downgrade(&host),
        Some(Bind {
            port: 0,
            lan: false,
        }),
    );
    Running {
        url: format!("http://{}/v1/chat/completions", control.status().0.unwrap()),
        told: heard,
        feedback: reports,
        _host: host,
        _control: control,
    }
}

fn ask(url: &str, model: &str) -> u16 {
    reqwest::blocking::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(5))
        .build()
        .unwrap()
        .post(url)
        .bearer_auth("secret")
        .body(json!({"model": model, "messages": []}).to_string())
        .send()
        .unwrap()
        .status()
        .as_u16()
}

fn answers(server: &mut mockito::Server, model: &str, status: usize) -> mockito::Mock {
    server
        .mock("POST", format!("/{model}").as_str())
        .with_status(status)
        .with_header("content-type", "application/json")
        .with_body(r#"{"id":"answer","choices":[]}"#)
        .create()
}

fn hear(r: &Running) -> (Attempt, Request) {
    r.told.recv_timeout(Duration::from_secs(5)).unwrap()
}

#[test]
fn the_attempts_of_one_request_share_a_number_and_say_which_was_the_last() {
    let mut server = mockito::Server::new();
    let _mocks = [
        answers(&mut server, "first", 429),
        answers(&mut server, "second", 503),
        answers(&mut server, "third", 200),
    ];
    let r = run(&server, &["first", "second", "third"], true);
    assert_eq!(ask(&r.url, "review"), 200);
    let told = [hear(&r), hear(&r), hear(&r)];
    assert_eq!(
        told.each_ref()
            .map(|(a, q)| (a.moved_on, q.name.as_deref(), q.outcome)),
        [
            (true, Some("login-first"), Outcome::Failed),
            (true, Some("login-second"), Outcome::Failed),
            (false, Some("login-third"), Outcome::Ok),
        ]
    );
    assert!(told.iter().all(|(a, _)| a.call == told[0].0.call));
    let alone: Duration = told.iter().map(|(a, _)| a.took).sum();
    assert!(alone.as_millis() <= u128::from(told[2].1.latency_ms) + 3);
    assert!(r.told.try_recv().is_err());

    assert_eq!(ask(&r.url, "review"), 200);
    assert_ne!(hear(&r).0.call, told[0].0.call);
}

#[test]
fn a_refusal_with_no_target_left_is_the_last_attempt() {
    let mut server = mockito::Server::new();
    let _mock = answers(&mut server, "only", 429);
    let r = run(&server, &["only"], true);
    assert_eq!(ask(&r.url, "review"), 429);
    let (attempt, request) = hear(&r);
    assert!(!attempt.moved_on);
    assert_eq!(request.status, 429);

    let r = run(&server, &["only", "only"], true);
    assert_eq!(
        ask(&r.url, "review"),
        429,
        "the same target is not tried twice"
    );
    assert!(!hear(&r).0.moved_on);
    assert!(r.told.try_recv().is_err());
}

#[test]
fn requests_that_arrive_together_stay_apart() {
    let mut server = mockito::Server::new();
    let _mock = answers(&mut server, "model", 200);
    let r = run(&server, &[], false);
    let gate = Barrier::new(8);
    std::thread::scope(|s| {
        for _ in 0..8 {
            s.spawn(|| {
                gate.wait();
                assert_eq!(ask(&r.url, "local/model"), 200);
            });
        }
    });
    let mut calls: Vec<u64> = (0..8).map(|_| hear(&r).0.call).collect();
    calls.sort_unstable();
    calls.dedup();
    assert_eq!(calls.len(), 8);
}

#[test]
fn gemini_stream_errors_fail_accounting_without_accepting_the_route() {
    let mut server = mockito::Server::new();
    let r = run(&server, &["first"], true);
    let root = r.url.strip_suffix("/v1/chat/completions").unwrap();
    let client = reqwest::blocking::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(5))
        .build()
        .unwrap();
    for args in ["{}", "[]"] {
        let frame = json!({"id":"answer","choices":[{"delta":{"tool_calls":[{"index":0,"id":"a","function":{"name":"f","arguments":args}}]},"finish_reason":"tool_calls"}]});
        let upstream = server
            .mock("POST", "/first")
            .with_header("content-type", "text/event-stream")
            .with_body(format!("data: {frame}\n\ndata: [DONE]\n\n"))
            .expect(2)
            .create();
        for alt in ["sse", "json"] {
            let response = client
                .post(format!(
                    "{root}/v1beta/models/review:streamGenerateContent?alt={alt}"
                ))
                .bearer_auth("secret")
                .body(json!({"contents":[{"parts":[{"text":"test"}]}]}).to_string())
                .send()
                .unwrap();
            assert_eq!(response.status(), 200);
            let text = response.text().unwrap();
            let (_, record) = hear(&r);
            let accepted = matches!(r.feedback.try_recv(), Ok(Feedback::Accepted));
            if args == "[]" {
                assert!(text.contains("error") && !text.contains("functionCall"));
                assert_eq!((record.outcome, accepted), (Outcome::Failed, false));
            } else {
                assert!(text.contains("functionCall"));
                assert_eq!((record.outcome, accepted), (Outcome::Ok, true));
            }
        }
        upstream.assert();
        upstream.remove();
    }
}
