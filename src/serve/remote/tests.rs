use std::io::{Read, Write};
use std::net::TcpStream;

use super::*;
use crate::claude::{Api, Claude};
use crate::ops::testing::*;
use crate::serve::{Nowhere, Opener, Places};
use crate::store::Store;

const PORT: u16 = 7429;
const TOKEN: &str = "t0ken";
const PASSWORD: &str = "correct horse battery";
const DIRECT: &str = "ranch:7429";
const FRONT: &str = "ranch.tail1.ts.net";
const TAILSCALE: &str = "100.64.0.9";

fn places(e: &Env) -> Places {
    Places {
        units: crate::units::Manager::Systemd(vec![e.tmp.path().join("units")]),
        snapshot: e.tmp.path().join("tokengauge-usage.json"),
        config: e.tmp.path().join("config.toml"),
        linger: None,
        claude_settings: e.tmp.path().join("settings.json"),
        tokengauge: None,
        github: "http://127.0.0.1:1".into(),
        runtime: e.tmp.path().join("run"),
        search: None,
        etc: e.tmp.path().join("etc"),
        route: e.tmp.path().join("route"),
        lan_address: || None,
        interfaces: || vec![("tailscale0".into(), TAILSCALE.parse().unwrap())],
        bind: |_, _| std::net::TcpListener::bind(("127.0.0.1", 0)),
    }
}

fn app_with(e: &Env, places: Places, open: Box<dyn Opener>) -> Arc<App> {
    let providers: Vec<Box<dyn crate::proxy::Inference>> =
        vec![Box::new(Claude::at(e.tmp.path(), Api::local(&OFFLINE)))];
    Arc::new(App::new(
        Store::open(e.store.root()),
        places,
        providers,
        TOKEN.into(),
        PORT,
        open,
    ))
}

fn app(e: &Env) -> Arc<App> {
    app_with(e, places(e), Box::new(Nowhere))
}

fn local<'a>(method: &'a str, path: &'a str, body: &'a str) -> Request<'a> {
    Request {
        method,
        path,
        host: Some("127.0.0.1:7429"),
        origin: Some("http://127.0.0.1:7429"),
        token: Some(TOKEN),
        body,
        ..Request::default()
    }
}

/// A browser on another machine, straight to the listener.
fn direct<'a>(method: &'a str, path: &'a str, body: &'a str, cookie: &'a str) -> Request<'a> {
    Request {
        method,
        path,
        host: Some(DIRECT),
        origin: Some("http://ranch:7429"),
        cookie: Some(cookie),
        door: Door::Remote,
        peer: Some("100.64.0.5".parse().unwrap()),
        body,
        ..Request::default()
    }
}

/// The same through `tailscale serve`, which connects from loopback.
fn front<'a>(method: &'a str, path: &'a str, body: &'a str, cookie: &'a str) -> Request<'a> {
    Request {
        host: Some(FRONT),
        origin: Some("https://ranch.tail1.ts.net"),
        door: Door::Loopback,
        peer: Some("127.0.0.1".parse().unwrap()),
        forwarded_for: Some("100.64.0.5"),
        forwarded_proto: Some("https"),
        ..direct(method, path, body, cookie)
    }
}

fn json_of(r: &Response) -> Value {
    serde_json::from_str(&r.body).unwrap_or(Value::Null)
}

fn header<'a>(r: &'a Response, name: &str) -> Option<&'a str> {
    r.headers
        .iter()
        .find(|(k, _)| *k == name)
        .map(|(_, v)| v.as_str())
}

fn cookie_of(r: &Response) -> String {
    let set = header(r, "Set-Cookie").expect("no cookie was set");
    set.split(';').next().unwrap().to_owned()
}

fn set_password(app: &App, body: Value) -> Response {
    app.handle(&local("POST", "/api/remote/password", &body.to_string()))
}

fn turn_on(app: &App) {
    let r = set_password(app, json!({"password": PASSWORD}));
    assert_eq!(r.status, 200, "{}", r.body);
    let body = json!({"enabled": true, "listen": [TAILSCALE], "names": ["ranch", FRONT]});
    let r = app.handle(&local("POST", "/api/remote", &body.to_string()));
    assert_eq!(r.status, 200, "{}", r.body);
}

fn password(p: &str) -> String {
    json!({ "password": p }).to_string()
}

fn sign_in(app: &App) -> String {
    let r = app.handle(&direct("POST", "/sign-in", &password(PASSWORD), ""));
    assert_eq!(r.status, 200, "{}", r.body);
    cookie_of(&r)
}

#[test]
fn with_remote_access_off_the_page_answers_as_a_local_one() {
    let e = env(&OFFLINE);
    let app = app(&e);
    for password_set in [false, true] {
        if password_set {
            assert_eq!(
                set_password(&app, json!({"password": PASSWORD})).status,
                200
            );
        }
        for r in [
            app.handle(&direct("GET", "/", "", "")),
            app.handle(&front("GET", "/api/state", "", "")),
            app.handle(&front("POST", "/sign-in", &password(PASSWORD), "")),
        ] {
            assert_eq!(r.status, 403);
            assert_eq!(json_of(&r), json!({"error": "not a local request"}));
        }
        let nobody = Request {
            token: None,
            ..local("GET", "/api/state", "")
        };
        let r = app.handle(&nobody);
        assert_eq!(r.status, 401);
        assert_eq!(json_of(&r), json!({"error": "missing or wrong token"}));
        let body = password(PASSWORD);
        assert_eq!(app.handle(&local("POST", "/sign-in", &body)).status, 404);
        assert_eq!(app.handle(&local("GET", "/api/state", "")).status, 200);
    }
}

#[test]
fn a_configured_name_works_once_signed_in_and_nothing_else_does() {
    let e = env(&OFFLINE);
    let app = app(&e);
    turn_on(&app);
    let page = app.handle(&direct("GET", "/", "", ""));
    assert_eq!(page.status, 200);
    assert_eq!(header(&page, "X-Frame-Options"), Some("DENY"));
    let cookie = sign_in(&app);
    let state = app.handle(&direct("GET", "/api/state", "", &cookie));
    assert_eq!(state.status, 200, "{}", state.body);
    let remote = json_of(&state)["remote"].clone();
    assert_eq!(remote["here"], true);
    assert_eq!(remote["session"], true);
    assert_eq!(remote["sessions"], 1);
    assert_eq!(remote["urls"][0]["url"], "http://ranch:7429");
    assert_eq!(remote["urls"][2]["url"], format!("https://{FRONT}"));

    let status = |r: Request| app.handle(&r).status;
    for host in [Some("evil.test:7429"), Some("127.0.0.1:7429"), None] {
        let mut r = direct("GET", "/api/state", "", &cookie);
        r.host = host;
        r.origin = None;
        assert_eq!(status(r), 403, "{host:?}");
    }
    for origin in [
        "http://evil.test",
        "https://ranch.tail1.ts.net",
        "http://ranch:8080",
        "null",
    ] {
        let mut r = direct("GET", "/api/state", "", &cookie);
        r.origin = Some(origin);
        assert_eq!(status(r), 403, "{origin}");
        let body = password(PASSWORD);
        let mut r = direct("POST", "/sign-in", &body, "");
        r.origin = Some(origin);
        assert_eq!(status(r), 403, "{origin}");
    }
    let mut unnamed = direct("POST", "/api/refresh", "{}", &cookie);
    unnamed.origin = None;
    assert_eq!(status(unnamed), 403);
    let mut with_token = direct("GET", "/api/state", "", "");
    with_token.token = Some(TOKEN);
    assert_eq!(status(with_token), 200);
}

#[test]
fn every_api_route_asks_for_a_sign_in() {
    let e = env(&OFFLINE);
    let app = app(&e);
    turn_on(&app);
    let source = include_str!("../../serve.rs");
    let own = include_str!("../remote.rs");
    let mut routes: Vec<(&str, &str)> = [source, own]
        .iter()
        .flat_map(|s| s.lines())
        .filter_map(|l| {
            let (method, rest) = l.trim().strip_prefix("(\"")?.split_once("\", \"")?;
            let path = rest.split('"').next()?;
            path.starts_with("/api/").then_some((method, path))
        })
        .collect();
    assert!(routes.len() > 25, "{routes:?}");
    routes.extend([
        ("GET", "/api/events"),
        ("POST", "/api/usage/spend"),
        ("GET", "/api/none"),
    ]);
    for (method, path) in routes {
        for cookie in ["", "remuda-7429=guess", "remuda-7429="] {
            for r in [
                direct(method, path, "{}", cookie),
                front(method, path, "{}", cookie),
            ] {
                let refused = app.check(&r).expect(path);
                assert_eq!(refused.status, 401, "{method} {path}");
                assert_eq!(json_of(&refused)["signIn"], true);
                assert_eq!(app.handle(&r).status, 401, "{method} {path}");
            }
        }
    }
}

#[test]
fn tailscale_serve_signs_in_with_a_secure_cookie() {
    let e = env(&OFFLINE);
    let app = app(&e);
    turn_on(&app);
    let body = password(PASSWORD);
    let r = app.handle(&front("POST", "/sign-in", &body, ""));
    assert_eq!(r.status, 200, "{}", r.body);
    let set = header(&r, "Set-Cookie").unwrap();
    for part in [
        "__Host-remuda-7429=",
        "; Path=/",
        "; HttpOnly",
        "; SameSite=Strict",
        "; Secure",
        "; Max-Age=7776000",
    ] {
        assert!(set.contains(part), "{part} is not in {set}");
    }
    let cookie = cookie_of(&r);
    assert_eq!(
        app.handle(&front("GET", "/api/state", "", &cookie)).status,
        200
    );

    let plain = app.handle(&direct("POST", "/sign-in", &body, ""));
    let set = header(&plain, "Set-Cookie").unwrap();
    assert!(
        set.starts_with("remuda-7429=") && !set.contains("Secure"),
        "{set}"
    );
    assert!(set.contains("; HttpOnly; SameSite=Strict"), "{set}");
}

#[test]
fn a_wrong_password_is_refused_and_repeating_it_slows_only_the_one_guessing() {
    let e = env(&OFFLINE);
    let app = app(&e);
    turn_on(&app);
    let (wrong, right) = (password("not the password"), password(PASSWORD));
    for _ in 0..5 {
        let r = app.handle(&direct("POST", "/sign-in", &wrong, ""));
        assert_eq!(r.status, 401);
        assert_eq!(json_of(&r), json!({"error": "wrong password"}));
        assert!(r.headers.is_empty());
    }
    let r = app.handle(&direct("POST", "/sign-in", &right, ""));
    assert_eq!(r.status, 429, "{}", r.body);
    assert!(header(&r, "Retry-After").unwrap().parse::<u64>().unwrap() >= 1);
    // The same machine through the front end is the same guesser, and a
    // header anyone else sends changes nothing.
    assert_eq!(
        app.handle(&front("POST", "/sign-in", &right, "")).status,
        429
    );
    let mut lying = direct("POST", "/sign-in", &right, "");
    lying.forwarded_for = Some("100.64.0.77");
    assert_eq!(app.handle(&lying).status, 429);

    let mut other = direct("POST", "/sign-in", &right, "");
    other.peer = Some("100.64.0.6".parse().unwrap());
    assert_eq!(app.handle(&other).status, 200);
    let mut behind = front("POST", "/sign-in", &right, "");
    behind.forwarded_for = Some("100.64.0.5, 100.64.0.8");
    assert_eq!(app.handle(&behind).status, 200);
    assert_eq!(app.handle(&local("GET", "/api/state", "")).status, 200);
    let next = "a new long password";
    let change = json!({ "current": PASSWORD, "password": next });
    assert_eq!(set_password(&app, change).status, 200);
}

#[test]
fn signing_out_ends_that_browsers_session_alone() {
    let e = env(&OFFLINE);
    let app = app(&e);
    turn_on(&app);
    let (mine, other) = (sign_in(&app), sign_in(&app));
    let r = app.handle(&direct("POST", "/api/session/end", "{}", &mine));
    assert_eq!(r.status, 200);
    let cleared = header(&r, "Set-Cookie").unwrap();
    assert!(
        cleared.starts_with("remuda-7429=;") && cleared.contains("Max-Age=0"),
        "{cleared}"
    );
    assert_eq!(
        app.handle(&direct("GET", "/api/state", "", &mine)).status,
        401
    );
    assert_eq!(
        app.handle(&direct("GET", "/api/state", "", &other)).status,
        200
    );
}

#[test]
fn signing_out_ends_the_sessions_of_both_schemes() {
    let e = env(&OFFLINE);
    let app = app(&e);
    turn_on(&app);
    let plain = sign_in(&app);
    let body = password(PASSWORD);
    let secure = cookie_of(&app.handle(&front("POST", "/sign-in", &body, "")));
    let both = format!("{plain}; {secure}");
    let r = app.handle(&front("POST", "/api/session/end", "{}", &both));
    let cleared = r.headers.iter().filter(|(k, _)| *k == "Set-Cookie");
    assert_eq!((r.status, cleared.count()), (200, 2));
    for cookie in [&plain, &secure, &both] {
        assert_eq!(
            app.handle(&front("GET", "/api/state", "", cookie)).status,
            401
        );
    }
}

#[test]
fn a_new_password_ends_every_other_session() {
    let e = env(&OFFLINE);
    let app = app(&e);
    turn_on(&app);
    let (mine, other) = (sign_in(&app), sign_in(&app));
    let change = |current: &str, to: &str| {
        let body = json!({"current": current, "password": to}).to_string();
        app.handle(&direct("POST", "/api/remote/password", &body, &mine))
    };
    let r = change("not the password", "a new long password");
    assert_eq!(
        (r.status, json_of(&r)["signIn"].clone()),
        (403, Value::Null)
    );
    assert_eq!(change(PASSWORD, "short").status, 400);
    assert_eq!(
        app.handle(&direct("GET", "/api/state", "", &other)).status,
        200
    );

    assert_eq!(change(PASSWORD, "a new long password").status, 200);
    assert_eq!(
        app.handle(&direct("GET", "/api/state", "", &mine)).status,
        200
    );
    assert_eq!(
        app.handle(&direct("GET", "/api/state", "", &other)).status,
        401
    );
    let old = app.handle(&direct("POST", "/sign-in", &password(PASSWORD), ""));
    assert_eq!(old.status, 401);
}

#[test]
fn a_session_survives_a_restart_and_ends_when_remote_access_does() {
    let e = env(&OFFLINE);
    let cookie = {
        let app = app(&e);
        turn_on(&app);
        sign_in(&app)
    };
    let app = app(&e);
    assert_eq!(
        app.handle(&direct("GET", "/api/state", "", &cookie)).status,
        200
    );
    let kept = app.handle(&direct("GET", "/api/token", "", &cookie));
    assert_eq!((kept.status, header(&kept, "Set-Cookie")), (200, None));

    let auth = e.store.root().join(".remote-auth.json");
    let mut old = crate::fsx::read_json(&auth).unwrap().unwrap();
    old["sessions"][0]["renewed"] = json!(crate::fsx::now_ms() - 48 * 3_600_000);
    crate::fsx::write_json(&auth, &old).unwrap();
    let renewed = app.handle(&direct("GET", "/api/token", "", &cookie));
    assert_eq!(cookie_of(&renewed), cookie);

    let switch = |on: bool| {
        let body = json!({ "enabled": on }).to_string();
        app.handle(&local("POST", "/api/remote", &body)).status
    };
    assert_eq!(switch(false), 200);
    assert_eq!(
        app.handle(&direct("GET", "/api/state", "", &cookie)).status,
        403
    );
    assert_eq!(switch(true), 200);
    assert_eq!(
        app.handle(&direct("GET", "/api/state", "", &cookie)).status,
        401
    );
}

#[test]
fn remote_access_needs_a_password_that_only_this_machine_can_set_first() {
    let e = env(&OFFLINE);
    let app = app(&e);
    let on = json!({"enabled": true, "listen": [TAILSCALE], "names": ["ranch"]}).to_string();
    let r = app.handle(&local("POST", "/api/remote", &on));
    assert_eq!(r.status, 400);
    assert!(r.body.contains("set a password"), "{}", r.body);

    // Turned on by hand in its file, it still answers nobody.
    let by_hand = Settings {
        enabled: true,
        listen: vec![TAILSCALE.parse().unwrap()],
        names: vec!["ranch".into()],
    };
    app.remote_file().write(&by_hand).unwrap();
    app.start();
    assert!(app.doors.status().is_empty());
    let first = json!({"password": PASSWORD}).to_string();
    for r in [
        direct("POST", "/api/remote/password", &first, ""),
        front("POST", "/api/remote/password", &first, ""),
        direct("POST", "/sign-in", &password(""), ""),
    ] {
        assert_eq!(app.handle(&r).status, 403);
    }
    let mut remote = direct("POST", "/api/remote/password", &first, "");
    remote.token = Some(TOKEN);
    assert_eq!(app.handle(&remote).status, 403);
    let caller = Caller {
        remote: true,
        who: Who::Token,
    };
    let refused = app.change_password(&remote, &caller, &json!({"password": PASSWORD}));
    assert_eq!(refused.unwrap().status, 403);
    let state = json_of(&app.handle(&local("GET", "/api/state", "")))["remote"].clone();
    assert_eq!(
        (&state["on"], &state["password"]),
        (&json!(false), &json!(false))
    );
    assert!(state["error"].as_str().unwrap().contains("set a password"));

    assert_eq!(
        set_password(&app, json!({"password": PASSWORD})).status,
        200
    );
    app.apply_remote();
    assert_eq!(app.doors.status(), [(TAILSCALE.parse().unwrap(), None)]);
}

#[test]
fn settings_that_mean_nothing_are_not_saved() {
    let e = env(&OFFLINE);
    let app = app(&e);
    assert_eq!(
        set_password(&app, json!({"password": PASSWORD})).status,
        200
    );
    for (bad, why) in [
        (json!({"listen": ["tailscale0"]}), "not an IP address"),
        (json!({"listen": ["127.0.0.1"]}), "always listens"),
        (json!({"names": ["*"]}), "not a host name"),
        (json!({"names": "ranch"}), "must be a list"),
        (json!({"enabled": true}), "host name"),
    ] {
        let r = app.handle(&local("POST", "/api/remote", &bad.to_string()));
        assert_eq!(r.status, 400, "{bad}");
        assert!(r.body.contains(why), "{bad}: {}", r.body);
    }
    assert_eq!(app.remote_file().read().unwrap(), Settings::default());
}

#[test]
fn an_address_that_is_not_up_leaves_loopback_and_the_front_end_working() {
    let e = env(&OFFLINE);
    let mut places = places(&e);
    places.interfaces = Vec::new;
    places.bind = |_, _| Err(std::io::ErrorKind::AddrNotAvailable.into());
    let app = app_with(&e, places, Box::new(Nowhere));
    app.start();
    turn_on(&app);
    let body = password(PASSWORD);
    let r = app.handle(&front("POST", "/sign-in", &body, ""));
    let cookie = cookie_of(&r);
    assert_eq!(app.handle(&local("GET", "/api/state", "")).status, 200);
    let state = json_of(&app.handle(&front("GET", "/api/state", "", &cookie)));
    let door = &state["remote"]["doors"][0];
    assert_eq!(door["address"], TAILSCALE);
    assert!(door["error"].as_str().unwrap().contains("does not have"));
}

#[test]
fn neither_the_answers_nor_the_export_hold_the_password_its_hash_or_a_session() {
    let e = env(&OFFLINE);
    e.stored("work", "company", HOUR);
    let app = app(&e);
    turn_on(&app);
    let cookie = sign_in(&app);
    let kept = std::fs::read_to_string(e.store.root().join(".remote-auth.json")).unwrap();
    let kept: Value = serde_json::from_str(&kept).unwrap();
    let secrets = [
        PASSWORD.to_owned(),
        kept["password"].as_str().unwrap().to_owned(),
        kept["sessions"][0]["hash"].as_str().unwrap().to_owned(),
        cookie.split_once('=').unwrap().1.to_owned(),
    ];
    let bundle = crate::export::build(
        &e.store,
        &[&e.claude],
        &e.tmp.path().join("config.toml"),
        &e.store.root().join(".proxy.json"),
        &[],
        None,
    )
    .unwrap();
    let texts = [
        app.handle(&direct("GET", "/api/state", "", &cookie)).body,
        app.handle(&direct("GET", "/api/log", "", &cookie)).body,
        app.handle(&direct("GET", "/api/config", "", &cookie)).body,
        app.handle(&direct("GET", "/api/token", "", &cookie)).body,
        serde_json::to_string(&bundle).unwrap(),
    ];
    for text in texts {
        assert!(text.len() > 1);
        for secret in &secrets {
            assert!(!text.contains(secret.as_str()), "{text}");
        }
    }
}

struct Everywhere;

impl Opener for Everywhere {
    fn opens_in(&self, _: &crate::config::Login) -> Option<String> {
        Some("a private window".into())
    }

    fn open(&self, _: &str, _: &std::path::Path, _: &crate::config::Login) -> bool {
        true
    }
}

#[test]
fn a_sign_in_begun_from_another_machine_ends_with_a_code() {
    let e = env(&OFFLINE);
    let app = app_with(&e, places(&e), Box::new(Everywhere));
    turn_on(&app);
    let cookie = sign_in(&app);
    let begin = json!({"provider": "claude", "name": "work"}).to_string();
    let here = json_of(&app.handle(&local("POST", "/api/login", &begin)));
    assert_eq!(
        (&here["localOnly"], &here["needsCode"]),
        (&json!(true), &json!(false))
    );
    assert_eq!(here["opensIn"], "a private window");

    let there = json_of(&app.handle(&direct("POST", "/api/login", &begin, &cookie)));
    assert_eq!(
        (&there["localOnly"], &there["needsCode"]),
        (&json!(false), &json!(true))
    );
    assert_eq!(there["opensIn"], Value::Null);
    let open = json!({"id": there["id"]}).to_string();
    let opened = json_of(&app.handle(&direct("POST", "/api/login/open", &open, &cookie)));
    assert_eq!(opened["opened"], false);
    let settings = json_of(&app.handle(&direct("GET", "/api/login/settings", "", &cookie)));
    assert_eq!(
        (&settings["remote"], &settings["opensIn"]),
        (&json!(true), &Value::Null)
    );
}

#[test]
fn the_firewall_is_read_for_the_interface_of_the_address() {
    let e = env(&OFFLINE);
    let etc = e.tmp.path().join("etc");
    std::fs::create_dir_all(etc.join("ufw")).unwrap();
    std::fs::create_dir_all(etc.join("default")).unwrap();
    std::fs::write(etc.join("ufw/ufw.conf"), "ENABLED=yes\n").unwrap();
    std::fs::write(etc.join("ufw/user.rules"), "*filter\nCOMMIT\n").unwrap();
    std::fs::write(etc.join("default/ufw"), "DEFAULT_INPUT_POLICY=\"DROP\"\n").unwrap();
    let app = app(&e);
    app.start();
    turn_on(&app);
    let firewall = (0..100)
        .map(|_| {
            std::thread::sleep(Duration::from_millis(20));
            let state = json_of(&app.handle(&local("GET", "/api/state", "")));
            state["remote"]["doors"][0]["firewall"].clone()
        })
        .find(|f| !f.is_null())
        .expect("the firewall was never asked");
    assert_eq!(
        (&firewall["name"], &firewall["open"]),
        (&json!("ufw"), &Value::Null)
    );
    let commands = firewall["commands"].to_string();
    assert!(
        commands.contains("allow in on tailscale0 to any port 7429"),
        "{commands}"
    );
}

#[test]
fn the_remote_listener_signs_in_and_its_event_stream_ends_with_the_session() {
    static BOUND: std::sync::OnceLock<u16> = std::sync::OnceLock::new();
    let e = env(&OFFLINE);
    let mut places = places(&e);
    places.bind = |_, _| {
        let l = std::net::TcpListener::bind(("127.0.0.1", 0))?;
        let _ = BOUND.set(l.local_addr()?.port());
        Ok(l)
    };
    let app = app_with(&e, places, Box::new(Nowhere));
    app.start();
    turn_on(&app);
    let connect = |method: &str, path: &str, extra: &str, body: &str| {
        let mut s = TcpStream::connect(("127.0.0.1", *BOUND.get().unwrap())).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        let length = body.len();
        write!(
            s,
            "{method} {path} HTTP/1.1\r\nHost: {DIRECT}\r\nOrigin: http://{DIRECT}\r\n{extra}Content-Length: {length}\r\n\r\n{body}"
        )
        .unwrap();
        s
    };
    let exchange = |method: &str, path: &str, extra: &str, body: &str| {
        let mut answer = String::new();
        connect(method, path, extra, body)
            .read_to_string(&mut answer)
            .unwrap();
        answer
    };
    assert!(exchange("GET", "/api/events", "", "").starts_with("HTTP/1.1 401"));
    // Named by this listener alone, 127.0.0.1 is not this machine's own page.
    let mut s = TcpStream::connect(("127.0.0.1", *BOUND.get().unwrap())).unwrap();
    write!(s, "GET / HTTP/1.1\r\nHost: 127.0.0.1:7429\r\n\r\n").unwrap();
    let mut answer = String::new();
    s.read_to_string(&mut answer).unwrap();
    assert!(answer.starts_with("HTTP/1.1 403"), "{answer}");

    let signed = exchange("POST", "/sign-in", "", &password(PASSWORD));
    assert!(signed.starts_with("HTTP/1.1 200"), "{signed}");
    let set = signed
        .lines()
        .find_map(|l| l.strip_prefix("Set-Cookie: "))
        .unwrap();
    let cookie = format!("Cookie: {}\r\n", set.split(';').next().unwrap());

    let mut stream = connect("GET", "/api/events", &cookie, "");
    let mut head = Vec::new();
    while !head.ends_with(b": connected\n\n") {
        let mut byte = [0u8; 1];
        stream.read_exact(&mut byte).unwrap();
        head.push(byte[0]);
    }
    assert!(head.starts_with(b"HTTP/1.1 200"));
    assert!(exchange("POST", "/api/session/end", &cookie, "{}").starts_with("HTTP/1.1 200"));
    let mut rest = Vec::new();
    stream
        .read_to_end(&mut rest)
        .expect("the stream outlived its session");

    let off = json!({"enabled": false}).to_string();
    assert_eq!(app.handle(&local("POST", "/api/remote", &off)).status, 200);
    assert!(app.doors.status().is_empty());
}

#[test]
fn this_machines_own_page_takes_the_token_alone() {
    let e = env(&OFFLINE);
    let app = app(&e);
    turn_on(&app);
    let cookie = sign_in(&app);
    let body = password(PASSWORD);
    let mut asked = local("POST", "/sign-in", &body);
    asked.token = None;
    assert_eq!(app.handle(&asked).status, 404);
    let mut asked = local("GET", "/api/state", "");
    asked.token = None;
    asked.cookie = Some(&cookie);
    let r = app.handle(&asked);
    assert_eq!(r.status, 401);
    assert_eq!(json_of(&r), json!({"error": "missing or wrong token"}));
}

#[test]
fn a_request_that_waited_does_nothing_once_its_session_ended() {
    let e = env(&OFFLINE);
    let app = app(&e);
    turn_on(&app);
    let cookie = sign_in(&app);
    let key = json!({"name": "late"}).to_string();
    let asked = direct("POST", "/api/proxy/keys", &key, &cookie);
    let Ok(waiting) = app.admit(&asked) else {
        panic!("the session was refused");
    };
    let next = "a new long password";
    let change = json!({ "current": PASSWORD, "password": next });
    assert_eq!(set_password(&app, change).status, 200);
    let refused = app.api(asked.method, asked.path, asked.body, &waiting);
    assert!(refused.unwrap_err().to_string().contains("signed out"));
    let state = json_of(&app.handle(&local("GET", "/api/state", "")));
    assert!(!state["proxy"]["keys"].to_string().contains("late"));
}

#[test]
fn a_login_finished_after_its_session_ended_is_not_stored() {
    let mut server = mockito::Server::new();
    server
        .mock("POST", "/v1/oauth/token")
        .with_body(
            json!({"access_token": "a", "refresh_token": "r", "expires_in": 28800}).to_string(),
        )
        .create();
    server
        .mock("GET", "/api/oauth/profile")
        .with_body(profile_body("u-late"))
        .create();
    let e = env(&server.url());
    let app = Arc::new(App::new(
        Store::open(e.store.root()),
        places(&e),
        vec![Box::new(Claude::at(
            e.tmp.path(),
            Api::local(&server.url()),
        ))],
        TOKEN.into(),
        PORT,
        Box::new(Nowhere),
    ));
    turn_on(&app);
    let cookie = sign_in(&app);
    let begin = json!({"provider": "claude", "name": "late"}).to_string();
    let begun = json_of(&app.handle(&direct("POST", "/api/login", &begin, &cookie)));
    let url = reqwest::Url::parse(begun["url"].as_str().unwrap()).unwrap();
    let state = url.query_pairs().find(|(k, _)| k == "state").unwrap().1;
    let code = json!({"id": begun["id"], "code": format!("c#{state}")}).to_string();
    let id = begun["id"].as_str().unwrap();
    let finish = direct("POST", "/api/login/finish", &code, &cookie);
    let refused = std::thread::scope(|scope| {
        let busy = e.store.lock().unwrap();
        let finishing = scope.spawn(|| app.handle(&finish));
        let start = std::time::Instant::now();
        while app.pending.lock().unwrap().contains_key(id) {
            assert!(start.elapsed() < Duration::from_secs(20));
            std::thread::sleep(Duration::from_millis(5));
        }
        std::thread::sleep(Duration::from_millis(50));
        app.handle(&direct("POST", "/api/session/end", "{}", &cookie));
        drop(busy);
        finishing.join().unwrap()
    });
    assert!(json_of(&refused).to_string().contains("signed out"));
    let state = json_of(&app.handle(&local("GET", "/api/state", "")));
    assert!(!state.to_string().contains("u-late"));
}

#[test]
fn a_password_change_from_a_browser_signed_out_meanwhile_is_refused() {
    let e = env("http://127.0.0.1:9");
    let app = app(&e);
    turn_on(&app);
    let cookie = sign_in(&app);
    let next = "somebody else's";
    let body = json!({"current": PASSWORD, "password": next}).to_string();
    let change = direct("POST", "/api/remote/password", &body, &cookie);
    let Ok(waiting) = app.admit(&change) else {
        panic!("the session was refused");
    };
    app.handle(&direct("POST", "/api/session/end", "{}", &cookie));
    let refused = app.session_route(&change, &waiting).unwrap();
    assert!(json_of(&refused).to_string().contains("signed out"));
    assert!(app.auth_file().verify(PASSWORD).unwrap().is_some());
}

#[test]
fn the_addresses_to_open_follow_the_ports_given() {
    let given = |listen: &[&str], names: &[&str]| {
        let settings = Settings {
            enabled: true,
            listen: listen.iter().map(|ip| ip.parse().unwrap()).collect(),
            names: names.iter().map(|n| (*n).to_owned()).collect(),
        };
        let out = urls(&settings, PORT).into_iter();
        out.map(|u| u["url"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    let names = ["ranch", "ranch:7429", "ranch:8443", FRONT];
    assert_eq!(
        given(&[TAILSCALE], &names),
        [
            "http://ranch:7429",
            "http://ranch:7429",
            "https://ranch:8443",
            "http://ranch.tail1.ts.net:7429",
            "https://ranch.tail1.ts.net",
        ]
    );
    assert_eq!(given(&[], &["ranch"]), ["https://ranch"]);
}
