use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::Arc;
use std::time::{Duration, Instant};

use inferfolio::usage::requests;
use serde_json::{Value, json};

use crate::ops::testing::*;
use crate::proxy::{self, Backend};
use crate::serve::App;
use crate::serve::tests::{app, call};

fn traffic(app: &App, after: u64) -> Value {
    let (status, answer) = call(app, "POST", "/api/proxy/traffic", json!({"after": after}));
    assert_eq!(status, 200, "{answer}");
    answer
}

/// Two logins behind one alias of two models, a key for it, and the proxy up.
fn routed(e: &Env, server: &str) -> (Arc<App>, String, String) {
    e.stored("team", "company", HOUR);
    e.stored("spare", "personal", HOUR);
    let app = Arc::new(app(e, server));
    let (_, state) = call(&app, "GET", "/api/routing", Value::Null);
    let accounts: Vec<&Value> = state["accounts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| &a["id"])
        .collect();
    let rules = json!({
        "groups": [], "projects": [], "unmatched": "deny",
        "policies": [{
            "name": "all", "accounts": accounts, "groups": [],
            "useAuto": false, "requireQuota": false,
        }],
        "aliases": [{"name": "fast", "policy": "all", "models": ["claude/first", "claude/second"]}],
    });
    let (status, saved) = call(
        &app,
        "POST",
        "/api/routing",
        json!({"routing": rules, "version": ""}),
    );
    assert_eq!(status, 200, "{saved}");
    let key = app
        .proxy_file()
        .add_key(
            "laptop",
            Some(proxy::settings::Scope {
                aliases: vec!["fast".into()],
                fallback: None,
                policy: "all".into(),
            }),
        )
        .unwrap();
    app.proxy_file()
        .edit(|s| {
            s.port = 0;
            s.enabled = true;
            Ok(())
        })
        .unwrap();
    app.start();
    let url = format!("http://{}/v1/messages", app.proxy.status().0.unwrap());
    (app, url, key.key)
}

fn ask(url: &str, key: &str) -> u16 {
    reqwest::blocking::Client::builder()
        .no_proxy()
        .build()
        .unwrap()
        .post(url)
        .header("x-api-key", key)
        .json(&json!({"model": "fast", "messages": [{"role": "user", "content": "private words"}]}))
        .send()
        .unwrap()
        .status()
        .as_u16()
}

fn mocks(server: &mut mockito::Server) -> Vec<mockito::Mock> {
    let mut mocks: Vec<_> = [("team", "company"), ("spare", "personal")]
        .map(|(login, account)| {
            server
                .mock("GET", "/api/oauth/profile")
                .match_header("authorization", format!("Bearer a-{login}").as_str())
                .with_body(profile_body(account))
                .create()
        })
        .into();
    for (model, status) in [("first", 429), ("second", 200)] {
        mocks.push(
            server
                .mock("POST", "/v1/messages")
                .match_query(mockito::Matcher::Any)
                .match_body(mockito::Matcher::PartialJson(json!({"model": model})))
                .with_status(status)
                .with_header("retry-after", "300")
                .with_header("content-type", "application/json")
                .with_body(r#"{"id":"msg","content":[],"private":"provider details"}"#)
                .create(),
        );
    }
    mocks
}

/// The client hears its answer a moment before the attempt is noted.
fn told(app: &App, tries: usize) -> Value {
    let until = Instant::now() + Duration::from_secs(5);
    loop {
        let answer = traffic(app, 0);
        if answer["tries"].as_array().unwrap().len() >= tries || Instant::now() > until {
            return answer;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_refused_attempt_and_the_next_are_told_as_one_request_with_the_rest_it_earned() {
    let mut server = mockito::Server::new();
    let _mocks = mocks(&mut server);
    let e = env(&server.url());
    let (app, url, key) = routed(&e, &server.url());
    assert_eq!(traffic(&app, 0)["tries"], json!([]));
    assert_eq!(traffic(&app, 0)["rests"], json!([]));

    assert_eq!(ask(&url, &key), 200);
    let answer = told(&app, 2);
    let tries = answer["tries"].as_array().unwrap();
    assert_eq!(tries.len(), 2);
    let (refused, answered) = (&tries[0], &tries[1]);
    assert_eq!(refused["call"], answered["call"]);
    assert_eq!(
        (
            &refused["model"],
            &refused["outcome"],
            &refused["movedOn"],
            &refused["key"]
        ),
        (
            &json!("first"),
            &json!("refused"),
            &json!(true),
            &json!("laptop")
        )
    );
    assert_eq!(
        (
            &answered["model"],
            &answered["outcome"],
            &answered["movedOn"]
        ),
        (&json!("second"), &json!("ok"), &json!(false))
    );

    let rests = answer["rests"].as_array().unwrap();
    assert_eq!(rests.len(), 1);
    assert_eq!(rests[0]["model"], "first");
    assert_eq!(rests[0]["login"], refused["login"]);
    assert_eq!(rests[0]["account"], refused["account"]);
    let left = rests[0]["ms"].as_u64().unwrap();
    assert!((290_000..=300_000).contains(&left), "{left}");

    assert_eq!(traffic(&app, 1)["tries"].as_array().unwrap().len(), 1);
    assert_eq!(traffic(&app, 2)["tries"], json!([]));

    let id = app.proxy_file().read().unwrap().keys[0].id.clone();
    app.proxy_file()
        .edit(|s| {
            s.keys.clear();
            Ok(())
        })
        .unwrap();
    let unnamed = traffic(&app, 0);
    assert_eq!(unnamed["tries"][0]["key"], Value::Null);
    assert!(!unnamed.to_string().contains(&id));
}

#[test]
fn a_page_is_told_these_fields_and_no_secret() {
    let mut server = mockito::Server::new();
    let _mocks = mocks(&mut server);
    let e = env(&server.url());
    let (app, url, key) = routed(&e, &server.url());
    assert_eq!(ask(&url, &key), 200);
    let answer = told(&app, 2);
    let names = |v: &Value| v.as_object().unwrap().keys().cloned().collect::<Vec<_>>();
    assert_eq!(names(&answer), ["since", "now", "tries", "rests"]);
    assert_eq!(
        names(&answer["tries"][0]),
        [
            "n", "call", "key", "provider", "model", "account", "login", "outcome", "movedOn",
            "at", "ms"
        ]
    );
    assert_eq!(
        names(&answer["rests"][0]),
        ["provider", "model", "account", "login", "ms"]
    );
    let text = answer.to_string();
    let id = &app.proxy_file().read().unwrap().keys[0].id;
    let mut secrets = vec![
        key,
        id.clone(),
        "private words".into(),
        "provider details".into(),
    ];
    for login in e.store.list("claude").unwrap() {
        let oauth = &login.creds["claudeAiOauth"];
        secrets.push(oauth["accessToken"].as_str().unwrap().into());
        secrets.push(oauth["refreshToken"].as_str().unwrap().into());
    }
    for secret in secrets {
        assert!(!secret.is_empty() && !text.contains(&secret), "{secret}");
    }
}

#[test]
fn the_log_keeps_its_lines_and_still_reads_the_old_ones() {
    let mut server = mockito::Server::new();
    let _mocks = mocks(&mut server);
    let e = env(&server.url());
    let log = e.store.root().join(".proxy-requests.jsonl");
    let old = r#"{"at":1,"provider":"claude","model":"older","format":"messages","stream":false,"outcome":"ok","status":200,"latencyMs":5}"#;
    std::fs::create_dir_all(e.store.root()).unwrap();
    std::fs::write(&log, format!("{old}\n")).unwrap();
    let (app, url, key) = routed(&e, &server.url());
    assert_eq!(ask(&url, &key), 200);
    told(&app, 2);
    let until = Instant::now() + Duration::from_secs(5);
    let mut read = requests::read(e.store.root()).unwrap();
    while read.len() < 3 && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(5));
        read = requests::read(e.store.root()).unwrap();
    }
    let models: Vec<&str> = read.iter().map(|r| r.model.as_str()).collect();
    assert_eq!(models, ["older", "first", "second"]);
    let text = std::fs::read_to_string(&log).unwrap();
    assert!(!text.contains("\"call\"") && !text.contains("movedOn"));
}

#[test]
fn an_attempt_wakes_the_page_even_when_its_log_cannot_be_written() {
    let mut server = mockito::Server::new();
    let _mocks = mocks(&mut server);
    let e = env(&server.url());
    std::fs::create_dir_all(e.store.root().join(".proxy-requests.jsonl")).unwrap();
    let app = app(&e, &server.url());
    let before = app.fingerprint();
    let request = serde_json::from_value(json!({
        "at": 1, "provider": "claude", "model": "first", "format": "messages",
        "stream": false, "outcome": "ok", "status": 200, "latencyMs": 5,
    }))
    .unwrap();
    app.attempted(
        proxy::Attempt {
            call: 1,
            moved_on: false,
            took: Duration::from_millis(5),
        },
        request,
    );
    assert!(
        requests::read(e.store.root())
            .unwrap_or_default()
            .is_empty()
    );
    assert_ne!(app.fingerprint(), before);
}

fn listening(app: &Arc<App>) -> u16 {
    let (listener, port) = crate::http::bind(0).unwrap();
    let app = Arc::clone(app);
    std::thread::spawn(move || crate::http::serve(app, listener, crate::http::Limits::default()));
    port
}

fn send(port: u16, headers: &str) -> TcpStream {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.write_all(
        format!("POST /api/proxy/traffic HTTP/1.1\r\n{headers}Content-Length: 2\r\n\r\n{{}}")
            .as_bytes(),
    )
    .unwrap();
    s
}

#[test]
fn the_same_guards_apply_as_everywhere_else() {
    let e = env(&OFFLINE);
    let port = listening(&Arc::new(app(&e, &OFFLINE)));
    let status = |headers: &str| {
        let mut answer = String::new();
        send(port, headers).read_to_string(&mut answer).unwrap();
        answer.split(' ').nth(1).unwrap().to_owned()
    };
    let host = "Host: 127.0.0.1:7429\r\n";
    let token = "X-Remuda-Token: t0ken\r\n";
    assert_eq!(status(&format!("{host}{token}")), "200");
    assert_eq!(status(host), "401");
    assert_eq!(status(&format!("{host}X-Remuda-Token: other\r\n")), "401");
    assert_eq!(status(&format!("Host: evil.example\r\n{token}")), "403");
    assert_eq!(
        status(&format!("{host}{token}Origin: http://evil.example\r\n")),
        "403"
    );
}

#[test]
fn a_page_that_stops_reading_does_not_hold_the_proxy_up() {
    let e = env(&OFFLINE);
    let app = Arc::new(app(&e, &OFFLINE));
    let attempt = |call| proxy::Attempt {
        call,
        moved_on: false,
        took: Duration::ZERO,
    };
    let request: requests::Request = serde_json::from_value(json!({
        "at": 1, "provider": "claude", "model": "m".repeat(200), "format": "messages",
        "stream": false, "outcome": "ok", "status": 200, "latencyMs": 5,
    }))
    .unwrap();
    for call in 0..proxy::traffic::KEPT as u64 {
        app.traffic.note(attempt(call), &request);
    }
    let port = listening(&app);
    let stalled: Vec<TcpStream> = (0..8)
        .map(|_| send(port, "Host: 127.0.0.1:7429\r\nX-Remuda-Token: t0ken\r\n"))
        .collect();
    std::thread::sleep(Duration::from_millis(100));
    let began = Instant::now();
    let backend: &dyn Backend<Provider = dyn proxy::Inference> = &*app;
    for call in 0..50 {
        backend.attempted(attempt(1000 + call), request.clone());
    }
    assert!(began.elapsed() < Duration::from_secs(1));
    assert_eq!(app.traffic.after(0).len(), proxy::traffic::KEPT);
    drop(stalled);
}
