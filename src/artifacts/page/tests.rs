use std::os::unix::fs::PermissionsExt;

use super::*;
use crate::ops::testing::*;
use mockito::{Matcher, Server};

const ID: &str = "12345678-9abc-4def-8123-456789abcdef";
const LINK: &str = "https://claude.ai/artifact/P";
const LIST: &str = "/api/frame/artifacts?rel=all&kind=page&sort=last_viewed&limit=100";
const SOURCE: &str = "/_f/v1/_src/index.html?__frame_t=asset%2Bsecret";

fn setup(server: &mut Server) -> Env {
    let e = env(&server.url());
    e.stored("work", "u-work", HOUR);
    e.stored("home", "u-home", HOUR);
    e.sign_in(oauth("a-work", "r-work", HOUR), account("u-work"));
    for name in ["work", "home"] {
        server
            .mock("GET", "/api/oauth/profile")
            .match_header("authorization", format!("Bearer a-{name}").as_str())
            .with_body(profile_body(&format!("u-{name}")))
            .create();
    }
    e
}

fn call(e: &Env, account: Option<&str>, action: Action) -> Result<Value> {
    execute(
        &e.store,
        &e.claude,
        &Args {
            account: account.map(str::to_string),
            action,
        },
    )
}

fn row(rel: &str) -> Value {
    json!({"rel":rel,"id":ID,"kind":"page","plain_page":true,"title":"Title","description":"keep","open_url":LINK,"assetToken":"secret"})
}

fn listing(server: &mut Server, rel: &str) {
    server
        .mock("GET", LIST)
        .with_body(json!({"artifacts":[row(rel)]}).to_string())
        .create();
}

fn state(server: &mut Server, role: &str, version: &str) {
    server
        .mock("GET", format!("/api/frame/read/{ID}").as_str())
        .with_body(
            json!({"owned":role=="owner","public":false,"owner_account_id":"u-home"}).to_string(),
        )
        .create();
    server
        .mock("GET", format!("/api/frame/{ID}?via=model_read").as_str())
        .with_body(
            json!({"title":"Title","ver":version,"viewerPath":"/artifact/P",
            "files":[{"path":"index.html"}],"assetToken":"asset+secret","mode":"external",
            "perm":{"level":"owner","role":role}})
            .to_string(),
        )
        .create();
}

fn html(e: &Env) -> Html {
    let file = e.tmp.path().join("page.html");
    fs::write(&file, "new").unwrap();
    Html {
        file,
        title: None,
        description: None,
    }
}

fn update(e: &Env) -> Action {
    Action::Update {
        url: LINK.into(),
        html: html(e),
        base: None,
    }
}

fn post(server: &mut Server) -> mockito::Mock {
    server
        .mock(
            "POST",
            Matcher::Regex("^/api/frame/deploy/direct[?]attempt_id=[0-9a-f-]+$".into()),
        )
        .match_header("x-frame-cp", "go")
        .match_header("anthropic-beta", "oauth-2025-04-20")
        .with_body(json!({"slug":ID,"version":"v2"}).to_string())
}

#[test]
fn update_uses_owner_and_verifies_source() {
    let mut server = Server::new();
    let e = setup(&mut server);
    let list = server
        .mock(
            "GET",
            "/api/frame/artifacts?rel=mine&kind=page&sort=last_viewed&limit=25",
        )
        .match_header("authorization", "Bearer a-home")
        .with_body(
            json!({"artifacts":[row("mine"),row("shared")],"next_page_token":"next"}).to_string(),
        )
        .create();
    let result = call(
        &e,
        Some("home"),
        Action::List {
            scope: "mine".into(),
            limit: 25,
            page_token: None,
        },
    )
    .unwrap();
    list.assert();
    assert_eq!(result["next_page_token"], "next");
    assert_eq!(result["artifacts"].as_array().unwrap().len(), 1);
    assert!(!result.to_string().contains("secret"));
    assert_eq!(load(&e.store).owners[ID], id("u-home"));
    server
        .mock("GET", LIST)
        .with_body(r#"{"artifacts":[],"next_page_token":"a+b"}"#)
        .create();
    server
        .mock("GET", format!("{LIST}&page_token=a%2Bb").as_str())
        .with_body(json!({"artifacts":[row("mine")]}).to_string())
        .create();
    state(&mut server, "owner", "v1");
    state(&mut server, "owner", "v2");
    let source = server
        .mock("GET", SOURCE)
        .match_header("authorization", Matcher::Missing)
        .with_body("old")
        .create();
    let verified = server
        .mock("GET", "/_f/v2/_src/index.html?__frame_t=asset%2Bsecret")
        .match_header("authorization", Matcher::Missing)
        .with_body("new")
        .create();
    let patch=post(&mut server).match_header("authorization","Bearer a-home")
        .match_body(Matcher::Json(json!({"slug":ID,"mode":"patch","baseVersion":"v1","title":"Title","description":"keep","manifest":{"index.html":{"contentType":"text/html","content":"new"}}}))).create();
    let base = e.tmp.path().join("base");
    fs::write(&base, "old").unwrap();
    let result = call(
        &e,
        None,
        Action::Update {
            url: format!("{LINK}?a=b"),
            html: html(&e),
            base: Some(base),
        },
    )
    .unwrap();
    assert_eq!(result["version"], "v2");
    assert!(!result.to_string().contains("secret"));
    patch.assert();
    source.assert();
    verified.assert();
    assert_eq!(e.live_refresh_token().unwrap(), "r-work");
    assert_eq!(e.stored_refresh_token("home").unwrap(), "r-home");
}

#[test]
fn create_requires_verified_identity_and_reads_back() {
    let mut server = Server::new();
    let e = setup(&mut server);
    state(&mut server, "owner", "v2");
    let create=post(&mut server).match_body(Matcher::Json(json!({"title":"page","icon":"code","favicon":"📄","mode":"replace","manifest":{"index.html":{"contentType":"text/html","content":"new"}}}))).create();
    server
        .mock("GET", "/_f/v2/_src/index.html?__frame_t=asset%2Bsecret")
        .with_body("new")
        .create();
    let result = call(
        &e,
        Some("home"),
        Action::Create {
            html: html(&e),
            icon: "code".into(),
        },
    )
    .unwrap();
    assert_eq!(result["url"], LINK);
    assert_eq!(result["owner_recorded"], true);
    create.assert();
    assert_eq!(load(&e.store).owners["P"], id("u-home"));
    assert_eq!(call(&e, None, Action::Check).unwrap()["account"], "work");
}

#[test]
fn shared_writer_can_edit_without_claiming_ownership() {
    let mut server = Server::new();
    let e = setup(&mut server);
    listing(&mut server, "shared");
    state(&mut server, "writer", "v1");
    state(&mut server, "writer", "v2");
    let edit = post(&mut server)
        .match_header("authorization", "Bearer a-work")
        .create();
    server
        .mock("GET", "/_f/v2/_src/index.html?__frame_t=asset%2Bsecret")
        .with_body("new")
        .create();
    assert_eq!(call(&e, Some("work"), update(&e)).unwrap()["owned"], false);
    edit.assert();
    assert!(load(&e.store).owners.is_empty());
}

#[test]
fn shared_reader_cannot_edit_or_download_external_source() {
    let mut server = Server::new();
    let e = setup(&mut server);
    listing(&mut server, "shared");
    state(&mut server, "reader", "v1");
    let write = post(&mut server).expect(0).create();
    let read = |out| {
        call(
            &e,
            None,
            Action::Read {
                url: LINK.into(),
                out,
            },
        )
    };
    assert_eq!(read(None).unwrap()["role"], "reader");
    assert!(read(Some(e.tmp.path().join("copy"))).is_err());
    assert!(
        call(&e, None, update(&e))
            .unwrap_err()
            .to_string()
            .contains("cannot edit")
    );
    write.assert();
    assert!(load(&e.store).owners.is_empty());
}

#[test]
fn download_is_private_and_never_overwrites_or_publishes_stale_html() {
    let mut server = Server::new();
    let e = setup(&mut server);
    listing(&mut server, "mine");
    state(&mut server, "owner", "v1");
    server.mock("GET", SOURCE).with_body("old").create();
    let path = e.tmp.path().join("base");
    let read = || {
        call(
            &e,
            Some("home"),
            Action::Read {
                url: format!("https://claude.ai/code/artifact/{ID}/"),
                out: Some(path.clone()),
            },
        )
    };
    read().unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"old");
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    fs::write(&path, "different").unwrap();
    assert!(read().is_err());
    let write = post(&mut server).expect(0).create();
    let err = call(
        &e,
        None,
        Action::Update {
            url: LINK.into(),
            html: html(&e),
            base: Some(path),
        },
    )
    .unwrap_err();
    assert!(err.to_string().contains("changed"));
    write.assert();
}

#[test]
fn rejects_stale_identity_conflict_and_unverified_result() {
    let mut server = Server::new();
    let e = setup(&mut server);
    listing(&mut server, "mine");
    state(&mut server, "owner", "v1");
    assert!(
        call(&e, None, update(&e))
            .unwrap_err()
            .to_string()
            .contains("does not own")
    );
    let conflict = post(&mut server)
        .with_status(409)
        .with_body("private")
        .create();
    let error = call(&e, Some("home"), update(&e)).unwrap_err();
    assert!(format!("{error:#}").contains("conflict"));
    assert!(!format!("{error:#}").contains("private"));
    conflict.assert();
    let edit = post(&mut server).create();
    let error = call(&e, Some("home"), update(&e)).unwrap_err();
    assert!(format!("{error:#}").contains("published version"));
    edit.assert();
}

#[test]
fn fails_closed_on_invalid_target_missing_owner_and_pagination_loop() {
    let mut server = Server::new();
    let e = setup(&mut server);
    for url in [
        "https://example.com/artifact/P",
        "https://claude.ai/artifact/../P",
        "https://claude.ai/artifact/",
    ] {
        assert!(slug(url).is_err());
    }
    remember(&e.store, "missing", vec!["P".into()]).unwrap();
    assert!(
        call(&e, None, update(&e))
            .unwrap_err()
            .to_string()
            .contains("ambiguous")
    );
    server
        .mock("GET", Matcher::Regex("^/api/frame/artifacts".into()))
        .with_body(r#"{"artifacts":[],"next_page_token":"loop"}"#)
        .create();
    assert!(
        call(&e, Some("home"), update(&e))
            .unwrap_err()
            .to_string()
            .contains("repeated")
    );
    e.stored("expired", "u-old", -HOUR);
    assert!(call(&e, Some("expired"), Action::Check).is_err());
}

#[test]
fn redirect_does_not_forward_or_print_asset_credentials() {
    let mut server = Server::new();
    let e = setup(&mut server);
    listing(&mut server, "mine");
    state(&mut server, "owner", "v1");
    server
        .mock("GET", SOURCE)
        .with_status(302)
        .with_header("location", "/leak")
        .create();
    let leak = server.mock("GET", "/leak").expect(0).create();
    let error = call(
        &e,
        Some("home"),
        Action::Read {
            url: LINK.into(),
            out: Some(e.tmp.path().join("copy")),
        },
    )
    .unwrap_err();
    assert_eq!(error.to_string(), "artifact request failed (HTTP 302)");
    leak.assert();
}

#[test]
fn mismatched_profile_stops_before_publication() {
    let mut server = Server::new();
    let e = env(&server.url());
    e.stored("home", "u-home", HOUR);
    server
        .mock("GET", "/api/oauth/profile")
        .with_body(profile_body("u-work"))
        .create();
    let create = post(&mut server).expect(0).create();
    let result = call(
        &e,
        Some("home"),
        Action::Create {
            html: html(&e),
            icon: "code".into(),
        },
    );
    assert!(result.unwrap_err().to_string().contains("changed identity"));
    create.assert();
}

#[test]
fn missing_and_typed_pages_never_become_creates() {
    let mut server = Server::new();
    let e = setup(&mut server);
    let mut typed = row("mine");
    typed["plain_page"] = json!(false);
    server
        .mock("GET", LIST)
        .with_body(r#"{"artifacts":[]}"#)
        .create();
    server
        .mock("GET", LIST)
        .with_body(json!({"artifacts":[typed]}).to_string())
        .create();
    let create = post(&mut server).expect(0).create();
    for message in ["not found", "native editor"] {
        assert!(
            call(&e, Some("home"), update(&e))
                .unwrap_err()
                .to_string()
                .contains(message)
        );
    }
    create.assert();
}

#[test]
fn patch_does_not_restore_a_description_from_before_the_base_version() {
    let mut server = Server::new();
    let e = setup(&mut server);
    listing(&mut server, "mine");
    let mut current = row("mine");
    current["description"] = json!("concurrent edit");
    server
        .mock("GET", LIST)
        .with_body(json!({"artifacts":[current]}).to_string())
        .create();
    state(&mut server, "owner", "v1");
    state(&mut server, "owner", "v2");
    let patch = post(&mut server)
        .match_body(Matcher::PartialJson(
            json!({"description":"concurrent edit","baseVersion":"v1"}),
        ))
        .create();
    server
        .mock("GET", "/_f/v2/_src/index.html?__frame_t=asset%2Bsecret")
        .with_body("new")
        .create();
    call(&e, Some("home"), update(&e)).unwrap();
    patch.assert();
}

#[test]
fn verified_publish_reports_a_failed_owner_save_without_losing_the_url() {
    let mut server = Server::new();
    let e = setup(&mut server);
    state(&mut server, "owner", "v2");
    let create = post(&mut server).expect(1).create();
    server
        .mock("GET", "/_f/v2/_src/index.html?__frame_t=asset%2Bsecret")
        .with_body("new")
        .create();
    fs::create_dir(e.store.root().join(".artifacts.json")).unwrap();
    let result = call(
        &e,
        Some("home"),
        Action::Create {
            html: html(&e),
            icon: "code".into(),
        },
    )
    .unwrap();
    assert_eq!(result["url"], LINK);
    assert_eq!(result["version"], "v2");
    assert_eq!(result["owner_recorded"], false);
    create.assert();
}

#[test]
fn failed_owner_save_keeps_the_listing_and_download() {
    let mut server = Server::new();
    let e = setup(&mut server);
    fs::create_dir(e.store.root().join(".artifacts.json")).unwrap();
    server
        .mock(
            "GET",
            "/api/frame/artifacts?rel=mine&kind=page&sort=last_viewed&limit=25",
        )
        .with_body(json!({"artifacts":[row("mine")],"next_page_token":"next"}).to_string())
        .create();
    let list = call(
        &e,
        Some("home"),
        Action::List {
            scope: "mine".into(),
            limit: 25,
            page_token: None,
        },
    );
    listing(&mut server, "mine");
    state(&mut server, "owner", "v1");
    server.mock("GET", SOURCE).with_body("original").create();
    let out = e.tmp.path().join("download.html");
    let file = call(
        &e,
        Some("home"),
        Action::Read {
            url: LINK.into(),
            out: Some(out.clone()),
        },
    );
    assert_eq!(fs::read(&out).unwrap(), b"original");
    assert!(list.is_ok() && file.is_ok(), "{list:?} {file:?}");
    let list = list.unwrap();
    assert_eq!(list["artifacts"][0]["url"], LINK);
    assert_eq!(list["next_page_token"], "next");
    assert_eq!(list["owner_recorded"], false);
    assert_eq!(file.unwrap(), json!(out));
}

#[test]
fn unverified_create_returns_only_a_validated_recovery_link() {
    for fail_source in [false, true] {
        let mut server = Server::new();
        let e = setup(&mut server);
        let create = post(&mut server).expect(1).create();
        if fail_source {
            state(&mut server, "owner", "v2");
            server
                .mock("GET", "/_f/v2/_src/index.html?__frame_t=asset%2Bsecret")
                .with_status(403)
                .with_body("private")
                .create();
        } else {
            server
                .mock("GET", format!("/api/frame/read/{ID}").as_str())
                .with_status(503)
                .with_body("private")
                .create();
        }
        let err = call(
            &e,
            Some("home"),
            Action::Create {
                html: html(&e),
                icon: "code".into(),
            },
        )
        .unwrap_err();
        let message = format!("{err:#}");
        assert!(
            message.contains(&format!("https://claude.ai/artifact/{ID}")),
            "{message}"
        );
        assert!(!message.contains("secret") && !message.contains("private"));
        assert!(load(&e.store).owners.is_empty());
        create.assert();
    }
}

#[test]
fn invalid_deploy_identifier_is_never_printed() {
    let mut server = Server::new();
    let e = setup(&mut server);
    post(&mut server)
        .with_body(json!({"slug":"unexpected/private","version":"v2"}).to_string())
        .create();
    let err = call(
        &e,
        Some("home"),
        Action::Create {
            html: html(&e),
            icon: "code".into(),
        },
    )
    .unwrap_err();
    assert!(!format!("{err:#}").contains("private"));
}
