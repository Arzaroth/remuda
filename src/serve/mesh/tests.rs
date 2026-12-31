use super::*;
use crate::{
    ops::testing::*,
    proxy::settings,
    serve::tests::{app, call},
};
use reqwest::blocking::{Client, Response};
use std::io::Read;
use std::sync::Arc;

struct Node {
    app: Arc<App>,
    env: Env,
    url: String,
    key: settings::Key,
}

impl Node {
    fn new(base: &str, login: bool) -> Self {
        let e = env(base);
        if login {
            e.stored("team", "company", HOUR);
            e.sign_in(oauth("a-team", "r-team", HOUR), account("company"));
        }
        let app = Arc::new(app(&e, base));
        let key = app.proxy_file().add_key("machine", None).unwrap();
        app.proxy_file()
            .edit(|s| {
                s.enabled = true;
                s.port = 0;
                Ok(())
            })
            .unwrap();
        app.start();
        let url = format!("http://{}", app.proxy.status().0.unwrap());
        Self {
            app,
            env: e,
            url,
            key,
        }
    }
    fn save(&self, mut value: Value) -> Value {
        value["version"] = json!(self.app.mesh_settings().unwrap().version);
        let (status, response) = call(&self.app, "POST", "/api/mesh", value);
        assert_eq!(status, 200, "{response}");
        response
    }
    fn permit(&self, share: bool) {
        self.save(json!({"action":"permission","id":self.key.id,"allow":true,"share":share}));
    }
    fn pair(&self, name: &str, other: &Self) -> Value {
        self.save(json!({"action":"pair","name":name,"url":other.url,"key":other.key.key}))
    }
    fn request(&self) -> Response {
        client()
            .post(format!("{}/v1/messages", self.url))
            .header("x-api-key", &self.key.key)
            .header("session-id", "alpha")
            .json(&json!({"model":"claude-example","messages":[],"stream":true}))
            .send()
            .unwrap()
    }
    fn route(&self, order: &[&str], connection: bool, quota: bool, unavailable: bool) {
        self.save(json!({"action":"route","order":order,"fallback":{"connection":connection,"quota":quota,"unavailable":unavailable}}));
    }
}
fn client() -> Client {
    Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(8))
        .build()
        .unwrap()
}

#[test]
fn the_first_event_arrives_before_the_provider_finishes_and_a_peer_never_relays() {
    let mut server = mockito::Server::new();
    let gateway = Node::new(&OFFLINE, false);
    let peer = Node::new(&server.url(), true);
    peer.permit(true);
    gateway.permit(false);
    peer.pair("laptop", &gateway);
    let state = gateway.pair("server", &peer);
    let info = &state["peers"][0]["capabilities"];
    assert_eq!(info["route"], json!(["laptop", "local"]));
    assert_eq!(info["providers"], json!(["claude"]));
    assert!(!state.to_string().contains(&peer.key.key));
    assert!(!info.to_string().contains("company"));
    assert_eq!(state["order"], json!(["server", "local"]));
    let list = client()
        .get(format!("{}/v1/models", gateway.url))
        .bearer_auth(&gateway.key.key)
        .send()
        .unwrap()
        .json::<Value>()
        .unwrap();
    assert!(
        list["data"][0]["id"]
            .as_str()
            .unwrap()
            .starts_with("claude")
    );
    let (release, hold) = std::sync::mpsc::channel();
    let hold = Mutex::new(hold);
    const FIRST: &[u8] = b"event: ping\ndata: {\"type\":\"ping\"}\n\n";
    const LAST: &str = "event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n";
    let upstream = server
        .mock("POST", "/v1/messages")
        .match_query(mockito::Matcher::Any)
        .match_header("authorization", "Bearer a-team")
        .match_header("session-id", "alpha")
        .match_header("x-api-key", mockito::Matcher::Missing)
        .with_header("content-type", "text/event-stream")
        .with_header("x-request-id", "one")
        .with_chunked_body(move |out| {
            out.write_all(FIRST)?;
            out.flush()?;
            hold.lock()
                .unwrap()
                .recv_timeout(Duration::from_secs(5))
                .unwrap();
            out.write_all(LAST.as_bytes())
        })
        .expect(1)
        .create();
    let mut reply = gateway.request();
    assert_eq!(reply.status(), 200);
    assert_eq!(reply.headers()["x-request-id"], "one");
    let mut first = vec![0; FIRST.len()];
    reply.read_exact(&mut first).unwrap();
    assert_eq!(first, FIRST);
    release.send(()).unwrap();
    let mut rest = String::new();
    reply.read_to_string(&mut rest).unwrap();
    assert_eq!(rest, LAST);
    upstream.assert();
    assert_eq!(gateway.save(json!({}))["log"][0]["destination"], "server");
    assert_eq!(peer.save(json!({}))["log"], json!([]));
}

#[test]
fn refusal_requires_opt_in_and_explicit_preflight_evidence() {
    let mut remote = mockito::Server::new();
    let mut home = mockito::Server::new();
    let gateway = Node::new(&home.url(), true);
    let peer = Node::new(&remote.url(), true);
    peer.permit(false);
    let state = gateway.pair("server", &peer);
    assert!(state["peers"][0]["capabilities"]["route"].is_null());
    let local = home
        .mock("POST", "/v1/messages")
        .match_query(mockito::Matcher::Any)
        .with_body("local")
        .expect(2)
        .create();
    let provider = remote
        .mock("POST", "/v1/messages")
        .match_query(mockito::Matcher::Any)
        .with_status(503)
        .with_header("x-remuda-declined", "unavailable")
        .with_body("no")
        .expect(1)
        .create();
    gateway.route(&["server", "local"], true, true, true);
    let r = gateway.request();
    assert_eq!(r.status(), 503);
    assert_eq!(r.text().unwrap(), "no");
    provider.assert();
    fsx::write_json(&peer.app.places.snapshot,&json!({
        "meta":{"updatedAtMs":fsx::now_ms()},
        "payloads":[{"provider":"claude","credential":"team","usage":{"primary":{"usedPercent":100}}}]
    })).unwrap();
    assert_eq!(gateway.request().text().unwrap(), "local");
    std::fs::remove_file(peer.env.tmp.path().join(".credentials.json")).unwrap();
    gateway.route(&["server", "local"], true, false, false);
    assert_eq!(gateway.request().status(), 503);
    gateway.route(&["server", "local"], true, false, true);
    assert_eq!(gateway.request().text().unwrap(), "local");
    local.assert();
    peer.save(json!({"action":"permission","id":peer.key.id,"allow":false}));
    assert_eq!(gateway.request().status(), 403);
    peer.app.proxy_file().remove_key(&peer.key.id).unwrap();
    assert_eq!(gateway.request().status(), 401);
}

#[test]
fn unreachable_peer_falls_back_only_on_connection_failure() {
    let mut home = mockito::Server::new();
    let gateway = Node::new(&home.url(), true);
    let peer = Node::new(&OFFLINE, true);
    peer.permit(false);
    gateway.pair("server", &peer);
    gateway.route(&["server", "local"], false, false, false);
    drop(peer);
    assert_eq!(gateway.request().status(), 502);
    let local = home
        .mock("POST", "/v1/messages")
        .match_query(mockito::Matcher::Any)
        .with_body("local")
        .expect(2)
        .create();
    gateway.route(&["server", "local"], true, false, false);
    assert_eq!(gateway.request().text().unwrap(), "local");
    assert_eq!(gateway.request().text().unwrap(), "local");
    local.assert();
    gateway.route(&["server"], true, false, false);
    assert_eq!(gateway.request().status(), 502);
}

#[test]
fn capabilities_are_scoped_and_settings_are_private_and_versioned() {
    use std::os::unix::fs::PermissionsExt;
    let gateway = Node::new(&OFFLINE, false);
    let peer = Node::new(&OFFLINE, true);
    let key = peer
        .app
        .proxy_file()
        .add_key(
            "limited",
            Some(settings::Scope {
                policy: "internal".into(),
                aliases: vec!["build".into()],
                fallback: None,
            }),
        )
        .unwrap();
    let url = format!("{}/mesh/v1/capabilities", peer.url);
    let get = || client().get(&url).bearer_auth(&key.key).send().unwrap();
    assert_eq!(get().status(), 403);
    peer.save(json!({"action":"permission","allow":true,"id":key.id}));
    let info = get().json::<Value>().unwrap();
    assert_eq!(info["aliases"], json!(["build"]));
    assert_eq!(info["providers"], json!([]));
    assert_eq!(info["models"], json!([]));
    let state = gateway.save(json!({"action":"pair","url":peer.url,"name":"remote","key":key.key}));
    assert_eq!(
        std::fs::metadata(gateway.env.store.root().join(".mesh.json"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
    let bad = |request: Value| assert!(gateway.app.mesh_api(&request).is_err());
    bad(json!({"action":"remove","version":"","name":"remote"}));
    for order in [json!([]), json!(["local", "local"]), json!(["unknown"])] {
        bad(
            json!({"action":"route","order":order,"version":state["version"],"fallback":state["fallback"]}),
        );
    }
    bad(
        json!({"action":"pair","name":"unsafe","url":"http://192.0.2.1","key":key.key,"version":state["version"]}),
    );
    gateway.app.probe_mesh();
    let report = gateway
        .app
        .mesh
        .report(&gateway.app.mesh_settings().unwrap().peers["remote"])
        .unwrap();
    assert!(report.accepts("build"));
    assert!(!report.accepts("claude-x"));
    let mut ids = vec![("local".into(), "build".into())];
    gateway.app.models(&mut ids);
    assert_eq!(ids, [("local".into(), "build".into())]);
    assert_eq!(
        gateway.save(json!({"action":"remove","name":"remote"}))["order"],
        json!(["local"])
    );
}

#[test]
fn replacing_a_key_or_enabling_sign_in_cannot_inherit_a_mesh_grant() {
    let peer = Node::new(&OFFLINE, true);
    peer.permit(true);
    let status = |key: &str| {
        client()
            .get(format!("{}/mesh/v1/capabilities", peer.url))
            .bearer_auth(key)
            .send()
            .unwrap()
            .status()
            .as_u16()
    };
    assert_eq!(status(&peer.key.key), 200);
    let enable = json!({"id":peer.key.id,"allow":true});
    assert_eq!(
        call(&peer.app, "POST", "/api/proxy/keys/relogin", enable.clone()).0,
        400
    );
    peer.app
        .proxy_file()
        .edit(|s| {
            s.keys[0].key = "rmd-new".into();
            Ok(())
        })
        .unwrap();
    assert_eq!(status("rmd-new"), 403);
    assert_eq!(
        call(&peer.app, "POST", "/api/proxy/keys/relogin", enable).0,
        200
    );
    assert!(peer.app.mesh_api(&json!({"action":"permission","id":peer.key.id,"allow":true,"version":peer.app.mesh_settings().unwrap().version})).is_err());
}

#[test]
fn a_pending_grant_cannot_survive_a_concurrent_sign_in_change() {
    let peer = Node::new(&OFFLINE, false);
    let id = &peer.key.id;
    let mut pending = peer.app.mesh_settings().unwrap();
    pending.incoming.insert(
        id.clone(),
        Grant {
            registration: registration(&peer.key),
            share: true,
        },
    );
    let relogin = |allow: bool| {
        assert_eq!(
            call(
                &peer.app,
                "POST",
                "/api/proxy/keys/relogin",
                json!({"id":id,"allow":allow})
            )
            .0,
            200
        );
    };
    relogin(true);
    assert!(peer.app.save_mesh(&mut pending, Some(id)).is_err());
    relogin(false);
    assert_eq!(peer.app.peer_permission(id).unwrap(), None);
}

#[test]
fn a_truncated_reply_or_canceled_client_cannot_replay_locally() {
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;
    let mut home = mockito::Server::new();
    let local = home
        .mock("POST", "/v1/messages")
        .match_query(mockito::Matcher::Any)
        .expect(0)
        .create();
    let gateway = Node::new(&home.url(), true);
    let wire = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}", wire.local_addr().unwrap());
    let accept = move || {
        let (mut stream, _) = wire.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        stream
            .set_write_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut reader = BufReader::new(&mut stream);
        let mut len = 0;
        for line in reader.by_ref().lines() {
            let line = line.unwrap();
            if line.is_empty() {
                break;
            }
            if let Some(value) = line.to_lowercase().strip_prefix("content-length: ") {
                len = value.parse().unwrap()
            }
        }
        reader.read_exact(&mut vec![0; len]).unwrap();
        stream
    };
    let (release, wait) = std::sync::mpsc::channel();
    let mock = std::thread::spawn(move || {
        let c=json!({"protocol":1,"version":"test","providers":["claude"],"models":[],"aliases":[],"fallback":false,"formats":["messages","responses","chat","gemini"],"streaming":true}).to_string();
        write!(
            accept(),
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{c}",
            c.len()
        )
        .unwrap();
        drop(accept());
        let mut silent = accept();
        assert_eq!(silent.read(&mut [0]).unwrap(), 0);
        let mut idle = accept();
        write!(
            idle,
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\ndata: start\n\n"
        )
        .unwrap();
        assert_eq!(idle.read(&mut [0]).unwrap(), 0);
        let mut active = accept();
        write!(
            active,
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n"
        )
        .unwrap();
        for _ in 0..5 {
            std::thread::sleep(Duration::from_millis(500));
            active.write_all(b"data: alive\n\n").unwrap();
        }
        drop(active);
        write!(accept(),"HTTP/1.1 200 OK\r\nContent-Length: 100\r\nContent-Type: text/event-stream\r\n\r\ndata: partial\n\n").unwrap();
        let mut stream = accept();
        write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\ndata: first\n\n"
        )
        .unwrap();
        wait.recv_timeout(Duration::from_secs(5)).unwrap();
        for _ in 0..1024 {
            if let Err(e) = stream.write_all(&[b'x'; 16384]) {
                assert!(matches!(
                    e.kind(),
                    std::io::ErrorKind::BrokenPipe | std::io::ErrorKind::ConnectionReset
                ));
                return;
            }
        }
        panic!("client cancellation did not close the peer stream");
    });
    gateway.save(json!({"action":"pair","url":origin,"key":"rmd-test","name":"remote"}));
    gateway.route(&["remote", "local"], true, true, true);
    assert_eq!(gateway.request().status(), 502);
    assert_eq!(gateway.request().status(), 502);
    assert_eq!(gateway.request().text().unwrap(), "data: start\n\n");
    assert_eq!(
        gateway.save(json!({}))["log"][0]["outcome"],
        "Interrupted. No replay."
    );
    assert_eq!(
        gateway.request().text().unwrap(),
        "data: alive\n\n".repeat(5)
    );
    let mut partial = gateway.request();
    let mut text = String::new();
    assert!(partial.read_to_string(&mut text).is_err());
    assert_eq!(text, "data: partial\n\n");
    let mut reply = gateway.request();
    reply.read_exact(&mut [0; 13]).unwrap();
    drop(reply);
    release.send(()).unwrap();
    mock.join().unwrap();
    local.assert();
}

#[test]
fn capability_filtering_skips_empty_peers_and_scoped_clients_stay_local() {
    let mut home = mockito::Server::new();
    let gateway = Node::new(&home.url(), true);
    let peer = Node::new(&OFFLINE, false);
    peer.permit(false);
    gateway.pair("remote", &peer);
    let answer = home
        .mock("POST", "/v1/messages")
        .match_query(mockito::Matcher::Any)
        .with_body("local")
        .create();
    assert_eq!(gateway.request().text().unwrap(), "local");
    answer.assert();
    let state = gateway.save(json!({}));
    assert_eq!(state["log"][1]["outcome"], "No matching capability");
    gateway.route(&["remote"], true, true, true);
    assert_eq!(gateway.request().status(), 503);
    let limited = gateway
        .app
        .proxy_file()
        .add_key(
            "limited",
            Some(settings::Scope {
                policy: "build".into(),
                aliases: vec!["ci".into()],
                fallback: None,
            }),
        )
        .unwrap();
    let result = client()
        .post(format!("{}/v1/messages", gateway.url))
        .bearer_auth(&limited.key)
        .json(&json!({"model":"claude-example","messages":[]}))
        .send()
        .unwrap();
    assert_eq!(result.status(), 403);
    let report = gateway.app.mesh_settings().unwrap().peers["remote"].clone();
    gateway
        .app
        .mesh
        .samples
        .lock()
        .unwrap()
        .get_mut(&report.registration)
        .unwrap()
        .at = Instant::now() - Duration::from_secs(61);
    assert!(gateway.app.mesh.report(&report).is_none());
    peer.env
        .sign_in(oauth("a-team", "r-team", HOUR), account("company"));
    gateway.app.probe_mesh();
    assert!(
        gateway
            .app
            .mesh
            .report(&report)
            .unwrap()
            .accepts("claude-future")
    );
}

#[test]
fn pinned_peer_counts_gemini_tokens_and_rotation_fails_closed() {
    let mut server = mockito::Server::new();
    let peer = Node::new(&server.url(), true);
    peer.permit(false);
    let gateway = Node::new(&OFFLINE, false);
    let url = peer.url.replace("http:", "https:");
    let create = |replace: bool| {
        let cert = peer.app.proxy_state(true)["certificate"].clone();
        let change = json!({"action":"generate","registration":cert["registration"],"replace":replace,"url":url});
        assert_eq!(call(&peer.app, "POST", "/api/proxy/https", change).0, 200);
        peer.app.proxy_state(true)["certificate"]["fingerprint"].clone()
    };
    let pin = create(false);
    let pair = json!({"action":"pair","url":url,"name":"server","key":peer.key.key,"pin":pin});
    let state = gateway.save(pair.clone());
    assert_eq!(state["peers"][0]["pinned"], true);
    let mock = server
        .mock("POST", "/v1/messages/count_tokens")
        .match_query(mockito::Matcher::Any)
        .with_body(r#"{"input_tokens":13}"#)
        .expect(2)
        .create();
    let count = || {
        client()
            .post(format!(
                "{}/v1beta/models/claude-x:countTokens",
                gateway.url
            ))
            .header("x-goog-api-key", &gateway.key.key)
            .json(&json!({"generateContentRequest":{"contents":[{"parts":[{"text":"test"}]}]}}))
            .send()
            .unwrap()
    };
    assert_eq!(count().json::<Value>().unwrap()["totalTokens"], 13);
    let new_pin = create(true);
    assert_eq!(count().status(), 502);
    let mut replace = pair;
    replace["version"] = state["version"].clone();
    assert!(gateway.app.mesh_api(&replace).is_err());
    replace["replace"] = json!(true);
    assert!(gateway.app.mesh_api(&replace).is_err());
    replace["pin"] = new_pin;
    gateway.save(replace);
    assert_eq!(count().json::<Value>().unwrap()["totalTokens"], 13);
    mock.assert();
}
