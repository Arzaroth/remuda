use remuda_core::{
    Provider, codex::testing::*, fsx::write_json, ops::testing::OFFLINE, store::Store,
};
use serde_json::json;

#[test]
fn the_cli_login_waits_for_the_callback_without_asking_for_a_code() {
    let mut server = mockito::Server::new();
    server
        .mock("POST", "/oauth/token")
        .with_body(
            json!({
                "id_token": id_token("seat-9", "pro"),
                "access_token": access_token("seat-9", "login", 1_900_000_000),
                "refresh_token": "r-new",
            })
            .to_string(),
        )
        .create();
    let tmp = tempfile::tempdir().unwrap();
    let store = Store::open(&tmp.path().join("store"));
    let c = codex(tmp.path(), &server.url());
    let open = |url: &str, _: &std::path::Path| {
        let redirect = param(url, "redirect_uri").replace("localhost", "127.0.0.1");
        let state = param(url, "state");
        std::thread::spawn(move || browse(&format!("{redirect}?code=c&state={state}")));
        true
    };
    let (tx, lines) = std::sync::mpsc::channel();
    tx.send(String::new()).unwrap();
    let mut out = Vec::new();
    crate::commands::login(
        &store,
        &c,
        "nine",
        false,
        crate::commands::Prompt {
            open: &open,
            opens_in: Some("a test browser".into()),
            lines: &lines,
            paste: false,
            expect: None,
        },
        &mut out,
    )
    .unwrap();
    let out = String::from_utf8(out).unwrap();
    assert!(out.starts_with("Sign in to Codex"), "{out}");
    assert!(
        out.contains(
            "Waiting for the browser to finish, or press Enter to open it in a test browser"
        ),
        "{out}"
    );
    assert!(out.contains("Opened it in a test browser."), "{out}");
    assert!(
        out.ends_with("stored codex/nine (seat-9@example.com, pro)\n"),
        "{out}"
    );
}

#[test]
fn an_unstored_codex_login_is_listed_with_its_own_import_hint() {
    let tmp = tempfile::tempdir().unwrap();
    let store = Store::open(&tmp.path().join("store"));
    let c = codex(tmp.path(), &OFFLINE);
    write_json(
        &tmp.path().join("auth.json"),
        &auth("seat-1", "a", "r", 1_900_000_000),
    )
    .unwrap();
    let providers: [&dyn Provider; 1] = [&c];
    let lives = crate::commands::sync_all(&store, &providers).unwrap();
    let mut out = Vec::new();
    crate::commands::list(&store, &lives, false, &mut out).unwrap();
    let out = String::from_utf8(out).unwrap();
    assert!(out.contains("`remuda import -p codex <name>`"), "{out}");
}
