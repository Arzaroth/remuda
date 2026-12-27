//! The shipped binary against a throwaway home, its providers pointed at a
//! local mock. The mock knows the profile behind each signed-in token and
//! answers anything else with an error.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

struct Home {
    dir: tempfile::TempDir,
    api: std::cell::RefCell<mockito::ServerGuard>,
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
}

fn login(access: &str, refresh: &str) -> Value {
    json!({
        "accessToken": access,
        "refreshToken": refresh,
        "expiresAt": now_ms() + 5 * 3_600_000,
        "scopes": ["user:inference"],
        "subscriptionType": "max",
        "rateLimitTier": "default_claude_max_20x",
    })
}

fn account(uuid: &str) -> Value {
    json!({"accountUuid": uuid, "emailAddress": format!("{uuid}@example.com")})
}

fn write(path: &Path, v: &Value) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, serde_json::to_string_pretty(v).unwrap()).unwrap();
}

fn read(path: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// macOS's `security`, keeping each item as a file under `$HOME/keychain`,
/// and locked while `$HOME/keychain/.locked` exists.
const SECURITY: &str = r#"#!/bin/sh
dir="$HOME/keychain"
mkdir -p "$dir"
service() {
    while [ $# -gt 0 ]; do
        [ "$1" = -s ] && { printf '%s' "$2"; return; }
        shift
    done
}
case "$1" in
find-generic-password)
    s=$(service "$@")
    case " $* " in *" -w "*) [ -e "$dir/.locked" ] && exit 36; w=1 ;; esac
    [ -e "$dir/$s" ] || exit 44
    [ -n "$w" ] && { cat "$dir/$s"; echo; }
    exit 0 ;;
delete-generic-password)
    s=$(service "$@")
    [ -e "$dir/$s" ] || exit 44
    rm "$dir/$s" ;;
-i)
    [ -e "$dir/.locked" ] && exit 36
    IFS= read -r line
    s=$(printf '%s' "$line" | sed -n 's/^add-generic-password -U -a "[^"]*" -s "\([^"]*\)" -w ".*$/\1/p')
    [ -n "$s" ] || exit 1
    printf '%s' "$line" | sed -n 's/^add-generic-password -U -a "[^"]*" -s "[^"]*" -w "\(.*\)"$/\1/p' |
        sed 's/\\\(["\\]\)/\1/g' > "$dir/$s" ;;
*) exit 1 ;;
esac
"#;

impl Home {
    fn new() -> Self {
        let home = Home {
            dir: tempfile::tempdir().unwrap(),
            api: std::cell::RefCell::new(mockito::Server::new()),
        };
        let security = home.path("bin/security");
        std::fs::create_dir_all(security.parent().unwrap()).unwrap();
        std::fs::write(&security, SECURITY).unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&security, std::fs::Permissions::from_mode(0o755)).unwrap();
        home
    }

    fn keychain(&self) -> PathBuf {
        self.path("keychain/Claude Code-credentials")
    }

    fn path(&self, rel: &str) -> PathBuf {
        self.dir.path().join(rel)
    }

    fn creds(&self) -> PathBuf {
        self.path(".claude/.credentials.json")
    }

    fn config(&self) -> PathBuf {
        self.path(".claude.json")
    }

    fn sign_in(&self, access: &str, refresh: &str, uuid: &str) {
        self.api
            .borrow_mut()
            .mock("GET", "/api/oauth/profile")
            .match_header("authorization", format!("Bearer {access}").as_str())
            .with_body(
                json!({
                    "account": {"uuid": uuid, "email": format!("{uuid}@example.com")},
                    "organization": {"uuid": "o-1", "organization_type": "claude_max"},
                })
                .to_string(),
            )
            .create();
        write(
            &self.creds(),
            &json!({"claudeAiOauth": login(access, refresh), "mcpOAuth": {"srv": {"accessToken": "mcp"}}}),
        );
        write(
            &self.config(),
            &json!({"numStartups": 3, "oauthAccount": account(uuid)}),
        );
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_remuda"));
        cmd.args(args)
            .env_clear()
            .env("HOME", self.dir.path())
            .env("PATH", "/usr/bin:/bin")
            .env("REMUDA_TEST_CLAUDE_API", self.api.borrow().url())
            .env("REMUDA_TEST_OPENAI_API", self.api.borrow().url())
            .env("REMUDA_TEST_XAI_API", self.api.borrow().url())
            .env("REMUDA_TEST_KIMI_API", self.api.borrow().url())
            .env("REMUDA_TEST_CURSOR_API", self.api.borrow().url())
            .env("REMUDA_TEST_GOOGLE_API", self.api.borrow().url())
            .env("REMUDA_TEST_AGY", self.path("bin/agy"))
            .env("REMUDA_TEST_GH", self.path("bin/gh"))
            .env("REMUDA_TEST_SECURITY", self.path("bin/security"))
            .env("REMUDA_TEST_SYSTEMCTL", "/bin/false");
        // Coverage runs record the binary's own profile through this.
        if let Some(profile) = std::env::var_os("LLVM_PROFILE_FILE") {
            cmd.env("LLVM_PROFILE_FILE", profile);
        }
        cmd
    }

    fn run(&self, args: &[&str]) -> Output {
        self.command(args).output().unwrap()
    }

    fn ok(&self, args: &[&str]) -> String {
        let out = self.run(args);
        assert!(
            out.status.success(),
            "remuda {args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    }

    fn fails(&self, args: &[&str]) -> String {
        let out = self.run(args);
        assert!(!out.status.success(), "remuda {args:?} succeeded");
        String::from_utf8(out.stderr).unwrap()
    }
}

#[test]
fn proxy_https_generates_private_files_and_requires_explicit_rotation() {
    use std::os::unix::fs::PermissionsExt;
    let home = Home::new();
    home.ok(&["watch"]);
    let args = [
        "proxy-https",
        "--self-signed",
        "--public-url",
        "https://[::1]:8317",
    ];
    let show = ["proxy-https", "--show"];
    home.fails(&show);
    let output = home.ok(&args);
    let line = output
        .lines()
        .find(|line| line.starts_with("Pairing details: "))
        .unwrap();
    let details = line.strip_prefix("Pairing details: ").unwrap();
    let pin = details.strip_prefix("https://[::1]:8317#sha256=").unwrap();
    assert_eq!(pin.len(), 64);
    assert!(!output.contains("PRIVATE KEY"));
    let file = home.path(".local/share/remuda/credentials/.proxy.local.json");
    let local = read(&file);
    assert_eq!(local["httpsLan"], false);
    for field in ["key", "certificate"] {
        let path = Path::new(local["https"][field].as_str().unwrap());
        assert_eq!(
            std::fs::metadata(path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    home.fails(&args);
    home.fails(&[
        "proxy-https",
        "--self-signed",
        "--replace",
        "--public-url",
        "http://bad.example",
    ]);
    assert!(home.ok(&show).contains(details));
    assert!(
        home.fails(&["watch", "add", details, "--fingerprint", pin])
            .contains("only once")
    );
    let replaced = home.ok(&[args[0], args[1], args[2], args[3], "--replace"]);
    assert!(!replaced.contains(pin));
    home.ok(&["proxy-https", "--off"]);
    home.fails(&show);
}

#[test]
fn proxy_https_rotation_reuses_the_saved_origin_until_overridden() {
    use rustls::pki_types::pem::PemObject;
    let home = Home::new();
    home.ok(&["watch"]);
    let generate = ["proxy-https", "--self-signed"];
    let rotate = [generate[0], generate[1], "--replace"];
    let original = "https://desk.example:9393";
    let first = home.ok(&[generate[0], generate[1], "--public-url", original]);
    let second = home.ok(&rotate);
    assert!(second.contains(&format!("Pairing details: {original}#sha256=")));
    let pin = first
        .lines()
        .find(|line| line.starts_with("SHA-256 fingerprint:"))
        .unwrap();
    assert!(!second.contains(pin));
    let local = read(&home.path(".local/share/remuda/credentials/.proxy.local.json"));
    assert_eq!(local["publicUrl"], original);
    let path = Path::new(local["https"]["certificate"].as_str().unwrap());
    let cert = std::fs::read(path).unwrap();
    let leaf = rustls::pki_types::CertificateDer::from_pem_slice(&cert).unwrap();
    let parsed = rustls::server::ParsedCertificate::try_from(&leaf).unwrap();
    rustls::client::verify_server_name(&parsed, &"desk.example".try_into().unwrap()).unwrap();
    let third = home.ok(&[
        rotate[0],
        rotate[1],
        rotate[2],
        "--public-url",
        "https://new.example:8443",
    ]);
    assert!(third.contains("Proxy URL: https://new.example:8443"));
}

#[test]
fn proxy_https_show_reports_invalid_dates_without_offering_pairing() {
    let home = Home::new();
    home.ok(&["watch"]);
    home.ok(&[
        "proxy-https",
        "--self-signed",
        "--public-url",
        "https://desk.example:8317",
    ]);
    let local = read(&home.path(".local/share/remuda/credentials/.proxy.local.json"));
    let cert_path = local["https"]["certificate"].as_str().unwrap();
    let key_path = local["https"]["key"].as_str().unwrap();
    for (year, problem) in [(2001, "expired"), (2080, "not valid yet")] {
        let mut params = rcgen::CertificateParams::new(vec!["desk.example".into()]).unwrap();
        params.not_before = rcgen::date_time_ymd(year, 1, 1);
        params.not_after = rcgen::date_time_ymd(year, 12, 31);
        let key = rcgen::KeyPair::generate().unwrap();
        let cert = params.self_signed(&key).unwrap();
        std::fs::write(cert_path, cert.pem()).unwrap();
        std::fs::write(key_path, key.serialize_pem()).unwrap();
        let shown = home.ok(&["proxy-https", "--show"]);
        let fingerprint = inferfolio::credentials::digest(cert.der());
        assert!(shown.contains(&format!("SHA-256 fingerprint: {fingerprint}")));
        assert!(shown.contains(&format!("Expires: {year}-12-31T00:00:00Z")));
        assert!(shown.contains(problem));
        assert!(!shown.contains("Pairing details:"));
        assert!(
            home.fails(&["proxy-https", "--cert", cert_path, "--key", key_path])
                .contains(problem)
        );
    }
}

#[test]
fn proxy_https_keeps_older_listeners_local_and_rejects_bad_updates() {
    let home = Home::new();
    let file = home.path(".local/share/remuda/credentials/.proxy.json");
    write(&file, &json!({"enabled": true, "lan": true, "port": 8787}));
    let pair = rcgen::generate_simple_self_signed(vec!["proxy.example".into()]).unwrap();
    let cert = home.path("chain.pem");
    let key = home.path("private.pem");
    std::fs::write(&cert, pair.cert.pem()).unwrap();
    std::fs::write(&key, pair.signing_key.serialize_pem()).unwrap();
    let args = [
        "proxy-https",
        "--cert",
        cert.to_str().unwrap(),
        "--key",
        key.to_str().unwrap(),
    ];
    home.fails(&["proxy-https"]);
    home.fails(&args[..3]);
    home.ok(&args);
    let settings = file.with_extension("local.json");
    let secure = read(&settings);
    assert_eq!(read(&file)["lan"], false);
    assert_eq!(secure["httpsLan"], true);
    assert_eq!(secure["https"]["certificate"], cert.to_str().unwrap());
    assert_eq!(secure["https"]["key"], key.to_str().unwrap());
    home.fails(&["proxy-https", "--public-url", "http://proxy.example"]);
    let other = rcgen::generate_simple_self_signed(vec!["proxy.example".into()]).unwrap();
    std::fs::write(&key, other.signing_key.serialize_pem()).unwrap();
    home.fails(&args);
    assert_eq!(read(&settings), secure);
    home.ok(&["proxy-https", "--off"]);
    let local = read(&file);
    assert_eq!(local["lan"], false);
    assert_eq!(local["port"], 8787);
    assert!(read(&settings).get("httpsLan").is_none());
    assert!(read(&settings).get("https").is_none());
    home.ok(&["proxy-https", "--public-url", "https://proxy.example/"]);
    assert_eq!(read(&settings)["publicUrl"], "https://proxy.example");
    home.ok(&["proxy-https", "--off"]);
    assert!(read(&settings).get("publicUrl").is_none());
}

#[test]
fn two_accounts_imported_switched_and_removed() {
    let home = Home::new();
    let store = home.path(".local/share/remuda/credentials/claude");

    home.sign_in("a-work", "r-work", "u-work");
    assert_eq!(
        home.ok(&["import", "work"]),
        "stored claude/work (u-work@example.com, ultra)\n"
    );
    assert!(store.join("work.json").exists());
    assert!(
        home.fails(&["import", "again"])
            .contains("already stored as work")
    );

    home.sign_in("a-perso", "r-perso", "u-perso");
    assert!(
        home.ok(&["ls"])
            .contains("u-perso@example.com, which is not stored")
    );
    home.ok(&["import", "perso"]);
    let ls = home.ok(&["ls"]);
    assert!(ls.contains("* perso"), "{ls}");
    assert!(ls.contains("  work "), "{ls}");
    assert!(ls.contains("ultra"), "{ls}");

    assert_eq!(
        home.ok(&["use", "work"]),
        "switched Claude Code to work (u-work@example.com)\n"
    );
    let creds = read(&home.creds());
    assert_eq!(creds["claudeAiOauth"]["refreshToken"], "r-work");
    assert_eq!(creds["mcpOAuth"]["srv"]["accessToken"], "mcp");
    let config = read(&home.config());
    assert_eq!(config["oauthAccount"]["accountUuid"], "u-work");
    assert_eq!(config["numStartups"], 3);
    assert!(home.ok(&["use", "work"]).contains("already active"));

    let listed: Value = serde_json::from_str(&home.ok(&["ls", "--json"])).unwrap();
    let active: Vec<&str> = listed["credentials"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["active"] == true)
        .map(|c| c["name"].as_str().unwrap())
        .collect();
    assert_eq!(active, ["work"]);

    assert_eq!(home.ok(&["refresh"]), "");
    home.ok(&["label", "work", "Job"]);
    assert!(home.ok(&["ls"]).contains("* work (Job)"));
    home.ok(&["rename", "claude/perso", "home"]);
    home.ok(&["rename", "home", "perso"]);
    assert!(home.fails(&["rm", "work"]).contains("is active"));
    assert_eq!(home.ok(&["rm", "perso"]), "removed claude/perso\n");
    assert!(!store.join("perso.meta.json").exists());
    assert!(
        home.fails(&["use", "perso"])
            .contains("no credential named perso")
    );

    let log = home.ok(&["log"]);
    let kinds: Vec<&str> = log
        .lines()
        .map(|l| l.split_whitespace().nth(2).unwrap_or_default())
        .collect();
    assert_eq!(
        kinds,
        ["store", "store", "switch", "store", "store", "store"],
        "{log}"
    );
    assert!(
        log.contains("switched Claude Code to work (u-work@example.com)  [cli]"),
        "{log}"
    );
    assert_eq!(home.ok(&["log", "work", "-n", "1"]).lines().count(), 1);
    assert!(home.fails(&["log", "-n", "0"]).contains("0"));
    let listed: Value = serde_json::from_str(&home.ok(&["log", "--json", "perso"])).unwrap();
    assert_eq!(listed.as_array().unwrap().len(), 3);
    assert!(
        !std::fs::read_to_string(home.path(".local/share/remuda/credentials/.log.jsonl"))
            .unwrap()
            .contains("r-work")
    );
}

#[test]
fn signout_leaves_the_cli_with_no_login_until_one_is_used() {
    let home = Home::new();
    home.sign_in("a-work", "r-work", "u-work");
    home.ok(&["import", "work"]);

    assert_eq!(
        home.ok(&["signout", "claude"]),
        "signed Claude Code out of work\n"
    );
    let creds = read(&home.creds());
    assert!(creds.get("claudeAiOauth").is_none());
    assert_eq!(creds["mcpOAuth"]["srv"]["accessToken"], "mcp");
    assert!(read(&home.config()).get("oauthAccount").is_none());
    assert!(home.ok(&["ls"]).contains("signed out"));
    assert!(
        home.ok(&["signout", "claude"])
            .contains("already signed out")
    );

    home.ok(&["use", "work"]);
    assert_eq!(
        read(&home.creds())["claudeAiOauth"]["refreshToken"],
        "r-work"
    );
}

#[test]
fn a_login_nobody_stored_is_not_switched_away_from_unless_discarded() {
    let home = Home::new();
    home.sign_in("a-work", "r-work", "u-work");
    home.ok(&["import", "work"]);
    home.sign_in("a-new", "r-new", "u-new");

    let err = home.fails(&["use", "work"]);
    assert!(
        err.contains("u-new@example.com) is not in the store"),
        "{err}"
    );
    assert_eq!(
        read(&home.creds())["claudeAiOauth"]["refreshToken"],
        "r-new"
    );

    home.ok(&["use", "work", "--discard"]);
    assert_eq!(
        read(&home.creds())["claudeAiOauth"]["refreshToken"],
        "r-work"
    );
}

#[test]
fn the_store_and_claude_code_follow_their_environment_variables() {
    let home = Home::new();
    let claude_dir = home.path("elsewhere");
    write(
        &claude_dir.join(".credentials.json"),
        &json!({"claudeAiOauth": login("a", "r")}),
    );
    write(
        &claude_dir.join(".claude.json"),
        &json!({"oauthAccount": account("u-cfg")}),
    );
    let xdg = home.path("xdg");
    let explicit = home.path("explicit");

    let run = |extra: &[(&str, &Path)], name: &str| {
        let mut cmd = home.command(&["import", name]);
        cmd.env("CLAUDE_CONFIG_DIR", &claude_dir);
        for (k, v) in extra {
            cmd.env(k, v);
        }
        let out = cmd.output().unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    };

    run(&[("XDG_DATA_HOME", &xdg)], "a");
    assert!(xdg.join("remuda/credentials/claude/a.json").exists());

    run(&[("REMUDA_STORE", &explicit), ("XDG_DATA_HOME", &xdg)], "b");
    assert!(explicit.join("claude/b.json").exists());
    assert!(!home.path(".claude/.credentials.json").exists());
}

#[test]
fn a_mac_switches_the_keychain_item_and_keeps_its_mcp_tokens() {
    let home = Home::new();
    home.sign_in("a-work", "r-work", "u-work");
    home.ok(&["import", "work"]);
    home.sign_in("a-perso", "r-perso", "u-perso");
    std::fs::create_dir_all(home.keychain().parent().unwrap()).unwrap();
    std::fs::rename(home.creds(), home.keychain()).unwrap();
    assert!(
        home.ok(&["ls"])
            .contains("u-perso@example.com, which is not stored")
    );
    home.ok(&["import", "perso"]);

    home.ok(&["use", "work"]);
    let item = read(&home.keychain());
    assert_eq!(item["claudeAiOauth"]["refreshToken"], "r-work");
    assert_eq!(item["mcpOAuth"]["srv"]["accessToken"], "mcp");
    assert!(!home.creds().exists());
    assert_eq!(
        read(&home.config())["oauthAccount"]["accountUuid"],
        "u-work"
    );
    assert!(home.ok(&["ls"]).contains("* work"));
    assert!(!home.path(".claude/.storage-write.lock").exists());
}

#[test]
fn a_locked_keychain_holding_the_login_says_how_to_unlock_it() {
    let home = Home::new();
    home.sign_in("a-work", "r-work", "u-work");
    home.ok(&["import", "work"]);
    std::fs::create_dir_all(home.keychain().parent().unwrap()).unwrap();
    std::fs::rename(home.creds(), home.keychain()).unwrap();
    std::fs::write(home.path("keychain/.locked"), "").unwrap();
    let err = home.fails(&["use", "work"]);
    assert!(err.contains("security unlock-keychain"), "{err}");
    assert!(!home.path(".claude/.storage-write.lock").exists());

    std::fs::remove_file(home.keychain()).unwrap();
    home.sign_in("a-perso", "r-perso", "u-perso");
    home.ok(&["import", "perso"]);
    home.ok(&["use", "work"]);
    assert_eq!(
        read(&home.creds())["claudeAiOauth"]["refreshToken"],
        "r-work"
    );
    assert!(!home.keychain().exists());
}

#[test]
fn a_bad_name_is_refused_before_anything_is_written() {
    let home = Home::new();
    home.sign_in("a", "r", "u");
    assert!(
        home.fails(&["import", "../evil"])
            .contains("not a usable name")
    );
    assert!(!home.path(".local/share/evil.json").exists());
}

#[test]
fn a_corrupt_config_is_reported_not_overwritten() {
    let home = Home::new();
    home.sign_in("a-work", "r-work", "u-work");
    home.ok(&["import", "work"]);
    home.sign_in("a-perso", "r-perso", "u-perso");
    home.ok(&["import", "perso"]);
    std::fs::write(home.config(), "{ not json").unwrap();

    let err = home.fails(&["use", "work"]);
    assert!(err.contains(".claude.json is not valid JSON"), "{err}");
    assert_eq!(
        std::fs::read_to_string(home.config()).unwrap(),
        "{ not json"
    );
}

fn jwt(claims: Value) -> String {
    use base64::Engine;
    let enc = |v: &Value| base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(v.to_string());
    format!("{}.{}.sig", enc(&json!({"alg": "none"})), enc(&claims))
}

fn codex_auth(account: &str, refresh: &str) -> Value {
    json!({
        "OPENAI_API_KEY": null,
        "auth_mode": "chatgpt",
        "tokens": {
            "id_token": jwt(json!({
                "email": format!("{account}@example.com"),
                "https://api.openai.com/auth": {"chatgpt_account_id": account, "chatgpt_plan_type": "plus"},
            })),
            "access_token": jwt(json!({
                "exp": now_ms() / 1000 + 86_400,
                "https://api.openai.com/auth": {"chatgpt_account_user_id": account},
            })),
            "refresh_token": refresh,
            "account_id": account,
        },
    })
}

#[test]
fn codex_logins_live_beside_claude_ones() {
    let home = Home::new();
    let auth = home.path(".codex/auth.json");
    home.sign_in("a-work", "r-work", "u-work");
    home.ok(&["import", "work"]);

    write(&auth, &codex_auth("acct-work", "cr-work"));
    assert_eq!(
        home.ok(&["import", "-p", "codex", "work"]),
        "stored codex/work (acct-work@example.com, plus)\n"
    );
    write(&auth, &codex_auth("acct-perso", "cr-perso"));
    home.ok(&["import", "--provider", "codex", "perso"]);

    let ls = home.ok(&["ls"]);
    assert!(ls.contains("Claude Code\n* work"), "{ls}");
    assert!(ls.contains("Codex\n* perso"), "{ls}");
    assert!(ls.contains("plus"), "{ls}");

    let err = home.fails(&["use", "work"]);
    assert!(err.contains("claude/work, codex/work"), "{err}");
    assert_eq!(
        home.ok(&["use", "codex/work"]),
        "switched Codex to work (acct-work@example.com)\n"
    );
    assert_eq!(read(&auth)["tokens"]["refresh_token"], "cr-work");
    assert_eq!(
        read(&home.creds())["claudeAiOauth"]["refreshToken"],
        "r-work"
    );
    assert!(
        home.fails(&["import", "-p", "gemini", "x"])
            .contains("gemini")
    );
}

#[test]
fn only_import_and_login_start_a_missing_store() {
    use std::os::unix::fs::PermissionsExt;
    let home = Home::new();
    let store = home.path(".local/share/remuda/credentials");
    home.sign_in("a-work", "r-work", "u-work");

    for (args, doing) in [
        (&["ls"][..], "not listing"),
        (&["use", "work"], "not switching"),
        (&["refresh"], "not refreshing"),
        (&["label", "work", "x"], "not labelling"),
        (&["rename", "work", "job"], "not renaming"),
        (&["rm", "work"], "not removing"),
        (&["log"], "not reading the log"),
        (&["serve", "--no-browser", "--port", "0"], "not serving"),
    ] {
        let err = home.fails(args);
        assert!(
            err.contains(&format!("{doing}: there is no store")),
            "{err}"
        );
        assert!(err.contains("`remuda import`"), "{err}");
    }
    assert!(!home.path(".local/share/remuda").exists());

    let fresh = home
        .command(&["import", "work"])
        .env("INVOCATION_ID", "abc")
        .output()
        .unwrap();
    assert!(
        fresh.status.success(),
        "{}",
        String::from_utf8_lossy(&fresh.stderr)
    );
    assert!(store.join(".dirs.json").exists());
    std::fs::remove_dir_all(home.path(".local/share/remuda")).unwrap();

    let mut login = home.command(&["login", "perso", "--no-browser", "--paste"]);
    login.stdin(std::process::Stdio::null());
    let _ = login.output().unwrap();
    let mode = std::fs::metadata(&store).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o700);
    std::fs::remove_dir_all(home.path(".local/share/remuda")).unwrap();

    home.ok(&["import", "work"]);
    let mode = std::fs::metadata(&store).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o700);
    assert!(store.join("claude/work.json").exists());
    assert!(store.join(".dirs.json").exists());
}

#[test]
fn claude_signs_in_by_pasting_over_ssh_unless_told_otherwise() {
    let home = Home::new();
    let out = home
        .command(&["login", "perso", "--no-browser"])
        .env("SSH_CONNECTION", "10.0.0.2 50000 10.0.0.1 22")
        .env("DISPLAY", ":0")
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let said = String::from_utf8(out.stdout).unwrap();
    assert!(said.contains("in any browser:"), "{said}");
    assert!(said.contains("Paste the code"), "{said}");

    let both = home.fails(&["login", "perso", "--paste", "--no-paste"]);
    assert!(both.contains("cannot be used with"), "{both}");
}

#[test]
fn codex_signs_in_by_device_code_over_ssh() {
    let home = Home::new();
    let usercode = home
        .api
        .borrow_mut()
        .mock("POST", "/api/accounts/deviceauth/usercode")
        .with_body(
            json!({"device_auth_id": "da-1", "user_code": "WXYZ-9876", "interval": 1}).to_string(),
        )
        .create();
    home.api
        .borrow_mut()
        .mock("POST", "/api/accounts/deviceauth/token")
        .with_status(400)
        .with_body("denied")
        .create();
    let out = home
        .command(&["login", "perso", "-p", "codex", "--no-browser"])
        .env("SSH_CONNECTION", "10.0.0.2 50000 10.0.0.1 22")
        .env("DISPLAY", ":0")
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    usercode.assert();
    let said = String::from_utf8(out.stdout).unwrap();
    assert!(said.contains("in any browser:"), "{said}");
    assert!(said.contains("/codex/device"), "{said}");
    assert!(said.contains("Enter the code WXYZ-9876 there."), "{said}");
}

#[cfg(target_os = "linux")]
#[test]
fn a_service_started_before_the_desktop_opens_sign_ins_on_its_display() {
    use std::os::unix::fs::PermissionsExt;
    let home = Home::new();
    let script = |name: &str, body: &str| {
        let path = home.path(&format!("bin/{name}"));
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    };
    script(
        "brave",
        r#"printf '%s %s\n' "$WAYLAND_DISPLAY" "$1" > "$HOME/.opened" && mv "$HOME/.opened" "$HOME/opened""#,
    );
    let manager = script(
        "systemctl",
        r#"[ "$*" = "--user show-environment" ] && printf 'HOME=/h\nWAYLAND_DISPLAY=wayland-1\n'"#,
    );
    let login = |service: bool| {
        let mut cmd = home.command(&["login", "perso", "--browser", "brave"]);
        cmd.env(
            "PATH",
            format!("{}:/usr/bin:/bin", home.path("bin").display()),
        )
        .env("REMUDA_TEST_SYSTEMCTL", &manager)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
        if service {
            cmd.env("REMUDA_SERVICE", "1");
        }
        let mut child = cmd.spawn().unwrap();
        std::io::Write::write_all(&mut child.stdin.take().unwrap(), b"\n").unwrap();
        String::from_utf8(child.wait_with_output().unwrap().stdout).unwrap()
    };

    let said = login(true);
    assert!(
        said.contains("press Enter to open it in a private window of Brave"),
        "{said}"
    );
    assert!(
        said.contains("Opened it in a private window of Brave."),
        "{said}"
    );
    let opened = home.path("opened");
    let started = std::time::Instant::now();
    while !opened.exists() && started.elapsed() < std::time::Duration::from_secs(5) {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let seen = std::fs::read_to_string(&opened).unwrap();
    assert!(seen.starts_with("wayland-1 --incognito"), "{seen}");

    let cgroup = std::fs::read_to_string("/proc/self/cgroup").unwrap_or_default();
    let in_remuda_unit = cgroup.lines().any(|line| {
        let unit = line.rsplit('/').next().unwrap_or_default();
        unit.starts_with("remuda-") && unit.ends_with(".service")
    });
    if !in_remuda_unit {
        let said = login(false);
        assert!(!said.contains("press Enter"), "{said}");
    }
}

#[test]
fn auto_says_where_it_would_move_a_cli_and_moves_nothing() {
    let home = Home::new();
    home.sign_in("a-work", "r-work", "u-work");
    home.ok(&["import", "work"]);
    home.sign_in("a-perso", "r-perso", "u-perso");
    home.ok(&["import", "perso"]);
    assert!(
        home.ok(&["auto"])
            .starts_with("auto mode is set up for no CLI")
    );

    std::fs::create_dir_all(home.path(".config/remuda")).unwrap();
    std::fs::write(
        home.path(".config/remuda/config.toml"),
        "[auto.claude]\nlogins = [\"work\", \"perso\"]\n",
    )
    .unwrap();
    let window = |used: u64| json!({"primary": {"usedPercent": used, "windowMinutes": 300}});
    write(
        &home.path(".local/state/tokengauge/tokengauge-usage.json"),
        &json!({
            "meta": {"schemaVersion": 2, "updatedAtMs": now_ms()},
            "payloads": [
                {"provider": "claude", "credential": "work", "usage": window(20)},
                {"provider": "claude", "credential": "perso", "usage": window(100)},
            ],
        }),
    );

    let out = home.ok(&["auto"]);

    assert!(
        out.starts_with("Claude Code: auto mode off, no rule in force\n"),
        "{out}"
    );
    assert!(out.contains("perso"), "{out}");
    assert!(
        out.ends_with("  would switch to work: perso's 5 hours limit maxed\n"),
        "{out}"
    );
    assert_eq!(
        read(&home.creds())["claudeAiOauth"]["refreshToken"],
        "r-perso"
    );

    std::fs::write(
        home.path(".config/remuda/config.toml"),
        "[warm]\nclaude = [\"work\"]\n",
    )
    .unwrap();
    assert_eq!(
        home.ok(&["auto"]),
        "keep warm claude/work: its 5-hour window is closed; remuda serve opens it\n"
    );
}

#[test]
fn doctor_checks_the_setup_and_fails_on_what_is_broken() {
    let home = Home::new();
    home.sign_in("a-work", "r-work", "u-work");
    home.ok(&["import", "work"]);
    let nothing = home.path("empty-bin");
    std::fs::create_dir_all(&nothing).unwrap();
    let doctor = |args: &[&str]| {
        home.command(args)
            .env("PATH", &nothing)
            .current_dir(home.path(""))
            .output()
            .unwrap()
    };

    let out = doctor(&["doctor"]);
    assert!(out.status.success());
    let out = String::from_utf8(out.stdout).unwrap();
    assert!(out.contains("info  remuda serve "), "{out}");
    assert!(out.contains("1 stored, all verified"), "{out}");
    assert!(!out.contains("Claude Code version"), "{out}");

    std::fs::create_dir_all(home.path(".config/remuda")).unwrap();
    std::fs::write(
        home.path(".config/remuda/config.toml"),
        "[auto.claude]\nenabled = true\nlogins = [\"work\"]\n",
    )
    .unwrap();
    let out = doctor(&["doctor"]);
    assert!(!out.status.success());
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(
        stdout.contains("not running, so auto mode does nothing"),
        "{stdout}"
    );
    assert!(
        String::from_utf8(out.stderr)
            .unwrap()
            .contains("1 vital(s) failing")
    );

    let out = doctor(&["doctor", "--json"]);
    assert!(!out.status.success());
    let vitals: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(vitals[0]["id"], "serve");
    assert_eq!(vitals[0]["level"], "bad");
}

#[test]
fn completions_cover_every_command() {
    let home = Home::new();
    let zsh = home.ok(&["completions", "zsh"]);
    for command in [
        "import",
        "login",
        "use",
        "label",
        "rename",
        "auto",
        "doctor",
        "log",
        "run",
        "pin",
        "shell-init",
        "serve",
        "open",
        "--update",
        "--check-update",
    ] {
        assert!(zsh.contains(command), "zsh completions miss {command}");
    }
    assert!(home.ok(&["completions", "bash"]).contains("_remuda"));
    assert!(home.fails(&["completions", "tcsh"]).contains("tcsh"));
}

#[test]
fn plain_remuda_shows_the_logins_and_which_one_is_in_use() {
    let home = Home::new();
    assert_eq!(
        home.ok(&[]),
        "no logins yet: `remuda login <name> [-p <cli>]` signs one in, `remuda import <name>` keeps the one a CLI uses\n"
    );

    home.sign_in("a-work", "r-work", "u-work");
    home.ok(&["import", "work"]);
    home.sign_in("a-perso", "r-perso", "u-perso");
    home.ok(&["import", "perso"]);

    let table = home.ok(&[]);
    let lines: Vec<&str> = table.lines().collect();
    assert_eq!(lines[0], "cli     login  in use  kept fresh", "{table}");
    assert!(lines[1].starts_with("claude  perso  ●"), "{table}");
    assert!(lines[1].ends_with("just now"), "{table}");
    assert!(lines[2].starts_with("claude  work         "), "{table}");
    assert!(
        !table.contains('\x1b'),
        "piped output has no colour: {table:?}"
    );
}

#[test]
fn updating_is_a_flag_as_in_tokengauge_and_tailgauge() {
    let home = Home::new();
    assert!(home.fails(&["update"]).contains("unrecognized subcommand"));
    assert!(home.fails(&["--update", "ls"]).contains("cannot be used"));
    assert!(
        home.fails(&["--update", "--check-update"])
            .contains("cannot be used")
    );
}

#[test]
fn remote_login_sends_only_the_code_and_never_touches_the_local_login() {
    use std::io::Write;
    use std::process::Stdio;
    let home = Home::new();
    home.sign_in("local-access", "local-refresh", "local-account");
    let before = read(&home.creds());
    let mut server = mockito::Server::new();
    let file = home.path(".local/share/remuda/credentials/.watch.json");
    write(
        &file,
        &json!({"box":{"origin":server.url(),"key":"rmd-test","delivered":{},"updated":1,"logins":[],"offline":false}}),
    );
    let begin = server.mock("POST","/remuda/v1/login")
        .match_header("authorization","Bearer rmd-test")
        .match_body(mockito::Matcher::Json(json!({"action":"begin","provider":"claude","name":"work"})))
        .with_body(json!({"url":"https://claude.com/cai/oauth/authorize?state=s","id":"ticket","needsCode":true}).to_string())
        .expect(1).create();
    let finish = server
        .mock("POST", "/remuda/v1/login")
        .match_header("authorization", "Bearer rmd-test")
        .match_body(mockito::Matcher::Json(
            json!({"action":"finish","id":"ticket","code":"private-code"}),
        ))
        .with_body(r#"{"renewed":true}"#)
        .expect(1)
        .create();
    let fresh = server
        .mock("GET", "/remuda/v1/logins")
        .with_body(r#"{"logins":[]}"#)
        .expect(1)
        .create();
    home.fails(&["login", "--on", "box", "work", "--force"]);
    let mut child = home
        .command(&["login", "--on", "box", "work", "--no-browser"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"private-code\n")
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success(), "{output:?}");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(text.contains("Signed in to claude/work on box"));
    for secret in ["private-code", "rmd-test", "local-refresh", "ticket"] {
        assert!(!text.contains(secret));
    }
    assert_eq!(read(&home.creds()), before);
    assert!(!file.parent().unwrap().join("claude/work.json").exists());
    begin.assert();
    finish.assert();
    fresh.assert();
}

#[test]
fn watch_checks_two_machines_with_private_keys_and_recovers_from_refusal() {
    use std::io::Write;
    use std::os::unix::fs::PermissionsExt;
    use std::process::Stdio;
    let home = Home::new();
    let mut a = mockito::Server::new();
    let mut b = mockito::Server::new();
    let state = json!({"logins":[{"provider":"claude","name":"work","state":"needsSignIn","refreshTokenExpiresAt":null}]});
    let first = a
        .mock("GET", "/remuda/v1/logins")
        .match_header("authorization", "Bearer rmd-one")
        .with_body(state.to_string())
        .expect(2)
        .create();
    let second = b
        .mock("GET", "/remuda/v1/logins")
        .match_header("authorization", "Bearer rmd-two")
        .with_body(state.to_string())
        .expect(4)
        .create();
    let add = |mut command: Command, input: &[u8]| {
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(input).unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success(), "{out:?}");
        assert!(!String::from_utf8_lossy(&out.stdout).contains("rmd-"));
        assert!(!String::from_utf8_lossy(&out.stderr).contains("rmd-"));
    };
    add(
        home.command(&["watch", "add", &a.url(), "--name", "one"]),
        b"rmd-one\n",
    );
    let mut from_env = home.command(&["watch", "add", "--name", "two"]);
    from_env
        .env("OPENAI_BASE_URL", format!("{}/v1", b.url()))
        .env("OPENAI_API_KEY", "rmd-two");
    add(from_env, b"y\n");
    let path = home.path(".local/share/remuda/credentials/.watch.json");
    assert_eq!(
        std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    let list = home.ok(&["watch"]);
    assert!(list.contains("one  http") && list.contains("two  http"));
    assert_eq!(list.matches("claude/work  needs sign-in").count(), 2);
    assert!(!list.contains("rmd-"));
    first.assert();
    first.remove();
    let refused = a
        .mock("GET", "/remuda/v1/logins")
        .with_status(401)
        .with_body("rmd-never-echo-this")
        .expect(1)
        .create();
    let out = home.run(&["watch"]);
    assert!(!out.status.success());
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(text.contains("proxy refused this key"));
    assert!(!text.contains("rmd-"));
    assert_eq!(text.matches("claude/work").count(), 1);
    refused.assert();
    home.ok(&["watch", "remove", "one"]);
    assert!(!std::fs::read_to_string(path).unwrap().contains("rmd-one"));
    home.ok(&["refresh", "--scheduled"]);
    second.assert();
}

#[test]
fn scheduled_sign_in_notifications_do_not_need_the_page_or_tokengauge() {
    use std::os::unix::fs::PermissionsExt;
    let home = Home::new();
    home.sign_in("secret-access", "secret-refresh", "u-work");
    let mut creds = read(&home.creds());
    creds["claudeAiOauth"]["refreshTokenExpiresAt"] = json!(now_ms() + 2 * 86_400_000);
    write(&home.creds(), &creds);
    home.ok(&["import", "work"]);
    let notifier = home.path("bin/desktop");
    std::fs::write(
        &notifier,
        r#"#!/bin/sh
printf '%s\n' "$@" >> "$HOME/notified"
"#,
    )
    .unwrap();
    std::fs::set_permissions(&notifier, std::fs::Permissions::from_mode(0o755)).unwrap();
    let run = |args: &[&str]| {
        let output = home
            .command(args)
            .env("REMUDA_TEST_NOTIFY", &notifier)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
    };
    run(&["refresh"]);
    assert!(!home.path("notified").exists());
    run(&["refresh", "--scheduled"]);
    run(&["refresh", "--scheduled"]);
    let sent = std::fs::read_to_string(home.path("notified")).unwrap();
    assert_eq!(
        sent.matches("claude/work sign-in ends within 3 days")
            .count(),
        1
    );
    assert!(sent.contains("remuda login work"));
    assert!(!sent.contains("secret-"));
    assert!(!sent.contains("@example.com"));
}

#[test]
fn the_scheduled_refresh_stops_where_the_shell_looked_elsewhere() {
    let home = Home::new();
    let elsewhere = home.path("work-claude");
    let run = |args: &[&str], envs: &[(&str, &Path)]| {
        let mut cmd = home.command(args);
        for (k, v) in envs {
            cmd.env(k, v);
        }
        cmd.output().unwrap()
    };
    let stderr = |out: &Output| String::from_utf8_lossy(&out.stderr).into_owned();

    let out = run(&["refresh", "--scheduled"], &[]);
    assert!(!out.status.success());
    assert!(
        stderr(&out).contains("there is no store"),
        "{}",
        stderr(&out)
    );
    assert!(!home.path(".local/share/remuda").exists());

    home.sign_in("a-work", "r-work", "u-work");
    home.ok(&["import", "work"]);
    std::fs::remove_file(home.path(".local/share/remuda/credentials/.dirs.json")).unwrap();
    let out = run(&["refresh", "--scheduled"], &[]);
    assert!(!out.status.success());
    assert!(
        stderr(&out).contains("run `remuda ls` once"),
        "{}",
        stderr(&out)
    );
    let last_run = home.path(".local/share/remuda/credentials/.last-refresh.json");
    let run_record = read(&last_run);
    assert_eq!(run_record["refreshed"], json!([]), "{run_record}");
    assert!(
        run_record["problems"][0]
            .as_str()
            .unwrap()
            .contains("run `remuda ls` once"),
        "{run_record}"
    );

    assert!(
        run(&["ls"], &[("CLAUDE_CONFIG_DIR", &elsewhere)])
            .status
            .success()
    );
    let out = run(&["refresh", "--scheduled"], &[]);
    assert!(!out.status.success());
    assert!(
        stderr(&out).contains("claude: not refreshing"),
        "{}",
        stderr(&out)
    );
    assert!(stderr(&out).contains("work-claude"), "{}", stderr(&out));
    assert!(
        !stderr(&out).contains("codex: not refreshing"),
        "{}",
        stderr(&out)
    );

    let out = run(
        &["refresh", "--scheduled"],
        &[("CLAUDE_CONFIG_DIR", &elsewhere)],
    );
    assert!(out.status.success(), "{}", stderr(&out));
    let out = run(&["refresh", "--scheduled", "work"], &[]);
    assert!(
        stderr(&out).contains("not refreshing work: its CLI was skipped"),
        "{}",
        stderr(&out)
    );
    assert!(
        read(&last_run)["problems"]
            .to_string()
            .contains("not refreshing work: its CLI was skipped"),
        "{}",
        read(&last_run)
    );
    std::fs::remove_file(&last_run).unwrap();
    let out = run(&["refresh"], &[("CLAUDE_CONFIG_DIR", &elsewhere)]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(!last_run.exists());

    for marker in ["1", ""] {
        let out = run(&["refresh"], &[("REMUDA_SERVICE", Path::new(marker))]);
        assert!(!out.status.success(), "{}", stderr(&out));
        assert!(
            stderr(&out).contains("claude: not refreshing"),
            "{}",
            stderr(&out)
        );
    }

    // A desktop that runs its terminal as a unit hands INVOCATION_ID to every
    // shell, and a shell's command still records.
    let out = run(&["ls"], &[("INVOCATION_ID", Path::new("abc"))]);
    assert!(out.status.success(), "{}", stderr(&out));
    let out = run(&["refresh", "--scheduled"], &[]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(
        run(&["ls"], &[("CLAUDE_CONFIG_DIR", &elsewhere)])
            .status
            .success()
    );

    // A smoke test against a scratch store leaves the real store's record be.
    let scratch = home.path("scratch");
    assert!(
        run(&["import", "scratch"], &[("REMUDA_STORE", &scratch)])
            .status
            .success()
    );
    let out = run(
        &["refresh", "--scheduled"],
        &[("CLAUDE_CONFIG_DIR", &elsewhere)],
    );
    assert!(out.status.success(), "{}", stderr(&out));

    let relative = run(&["ls"], &[("CLAUDE_CONFIG_DIR", Path::new("work-claude"))]);
    assert!(relative.status.success());
    let record = read(&home.path(".local/share/remuda/credentials/.dirs.json"));
    assert!(
        Path::new(record["homes"]["claude"].as_str().unwrap()).is_absolute(),
        "{record}"
    );
}

struct Serving(std::process::Child);

impl Drop for Serving {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn first_line(child: &mut std::process::Child) -> String {
    use std::io::BufRead;
    let mut line = String::new();
    std::io::BufReader::new(child.stdout.as_mut().unwrap())
        .read_line(&mut line)
        .unwrap();
    line
}

fn get_state(url: &str) -> String {
    get(url, "/api/state")
}

fn get(url: &str, path: &str) -> String {
    use std::io::{Read, Write};
    let (base, token) = url.trim().split_once("/#").unwrap();
    let host = base.strip_prefix("http://").unwrap();
    let mut s = std::net::TcpStream::connect(host).unwrap();
    write!(
        s,
        "GET {path} HTTP/1.1\r\nHost: {host}\r\nX-Remuda-Token: {token}\r\n\r\n"
    )
    .unwrap();
    let mut answer = String::new();
    s.read_to_string(&mut answer).unwrap();
    answer
}

#[test]
fn open_finds_the_page_a_running_serve_shows() {
    let home = Home::new();
    home.sign_in("a-work", "r-work", "u-work");
    home.ok(&["import", "work"]);
    assert!(
        home.fails(&["open", "--no-browser"])
            .contains("not serving")
    );

    let mut serve = home.command(&["serve", "--no-browser", "--port", "0"]);
    serve.stdout(std::process::Stdio::piped());
    let mut serving = Serving(serve.spawn().unwrap());
    let printed = first_line(&mut serving.0);
    assert!(printed.contains("/#"), "{printed}");

    let url = home.ok(&["open", "--no-browser"]);
    assert!(printed.contains(url.trim()), "{printed} / {url}");
    assert!(get_state(&url).starts_with("HTTP/1.1 200"));
    let adding = home.ok(&["open", "--no-browser", "--add"]);
    assert_eq!(adding.trim(), url.trim().replacen("/#", "/?add#", 1));
    let page = get(&url, "/?add");
    assert!(page.starts_with("HTTP/1.1 200"), "{page}");
    assert!(
        page.to_ascii_lowercase()
            .contains("content-type: text/html"),
        "{page}"
    );
    let status = read(&home.path(".local/share/remuda/credentials/serve.json"));
    assert!(
        !status
            .to_string()
            .contains(url.trim().split_once('#').unwrap().1)
    );
    assert_eq!(status["pid"], json!(serving.0.id()));

    drop(serving);
    assert!(
        home.fails(&["open", "--no-browser"])
            .contains("not serving")
    );
}

fn typed(home: &Home, args: &[&str], input: &str) -> Output {
    use std::io::Write;
    let mut child = home
        .command(args)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    stdin.write_all(input.as_bytes()).unwrap();
    drop(stdin);
    child.wait_with_output().unwrap()
}

#[test]
fn remote_access_is_set_up_from_the_command_line_and_outlives_a_restart() {
    use std::io::{Read, Write};
    const PASSWORD: &str = "correct horse battery";
    const NAME: &str = "ranch.tail1.ts.net";
    let home = Home::new();
    home.sign_in("a-work", "r-work", "u-work");
    home.ok(&["import", "work"]);
    assert!(home.ok(&["remote"]).starts_with("remote access is off"));
    let on = ["remote", "on", "--loopback-only", "--name", NAME];
    assert!(home.fails(&on).contains("set a password"));
    let short = typed(&home, &["remote", "password"], "short\n");
    assert!(!short.status.success());
    let set = typed(&home, &["remote", "password"], &format!("{PASSWORD}\n"));
    assert!(set.status.success(), "{set:?}");
    let shown = home.ok(&on);
    for part in ["is on", "password: set", NAME, "besides 127.0.0.1 on: none"] {
        assert!(shown.contains(part), "{part} is not in {shown}");
    }
    let away = home.ok(&["remote", "on", "--listen", "192.0.2.1"]);
    assert!(away.contains("192.0.2.1 (not an address"), "{away}");
    assert!(away.contains(NAME), "{away}");

    let port = {
        let free = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        free.local_addr().unwrap().port()
    };
    let log = home.path("serve.log");
    let serve = || {
        let file = || {
            std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&log)
                .unwrap()
        };
        let child = home
            .command(&["serve", "--no-browser", "--port", &port.to_string()])
            .stdout(file())
            .stderr(file())
            .spawn()
            .unwrap();
        let serving = Serving(child);
        for _ in 0..200 {
            if std::net::TcpStream::connect(("127.0.0.1", port)).is_ok() {
                return serving;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        panic!("serve never listened");
    };
    let ask = |method: &str, path: &str, cookie: &str, body: &str| {
        let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        write!(
            s,
            "{method} {path} HTTP/1.1\r\nHost: {NAME}\r\nOrigin: https://{NAME}\r\nX-Forwarded-For: 100.64.0.5\r\nX-Forwarded-Proto: https\r\nCookie: {cookie}\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
        let mut answer = String::new();
        s.read_to_string(&mut answer).unwrap();
        answer
    };

    let first = serve();
    assert!(ask("GET", "/api/state", "", "").starts_with("HTTP/1.1 401"));
    let guess = "a wrong password";
    let wrong = json!({ "password": guess }).to_string();
    for _ in 0..5 {
        assert!(ask("POST", "/sign-in", "", &wrong).starts_with("HTTP/1.1 401"));
    }
    assert!(ask("POST", "/sign-in", "", &wrong).starts_with("HTTP/1.1 429"));
    drop(first);

    let second = serve();
    let right = json!({ "password": PASSWORD }).to_string();
    let signed = ask("POST", "/sign-in", "", &right);
    let cookie = signed
        .lines()
        .find_map(|l| l.strip_prefix("Set-Cookie: "))
        .and_then(|c| c.split(';').next())
        .unwrap_or_else(|| panic!("{signed}"));
    drop(second);

    let _third = serve();
    assert!(ask("GET", "/api/state", cookie, "").starts_with("HTTP/1.1 200"));
    let kept = read(&home.path(".local/share/remuda/credentials/.remote-auth.json"));
    let logged = std::fs::read_to_string(&log).unwrap();
    assert!(
        logged.contains("wrong passwords from 100.64.0.5"),
        "{logged}"
    );
    let sealed = home.path("sealed.age");
    let pass = home.path("pass");
    std::fs::write(&pass, "seals the file\n").unwrap();
    let exported = home.ok(&[
        "export",
        sealed.to_str().unwrap(),
        "--passphrase-file",
        pass.to_str().unwrap(),
    ]);
    for secret in [
        PASSWORD,
        "a wrong password",
        cookie.split_once('=').unwrap().1,
        kept["password"].as_str().unwrap(),
        kept["sessions"][0]["hash"].as_str().unwrap(),
    ] {
        assert!(!logged.contains(secret), "{logged}");
        assert!(!exported.contains(secret), "{exported}");
    }

    home.ok(&["remote", "off"]);
    assert!(ask("GET", "/api/state", cookie, "").starts_with("HTTP/1.1 403"));
    home.ok(&["remote", "on"]);
    assert!(ask("GET", "/api/state", cookie, "").starts_with("HTTP/1.1 401"));
}

#[test]
fn a_serve_run_by_systemd_leaves_out_the_clis_whose_directory_moved_and_prints_no_token() {
    let home = Home::new();
    home.sign_in("a-work", "r-work", "u-work");
    home.ok(&["import", "work"]);
    let unit = |envs: &[(&str, &Path)]| {
        let mut cmd = home.command(&["serve", "--port", "0"]);
        cmd.env("REMUDA_SERVICE", "1")
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        for (k, v) in envs {
            cmd.env(k, v);
        }
        cmd
    };

    let served = |url: &str| -> Vec<String> {
        let state = get_state(url);
        let body: Value = serde_json::from_str(state.split_once("\r\n\r\n").unwrap().1).unwrap();
        body["providers"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["id"].as_str().unwrap().to_owned())
            .collect()
    };

    let mut moved = Serving(
        unit(&[("CLAUDE_CONFIG_DIR", &home.path("elsewhere"))])
            .spawn()
            .unwrap(),
    );
    let mut stderr = moved.0.stderr.take().unwrap();
    first_line(&mut moved.0);
    let url = home.ok(&["open", "--no-browser"]);
    let ids = served(&url);
    assert!(!ids.iter().any(|id| id == "claude"), "{ids:?}");
    assert!(ids.iter().any(|id| id == "codex"), "{ids:?}");
    drop(moved);
    let mut skipped = String::new();
    std::io::Read::read_to_string(&mut stderr, &mut skipped).unwrap();
    assert!(skipped.contains("claude: not serving"), "{skipped}");

    let mut serving = Serving(unit(&[]).spawn().unwrap());
    let printed = first_line(&mut serving.0);
    assert!(printed.contains("remuda open"), "{printed}");
    assert!(!printed.contains('#'), "{printed}");
    let url = home.ok(&["open", "--no-browser"]);
    assert!(get_state(&url).starts_with("HTTP/1.1 200"));
}

#[cfg(target_os = "macos")]
#[test]
fn sync_units_rewrites_the_installed_agents_and_restarts_serve() {
    use std::os::unix::fs::PermissionsExt;
    let home = Home::new();
    let launchctl = home.path("bin/launchctl");
    let log = home.path("launchctl.log");
    std::fs::write(
        &launchctl,
        format!(
            "#!/bin/sh\necho \"$*\" >> '{}'\ncase \"$1\" in print) [ -e '{}' ] || exit 113; echo '\tpid = 7';; esac\n",
            log.display(),
            home.path("serve-loaded").display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&launchctl, std::fs::Permissions::from_mode(0o755)).unwrap();
    let agents = home.path("Library/LaunchAgents");
    std::fs::create_dir_all(&agents).unwrap();
    let refresh = agents.join("com.github.arzaroth.remuda.refresh.plist");
    std::fs::write(&refresh, "old").unwrap();
    let run = |args: &[&str]| {
        home.command(args)
            .env("REMUDA_TEST_LAUNCHCTL", &launchctl)
            .env("REMUDA_STORE", home.path("store"))
            .output()
            .unwrap()
    };

    let out = run(&["sync-units"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let written = std::fs::read_to_string(&refresh).unwrap();
    assert!(
        written.contains("<string>--scheduled</string>"),
        "{written}"
    );
    assert!(
        written.contains(&home.path("store").display().to_string()),
        "{written}"
    );
    assert!(
        !agents
            .join("com.github.arzaroth.remuda.serve.plist")
            .exists()
    );
    let calls = std::fs::read_to_string(&log).unwrap();
    assert!(!calls.contains("kickstart"), "{calls}");

    std::fs::write(home.path("serve-loaded"), "").unwrap();
    let out = run(&["sync-units", "--install", "serve"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        agents
            .join("com.github.arzaroth.remuda.serve.plist")
            .exists()
    );
    assert!(home.path("Library/Logs/remuda").is_dir());
    let calls = std::fs::read_to_string(&log).unwrap();
    assert!(calls.contains("bootstrap gui/"), "{calls}");

    std::fs::remove_file(&log).unwrap();
    assert!(run(&["sync-units"]).status.success());
    let calls = std::fs::read_to_string(&log).unwrap();
    assert!(calls.contains("kickstart -k gui/"), "{calls}");
    assert!(
        calls.contains("com.github.arzaroth.remuda.serve"),
        "{calls}"
    );
}

#[cfg(target_os = "macos")]
#[test]
fn a_reload_launchd_refuses_loads_the_old_agent_back_for_the_next_sync() {
    use std::os::unix::fs::PermissionsExt;
    let home = Home::new();
    let launchctl = home.path("bin/launchctl");
    let out = home.path("booted-out");
    let failed = home.path("failed-once");
    std::fs::write(
        &launchctl,
        format!(
            "#!/bin/sh\ncase \"$1\" in\n\
             print) [ -e '{out}' ] && exit 113; exit 0;;\n\
             bootout) touch '{out}';;\n\
             bootstrap) [ -e '{failed}' ] || {{ touch '{failed}'; exit 5; }}; rm -f '{out}';;\n\
             esac\n",
            out = out.display(),
            failed = failed.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&launchctl, std::fs::Permissions::from_mode(0o755)).unwrap();
    let agents = home.path("Library/LaunchAgents");
    std::fs::create_dir_all(&agents).unwrap();
    let refresh = agents.join("com.github.arzaroth.remuda.refresh.plist");
    std::fs::write(&refresh, "old").unwrap();
    let sync = || {
        home.command(&["sync-units"])
            .env("REMUDA_TEST_LAUNCHCTL", &launchctl)
            .output()
            .unwrap()
    };

    let first = sync();
    let stderr = String::from_utf8_lossy(&first.stderr);
    assert!(!first.status.success(), "{stderr}");
    assert!(stderr.contains("was not reloaded"), "{stderr}");
    assert!(!stderr.contains("loading it again failed"), "{stderr}");
    assert_eq!(std::fs::read_to_string(&refresh).unwrap(), "old");
    assert!(!out.exists(), "the old agent was not loaded back");

    let second = sync();
    assert!(
        second.status.success(),
        "{}",
        String::from_utf8_lossy(&second.stderr)
    );
    assert!(
        std::fs::read_to_string(&refresh)
            .unwrap()
            .contains("<string>--scheduled</string>")
    );
    assert!(!out.exists());
}

#[cfg(target_os = "macos")]
#[test]
fn the_timer_is_replaced_only_once_the_store_it_refreshes_is_free() {
    use std::os::unix::fs::PermissionsExt;
    let home = Home::new();
    let launchctl = home.path("bin/launchctl");
    let log = home.path("launchctl.log");
    let loaded_store = home.path("store-a");
    std::fs::write(
        &launchctl,
        format!(
            "#!/bin/sh\necho \"$1\" >> '{}'\n\
             [ \"$1\" = print ] || exit 0\n\
             [ \"$PRINT_EXIT\" = 0 ] || exit \"$PRINT_EXIT\"\n\
             printf '\\tinherited environment = {{\\n\\t\\tREMUDA_STORE => %s\\n\\t}}\\n\\tenvironment = {{\\n\\t\\tPATH => /bin\\n\\t}}\\n' '{}'\n",
            log.display(),
            loaded_store.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&launchctl, std::fs::Permissions::from_mode(0o755)).unwrap();
    let agents = home.path("Library/LaunchAgents");
    std::fs::create_dir_all(&agents).unwrap();
    let refresh = agents.join("com.github.arzaroth.remuda.refresh.plist");
    std::fs::create_dir_all(&loaded_store).unwrap();
    let old = format!(
        "<plist><dict><key>REMUDA_STORE</key><string>{}</string></dict></plist>",
        home.path("store-c").display()
    );

    std::fs::write(&refresh, &old).unwrap();
    let unknown = home
        .command(&["sync-units"])
        .env("REMUDA_TEST_LAUNCHCTL", &launchctl)
        .env("REMUDA_STORE", home.path("store-b"))
        .env("PRINT_EXIT", "1")
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&unknown.stderr);
    assert!(!unknown.status.success(), "{stderr}");
    assert!(stderr.contains("cannot say whether"), "{stderr}");
    assert_eq!(std::fs::read_to_string(&refresh).unwrap(), old);
    assert!(!std::fs::read_to_string(&log).unwrap().contains("bootout"));
    let unknown = home
        .command(&["sync-units", "--install", "timer"])
        .env("REMUDA_TEST_LAUNCHCTL", &launchctl)
        .env("PRINT_EXIT", "1")
        .output()
        .unwrap();
    assert!(!unknown.status.success());
    assert!(!std::fs::read_to_string(&log).unwrap().contains("bootout"));

    let sync = &["sync-units"][..];
    let install = &["sync-units", "--install", "timer"][..];
    let serial = agents.join(".remuda.lock");
    let store_lock = loaded_store.join(".lock");
    for (args, print, held) in [
        (sync, "0", &store_lock),
        (install, "0", &store_lock),
        (sync, "0", &serial),
    ] {
        std::fs::write(&refresh, &old).unwrap();
        let _ = std::fs::remove_file(&log);
        let lock = std::fs::File::create(held).unwrap();
        lock.lock().unwrap();
        let log_at = log.clone();
        let release = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(1500));
            std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&log_at)
                .and_then(|mut f| std::io::Write::write_all(&mut f, b"released\n"))
                .unwrap();
            drop(lock);
        });
        let out = home
            .command(args)
            .env("REMUDA_TEST_LAUNCHCTL", &launchctl)
            .env("REMUDA_STORE", home.path("store-b"))
            .env("PRINT_EXIT", print)
            .output()
            .unwrap();
        release.join().unwrap();
        assert!(
            out.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let calls = std::fs::read_to_string(&log).unwrap();
        let released = calls.find("released").unwrap();
        let bootout = calls.find("bootout").unwrap();
        assert!(released < bootout, "{args:?} {print} {held:?}: {calls}");
        assert!(
            std::fs::read_to_string(&refresh)
                .unwrap()
                .contains("store-b")
        );
    }
}

#[cfg(target_os = "macos")]
#[test]
fn sync_units_refuses_a_relative_claude_config_dir() {
    let home = Home::new();
    let out = home
        .command(&["sync-units", "--install", "timer"])
        .env("REMUDA_TEST_LAUNCHCTL", "/usr/bin/false")
        .env("CLAUDE_CONFIG_DIR", "work/.claude")
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "{stderr}");
    assert!(stderr.contains("absolute path"), "{stderr}");
    assert!(
        !home
            .path("Library/LaunchAgents/com.github.arzaroth.remuda.refresh.plist")
            .exists()
    );
}

#[cfg(target_os = "linux")]
#[test]
fn sync_units_rewrites_the_installed_units_and_reloads_systemd() {
    use std::os::unix::fs::PermissionsExt;
    let home = Home::new();
    let bin = home.path("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let log = home.path("systemctl.log");
    std::fs::write(
        bin.join("systemctl"),
        format!(
            "#!/bin/sh\necho \"$*\" >> '{}'\ncase \"$*\" in *is-active*) [ -e '{}' ] || exit 3;; esac\n",
            log.display(),
            home.path("serve-active").display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(
        bin.join("systemctl"),
        std::fs::Permissions::from_mode(0o755),
    )
    .unwrap();
    let units = home.path(".config/systemd/user");
    std::fs::create_dir_all(&units).unwrap();
    std::fs::write(units.join("remuda-refresh.service"), "old").unwrap();
    let run = || {
        home.command(&["sync-units"])
            .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
            .output()
            .unwrap()
    };

    let out = run();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(String::from_utf8_lossy(&out.stdout).contains("remuda-refresh.service"));
    assert_eq!(
        std::fs::read_to_string(units.join("remuda-refresh.service")).unwrap(),
        std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/systemd/remuda-refresh.service"
        ))
        .unwrap()
    );
    assert!(!units.join("remuda-serve.service").exists());
    let calls = std::fs::read_to_string(&log).unwrap();
    assert!(calls.contains("--user daemon-reload"), "{calls}");
    assert!(!calls.contains("restart"), "{calls}");

    std::fs::remove_file(&log).unwrap();
    assert!(run().status.success());
    let calls = std::fs::read_to_string(&log).unwrap();
    assert!(!calls.contains("daemon-reload"), "{calls}");

    std::fs::remove_file(&log).unwrap();
    std::fs::write(home.path("serve-active"), "").unwrap();
    assert!(run().status.success());
    let calls = std::fs::read_to_string(&log).unwrap();
    assert!(
        calls.contains("--user restart remuda-serve.service"),
        "{calls}"
    );
}

/// A TokenGauge daemon where the binary looks for one under this home, which
/// acks every command and hands over each one it read.
fn gauge_daemon(home: &Home) -> std::sync::mpsc::Receiver<String> {
    use std::io::{BufRead, BufReader, Write};
    let dir = home.path(".local/state/tokengauge");
    std::fs::create_dir_all(&dir).unwrap();
    let daemon = std::os::unix::net::UnixListener::bind(dir.join("tokengauge.sock")).unwrap();
    let (heard, commands) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for s in daemon.incoming() {
            let s = s.unwrap();
            let mut line = String::new();
            BufReader::new(&s).read_line(&mut line).unwrap();
            if heard.send(line).is_err() {
                return;
            }
            (&s).write_all(b"{\"type\":\"ack\"}\n").unwrap();
        }
    });
    commands
}

#[test]
fn use_and_a_refresh_that_refreshed_ask_tokengauge_to_fetch_now() {
    let home = Home::new();
    home.sign_in("a-work", "r-work", "u-work");
    home.ok(&["import", "work"]);
    home.sign_in("a-perso", "r-perso", "u-perso");
    home.ok(&["import", "perso"]);
    let commands = gauge_daemon(&home);
    let none = std::time::Duration::ZERO;

    home.ok(&["use", "work"]);
    assert_eq!(commands.try_recv().unwrap(), "{\"cmd\":\"refresh\"}\n");

    assert_eq!(home.ok(&["refresh"]), "");
    assert!(commands.recv_timeout(none).is_err());

    {
        let mut api = home.api.borrow_mut();
        api.mock("POST", "/v1/oauth/token")
            .with_body(
                json!({"access_token": "a-perso2", "refresh_token": "r-perso2",
                       "expires_in": 28800, "account": {"uuid": "u-perso"}})
                .to_string(),
            )
            .create();
        api.mock("GET", "/api/oauth/profile")
            .match_header("authorization", "Bearer a-perso2")
            .with_body(
                json!({
                    "account": {"uuid": "u-perso", "email": "u-perso@example.com"},
                    "organization": {"uuid": "o-1", "organization_type": "claude_max"},
                })
                .to_string(),
            )
            .create();
    }
    home.ok(&["refresh", "perso", "--force"]);
    assert_eq!(commands.try_recv().unwrap(), "{\"cmd\":\"refresh\"}\n");
}

/// A `claude` that notes what it was started with, then rotates its tokens
/// as a refresh would.
fn fake_claude(home: &Home) -> String {
    let bin = home.path("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let script = bin.join("claude");
    std::fs::write(
        &script,
        "#!/bin/sh\n\
         printf '%s\\n' \"$CLAUDE_CONFIG_DIR\" > \"$HOME/seen-dir\"\n\
         printf '%s\\n' \"$*\" > \"$HOME/seen-args\"\n\
         [ -n \"$CLAUDE_CONFIG_DIR\" ] || exit 0\n\
         for _ in 1 2 3 4 5 6 7 8 9 10; do ls \"$CLAUDE_CONFIG_DIR/..\" | grep -q '^cli-' && break; sleep 0.2; done\n\
         ls \"$CLAUDE_CONFIG_DIR/..\" > \"$HOME/seen-place\"\n\
         cp \"$CLAUDE_CONFIG_DIR/.credentials.json\" \"$HOME/seen-creds\"\n\
         sed -i.bak 's/\"r-work\"/\"r-rotated\"/; s/\"a-work\"/\"a-rotated\"/' \"$CLAUDE_CONFIG_DIR/.credentials.json\"\n\
         rm -f \"$CLAUDE_CONFIG_DIR/.credentials.json.bak\"\n\
         exit 7\n",
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    format!("{}:/usr/bin:/bin", bin.display())
}

#[test]
fn named_run_warns_about_the_synchronized_login() {
    let home = Home::new();
    home.sign_in("old", "r-old", "u-work");
    let mut stale = read(&home.creds());
    stale["claudeAiOauth"]["refreshTokenExpiresAt"] = json!(now_ms() - 1);
    write(&home.creds(), &stale);
    home.ok(&["import", "work"]);
    let path = fake_claude(&home);
    let run = || {
        let out = home
            .command(&["run", "claude/work"])
            .env("PATH", &path)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        String::from_utf8(out.stderr).unwrap()
    };
    assert!(run().contains("needs sign-in"));
    home.sign_in("new", "r-new", "u-work");
    assert!(!run().contains("needs sign-in"));
}

#[test]
fn run_starts_the_cli_on_a_login_of_its_own_and_keeps_what_it_rotated() {
    let home = Home::new();
    home.sign_in("a-work", "r-work", "u-work");
    home.ok(&["import", "work"]);
    home.sign_in("a-perso", "r-perso", "u-perso");
    home.ok(&["import", "perso"]);
    home.api
        .borrow_mut()
        .mock("GET", "/api/oauth/profile")
        .match_header("authorization", "Bearer a-rotated")
        .with_body(
            json!({"account": {"uuid": "u-work", "email": "u-work@example.com"},
                   "organization": {"uuid": "o-1", "organization_type": "claude_max"}})
            .to_string(),
        )
        .create();
    let path = fake_claude(&home);
    let store = home.path(".local/share/remuda/credentials");

    let out = home
        .command(&["run", "work", "--", "--resume", "x"])
        .env("PATH", &path)
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(7),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let dir = std::fs::read_to_string(home.path("seen-dir")).unwrap();
    assert!(dir.trim_end().ends_with(".runs/claude/work/home"), "{dir}");
    assert_eq!(
        std::fs::read_to_string(home.path("seen-args")).unwrap(),
        "--resume x\n"
    );
    let place = std::fs::read_to_string(home.path("seen-place")).unwrap();
    assert!(
        place.lines().any(|l| l.starts_with("cli-")),
        "the session notes its CLI's process: {place}"
    );
    let seen = read(&home.path("seen-creds"));
    assert_eq!(seen["claudeAiOauth"]["refreshToken"], "r-work");
    assert_eq!(seen["mcpOAuth"]["srv"]["accessToken"], "mcp");
    assert_eq!(
        read(&home.creds())["claudeAiOauth"]["refreshToken"],
        "r-perso",
        "the CLI's own login is left alone"
    );
    assert_eq!(
        read(&store.join("claude/work.json"))["claudeAiOauth"]["refreshToken"],
        "r-rotated"
    );
    assert!(!store.join(".runs/claude/work").exists());
    let log = home.ok(&["log", "work"]);
    assert!(
        log.contains("started a session") && log.contains("the session ended"),
        "{log}"
    );

    for target in ["perso", "claude"] {
        std::fs::remove_file(home.path("seen-dir")).unwrap();
        let out = home
            .command(&["run", target])
            .env("PATH", &path)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(
            std::fs::read_to_string(home.path("seen-dir")).unwrap(),
            "\n",
            "{target} runs the CLI as it is"
        );
    }
    assert!(home.fails(&["run", "glm"]).contains("cannot start"));

    let inside = home
        .command(&["ls", "--json"])
        .env("CLAUDE_CONFIG_DIR", home.path("elsewhere"))
        .env("REMUDA_OUTER_CLAUDE_CONFIG_DIR", "")
        .output()
        .unwrap();
    let listed: Value = serde_json::from_slice(&inside.stdout).unwrap();
    let active: Vec<&str> = listed["credentials"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["active"] == true)
        .map(|c| c["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        active,
        ["perso"],
        "a remuda inside a session sees the CLI's own files"
    );
}

#[test]
fn a_pinned_directory_starts_its_cli_on_the_pinned_login() {
    let home = Home::new();
    home.sign_in("a-work", "r-work", "u-work");
    home.ok(&["import", "work"]);
    home.sign_in("a-perso", "r-perso", "u-perso");
    home.ok(&["import", "perso"]);
    home.api
        .borrow_mut()
        .mock("GET", "/api/oauth/profile")
        .match_header("authorization", "Bearer a-rotated")
        .with_body(
            json!({"account": {"uuid": "u-work", "email": "u-work@example.com"},
                   "organization": {"uuid": "o-1", "organization_type": "claude_max"}})
            .to_string(),
        )
        .create();
    let path = fake_claude(&home);
    let repo = home.path("repo");
    let sub = repo.join("src");
    std::fs::create_dir_all(&sub).unwrap();
    let at = |dir: &Path, args: &[&str]| {
        home.command(args)
            .current_dir(dir)
            .env("PATH", &path)
            .output()
            .unwrap()
    };

    let out = at(&repo, &["pin", "work"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        std::fs::read_to_string(repo.join(".remuda.toml")).unwrap(),
        "claude = \"work\"\n"
    );
    let shown = String::from_utf8(at(&sub, &["pin"]).stdout).unwrap();
    assert!(shown.starts_with("claude: work ("), "{shown}");

    for args in [
        &["run", "claude"][..],
        &["claude", "--", "-p", "hi"],
        &["claude", "-p", "hi"],
    ] {
        let out = at(&sub, args);
        assert_eq!(
            out.status.code(),
            Some(7),
            "{args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let dir = std::fs::read_to_string(home.path("seen-dir")).unwrap();
        assert!(dir.contains(".runs/claude/work/home"), "{args:?}: {dir}");
    }
    assert_eq!(
        std::fs::read_to_string(home.path("seen-args")).unwrap(),
        "-p hi\n"
    );
    assert_eq!(
        read(&home.path(".local/share/remuda/credentials/claude/work.json"))["claudeAiOauth"]["refreshToken"],
        "r-rotated"
    );
    let out = at(&home.path(""), &["claude", "perso"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        std::fs::read_to_string(home.path("seen-dir")).unwrap(),
        "\n"
    );

    std::fs::write(repo.join(".remuda.toml"), "claude = \"perso\"\n").unwrap();
    let out = at(&sub, &["run", "claude"]);
    assert!(out.status.success());
    assert_eq!(
        std::fs::read_to_string(home.path("seen-dir")).unwrap(),
        "\n",
        "a file remuda pin did not write is not read"
    );
    assert!(String::from_utf8_lossy(&out.stderr).contains("--allow"));
    assert!(at(&sub, &["pin", "--allow"]).status.success());
    let shown = String::from_utf8(at(&sub, &["pin"]).stdout).unwrap();
    assert!(shown.starts_with("claude: perso ("), "{shown}");
    assert!(at(&repo, &["pin", "--remove", "claude"]).status.success());
    let out = at(&sub, &["run", "claude"]);
    assert!(out.status.success());
    assert_eq!(
        std::fs::read_to_string(home.path("seen-dir")).unwrap(),
        "\n"
    );

    let init = home.ok(&["shell-init", "bash"]);
    assert!(
        init.contains("claude() { command remuda run claude -- \"$@\"; }"),
        "{init}"
    );
    assert!(init.contains("codex()"), "{init}");
    assert!(
        init.contains("grok() { command remuda run grok -- \"$@\"; }"),
        "{init}"
    );
    assert!(home.fails(&["nope"]).contains("unrecognized subcommand"));
}

impl Home {
    fn hook(&self, event: &str, input: Value, response: Value) -> String {
        self.hook_as(event, input, response, None)
    }

    fn hook_as(&self, event: &str, input: Value, response: Value, switch: Option<&str>) -> String {
        use std::io::Write;
        let mut command = self.command(&["hook", "artifact"]);
        command.env_remove("REMUDA_ARTIFACT_SWITCH");
        if let Some(value) = switch {
            command.env("REMUDA_ARTIFACT_SWITCH", value);
        }
        let mut child = command
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let body = json!({
            "hook_event_name": event,
            "session_id": "s-1",
            "tool_name": "Artifact",
            "tool_input": input,
            "tool_response": response,
        });
        child
            .stdin
            .take()
            .unwrap()
            .write_all(body.to_string().as_bytes())
            .unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    }
}

#[test]
fn the_artifact_hook_never_moves_the_login_even_with_the_old_opt_in() {
    let home = Home::new();
    assert_eq!(home.hook("PreToolUse", json!({}), Value::Null), "");

    home.sign_in("a-work", "r-work", "u-work");
    home.ok(&["import", "work"]);
    home.sign_in("a-perso", "r-perso", "u-perso");
    home.ok(&["import", "perso"]);
    let page = json!({"file_path": "/s/page.html"});
    let published = json!({"url": "https://claude.ai/artifact/Abc", "path": "/s/page.html"});
    assert_eq!(
        home.hook("PostToolUse", page.clone(), published.clone()),
        ""
    );
    home.ok(&["use", "work"]);

    for switch in [None, Some("0"), Some("1")] {
        let said = home.hook_as("PreToolUse", page.clone(), Value::Null, switch);
        assert!(said.contains(r#""permissionDecision":"deny""#), "{said}");
        assert_eq!(
            read(&home.creds())["claudeAiOauth"]["refreshToken"],
            "r-work"
        );
    }

    home.hook_as("PostToolUse", page, published, Some("1"));
    assert_eq!(
        read(&home.creds())["claudeAiOauth"]["refreshToken"],
        "r-work"
    );
    let log = home.ok(&["log", "-n", "2"]);
    assert_eq!(log.matches("[artifact hook]").count(), 0, "{log}");
}

#[test]
fn artifact_commands_share_the_hook_ledger_and_leave_the_login_alone() {
    let home = Home::new();
    home.sign_in("a-home", "r-home", "u-home");
    let mut free = read(&home.creds());
    free["claudeAiOauth"]["subscriptionType"] = json!("free");
    write(&home.creds(), &free);
    home.ok(&["import", "home"]);
    home.sign_in("a-work", "r-work", "u-work");
    home.ok(&["import", "work"]);
    let before = read(&home.creds());
    let owner=home.api.borrow_mut().mock("GET","/api/frame/artifacts?rel=mine&kind=page&sort=last_viewed&limit=25")
        .match_header("authorization","Bearer a-home")
        .with_body(json!({"artifacts":[{"id":"12345678-9abc-4def-8123-456789abcdef","rel":"mine","kind":"page","open_url":"https://claude.ai/artifact/P"}]}).to_string()).create();
    let result = home.ok(&["artifact", "list", "--account", "home"]);
    assert!(result.contains("https://claude.ai/artifact/P"));
    owner.assert();
    let said = home.hook(
        "PreToolUse",
        json!({"action":"read","url":"https://claude.ai/artifact/P"}),
        Value::Null,
    );
    assert!(
        said.contains("home published") && said.contains("remuda artifact read"),
        "{said}"
    );
    assert!(
        home.ok(&["artifact", "--account", "work", "check"])
            .contains("work")
    );
    assert!(
        home.fails(&[
            "artifact",
            "delete",
            "https://claude.ai/artifact/P",
            "--interactive"
        ])
        .contains("terminal")
    );
    assert!(
        home.fails(&["artifact", "delete", "https://claude.ai/artifact/P"])
            .contains("--interactive")
    );
    assert_eq!(read(&home.creds()), before);
}

#[test]
fn artifacts_use_the_enclosing_runs_rotated_login_only_for_that_account() {
    let home = Home::new();
    home.sign_in("a-home", "r-home", "u-home");
    home.ok(&["import", "home"]);
    home.sign_in("a-work", "r-work", "u-work");
    home.ok(&["import", "work"]);
    let store = home.path(".local/share/remuda/credentials");
    let run = store.join(".runs/claude/home/home");
    let session = run.join(".credentials.json");
    let original = read(&store.join("claude/home.json"));
    let live = read(&home.creds());
    let mut rotated = original.clone();
    rotated["claudeAiOauth"]["accessToken"] = json!("a-rotated");
    rotated["claudeAiOauth"]["refreshToken"] = json!("r-rotated");
    write(&session, &rotated);
    let lease = std::fs::File::create(run.parent().unwrap().join("lock")).unwrap();
    lease.lock().unwrap();
    home.api.borrow_mut().mock("GET","/api/oauth/profile")
        .match_header("authorization","Bearer a-rotated")
        .with_body(json!({"account":{"uuid":"u-home","email":"u-home@example.com"},"organization":{"uuid":"o-1","organization_type":"claude_max"}}).to_string()).create();
    let list = |auth: &str| {
        home.api
            .borrow_mut()
            .mock(
                "GET",
                "/api/frame/artifacts?rel=mine&kind=page&sort=last_viewed&limit=25",
            )
            .match_header("authorization", auth)
            .with_body(r#"{"artifacts":[]}"#)
            .expect(1)
            .create()
    };
    let selected = list("Bearer a-rotated");
    let other = list("Bearer a-work");
    let invoke = |args: &[&str]| {
        home.command(args)
            .env("REMUDA_OUTER_CLAUDE_CONFIG_DIR", "")
            .env("CLAUDE_CONFIG_DIR", &run)
            .output()
            .unwrap()
    };
    let result = invoke(&["artifact", "list"]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    selected.assert();
    assert!(
        invoke(&["artifact", "list", "--account", "work"])
            .status
            .success()
    );
    other.assert();
    assert_eq!(read(&session), rotated);
    write(&session, &live);
    let mismatch = invoke(&["artifact", "list"]);
    assert!(!mismatch.status.success());
    assert!(String::from_utf8_lossy(&mismatch.stderr).contains("changed identity"));
    assert_eq!(read(&home.creds()), live);
    assert_eq!(read(&store.join("claude/home.json")), original);
}

#[test]
fn help_prints_the_skill_and_each_command() {
    let home = Home::new();
    let skill = home.ok(&["help", "skill"]);
    assert!(skill.starts_with("---\nname: remuda\n"), "{skill}");
    assert!(skill.contains("remuda hook artifact"));
    let example = skill
        .split_once("```json\n")
        .unwrap()
        .1
        .split_once("```")
        .unwrap()
        .0;
    let settings: Value = serde_json::from_str(example).unwrap();
    for event in ["PreToolUse", "PostToolUse", "PostToolUseFailure"] {
        assert_eq!(
            settings["hooks"][event][0]["hooks"][0]["command"],
            "remuda hook artifact"
        );
    }
    assert!(
        home.ok(&["help", "use"])
            .contains("Make a stored credential")
    );
    assert!(home.ok(&["help"]).contains("Commands:"));
    assert!(home.fails(&["help", "nope"]).contains("topics: skill"));
}

#[test]
fn export_seals_the_logins_and_restore_sets_another_machine_up() {
    let old = Home::new();
    old.sign_in("a-perso", "r-perso", "u-perso");
    old.ok(&["import", "perso"]);
    old.sign_in("a-work", "r-work", "u-work");
    old.ok(&["import", "work"]);
    let pass = old.path("pass");
    std::fs::write(&pass, "a passphrase\n").unwrap();
    let sealed = old.path("out.age");
    let (sealed_arg, pass_arg) = (sealed.to_str().unwrap(), pass.to_str().unwrap());

    let said = old.ok(&[
        "export",
        sealed_arg,
        "--passphrase-file",
        pass_arg,
        "--move",
        "perso",
    ]);
    assert!(
        said.contains("It carries 1 login(s) as they are, 1 to sign in again."),
        "{said}"
    );
    assert!(said.contains("removed claude/perso"), "{said}");
    let kept = said
        .split_once("its tokens are set aside in ")
        .unwrap()
        .1
        .split_whitespace()
        .next()
        .unwrap();
    assert_eq!(
        read(Path::new(kept))["claudeAiOauth"]["refreshToken"],
        "r-perso"
    );
    assert!(!old.ok(&["ls"]).contains("perso"));
    assert!(
        !std::fs::read(&sealed)
            .unwrap()
            .windows(7)
            .any(|w| w == b"r-perso")
    );
    let err = old.fails(&["export", "--move", "work", sealed_arg]);
    assert!(err.contains("is the login Claude Code uses"), "{err}");
    let out = old
        .command(&["export"])
        .env("PATH", old.path("nowhere"))
        .output()
        .unwrap();
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("neither wyrmyon (wyrm) nor magic-wormhole")
    );

    let new = Home::new();
    let said = new.ok(&["restore", sealed_arg, "--passphrase-file", pass_arg]);
    assert!(said.contains("stored claude/perso"), "{said}");
    assert!(
        said.contains("remuda login work -p claude --paste    (u-work@example.com)"),
        "{said}"
    );
    let stored = read(&new.path(".local/share/remuda/credentials/claude/perso.json"));
    assert_eq!(stored["claudeAiOauth"]["refreshToken"], "r-perso");
    assert!(new.ok(&["ls"]).contains("perso"));

    std::fs::write(&pass, "another\n").unwrap();
    let err = new.fails(&["restore", sealed_arg, "--passphrase-file", pass_arg]);
    assert!(err.contains("wrong passphrase"), "{err}");
}

#[test]
fn a_received_bundle_restore_cannot_read_is_kept_to_try_again() {
    use std::os::unix::fs::PermissionsExt;
    let new = Home::new();
    let sent = new.path("sent.json");
    write(
        &sent,
        &json!({"remuda_export": 2, "carried": [], "sign_in": []}),
    );
    let bin = new.path("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let client = bin.join("wyrm");
    std::fs::write(
        &client,
        format!("#!/bin/sh\ncp {} \"$5\"\n", sent.display()),
    )
    .unwrap();
    std::fs::set_permissions(&client, std::fs::Permissions::from_mode(0o755)).unwrap();

    let out = new
        .command(&["restore"])
        .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
        .output()
        .unwrap();

    assert!(!out.status.success());
    let said = String::from_utf8_lossy(&out.stdout);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("format 2"), "{err} {said}");
    let kept = said
        .split_once("what was received is kept in ")
        .unwrap()
        .1
        .split(';')
        .next()
        .unwrap()
        .to_owned();
    assert!(
        kept.starts_with(
            new.path(".local/share/remuda/credentials/.received-")
                .to_str()
                .unwrap()
        )
    );
    let mut bundle = read(Path::new(&kept));
    bundle["remuda_export"] = json!(1);
    write(Path::new(&kept), &bundle);

    new.ok(&["restore", &kept]);
    assert!(!Path::new(&kept).exists());
}

#[test]
fn a_kept_bundle_that_cannot_be_removed_leaves_the_sign_ins_listed() {
    use std::os::unix::fs::PermissionsExt;
    let new = Home::new();
    let root = new.path(".local/share/remuda/credentials");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join(".lock"), "").unwrap();
    let kept = root.join(".received-1.json");
    write(
        &kept,
        &json!({"remuda_export": 1, "carried": [], "sign_in": [{"provider": "claude", "name": "work", "account_id": "u-1", "email": "me@example.com"}]}),
    );
    std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o500)).unwrap();
    let enforced = std::fs::write(root.join("probe"), "").is_err();

    let out = enforced.then(|| new.run(&["restore", kept.to_str().unwrap(), "--no-sign-in"]));
    std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700)).unwrap();

    if let Some(out) = out {
        let said = String::from_utf8_lossy(&out.stdout);
        assert!(
            out.status.success(),
            "{said} {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(said.contains("warning: could not remove"), "{said}");
        assert!(
            said.contains("remuda login work -p claude --paste"),
            "{said}"
        );
    }
}

#[test]
fn carried_tokens_that_cannot_be_kept_leave_the_bundle_and_the_rest_restored() {
    use std::os::unix::fs::PermissionsExt;
    let new = Home::new();
    let sent = new.path("sent.json");
    write(
        &sent,
        &json!({
            "remuda_export": 1,
            "carried": [
                {
                    "provider": "claude",
                    "name": "perso",
                    "creds": json!({"claudeAiOauth": login("a-perso", "r-perso")}).to_string(),
                    "meta": {"accountId": "u-perso", "email": "u-perso@example.com", "capturedAt": 1},
                },
                {
                    "provider": "glm",
                    "name": "k",
                    "creds": json!({"key": "sk-1"}).to_string(),
                    "meta": {"accountId": "key-0000000000000000", "email": "key ending sk-1", "capturedAt": 1},
                },
            ],
            "sign_in": [{"provider": "claude", "name": "work", "account_id": "u-work", "email": "u-work@example.com"}],
        }),
    );
    let bin = new.path("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let client = bin.join("wyrm");
    std::fs::write(
        &client,
        format!("#!/bin/sh\ncp {} \"$5\"\n", sent.display()),
    )
    .unwrap();
    std::fs::set_permissions(&client, std::fs::Permissions::from_mode(0o755)).unwrap();
    let root = new.path(".local/share/remuda/credentials");
    let claude = root.join("claude");
    std::fs::create_dir_all(&claude).unwrap();
    std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o500)).unwrap();
    let enforced = std::fs::write(claude.join("probe"), "").is_err();

    let received = || {
        new.command(&["restore", "--no-sign-in"])
            .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
            .output()
            .unwrap()
    };
    let out = enforced.then(received);
    let Some(out) = out else {
        std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o700)).unwrap();
        return;
    };
    let said = String::from_utf8_lossy(&out.stdout).into_owned();
    let kept = said
        .split_once("what was received is kept in ")
        .map(|(_, rest)| rest.split(';').next().unwrap().to_owned())
        .unwrap_or_default();
    let again = new.run(&["restore", &kept, "--no-sign-in"]);
    std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o500)).unwrap();
    let unkept = received();
    std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700)).unwrap();
    std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o700)).unwrap();

    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(said.contains("could not store claude/perso"), "{said}");
    assert!(said.contains("stored glm/k"), "{said}");
    assert!(
        said.contains("remuda login work -p claude --paste"),
        "{said}"
    );
    assert!(kept.starts_with(root.join(".received-").to_str().unwrap()));
    assert!(
        err.contains(&format!(
            "the tokens carried for claude/perso could be neither stored nor set aside here; what was received is kept in {kept}"
        )),
        "{err}"
    );

    assert!(!again.status.success());
    let err = String::from_utf8_lossy(&again.stderr);
    assert!(err.contains(&format!("; {kept} still holds them")), "{err}");
    assert!(Path::new(&kept).exists());

    assert!(!unkept.status.success());
    let said = String::from_utf8_lossy(&unkept.stdout);
    let err = String::from_utf8_lossy(&unkept.stderr);
    assert!(
        said.contains("warning: what was received is lost"),
        "{said}"
    );
    assert!(
        said.contains("remuda login work -p claude --paste"),
        "{said}"
    );
    assert!(
        err.contains("what was received could not be kept, so they are only in the sending machine's store or the set-aside file export printed there"),
        "{err}"
    );
    assert!(!err.contains("kept in"), "{err}");

    let said = new.ok(&["restore", &kept, "--no-sign-in"]);
    assert!(said.contains("stored claude/perso"), "{said}");
    assert_eq!(
        read(&claude.join("perso.json"))["claudeAiOauth"]["refreshToken"],
        "r-perso"
    );
    assert!(!Path::new(&kept).exists());
}

/// `remuda login`, typing `input`.
fn type_into(home: &Home, args: &[&str], input: &str) -> String {
    use std::io::Write;
    let mut login = home.command(args);
    login
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let mut child = login.spawn().unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "remuda {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

#[cfg(target_os = "linux")]
#[test]
fn an_antigravity_login_is_signed_in_switched_renewed_and_signed_out() {
    antigravity_round(true);
}

#[test]
fn an_antigravity_login_in_a_mac_s_keychain_makes_the_same_round() {
    antigravity_round(false);
}

fn antigravity_round(secret_service: bool) {
    use std::io::Write;
    use std::process::Stdio;
    let home = Home::new();
    let script = |name: &str, body: &str| {
        use std::os::unix::fs::PermissionsExt;
        let path = home.path(name);
        std::fs::write(&path, body).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    };
    script(
        "bin/agy",
        r#"#!/bin/sh
f="$HOME/.gemini/antigravity-cli/antigravity-oauth-token-unified"
save() {
    mkdir -p "${f%/*}"
    printf '{"token":{"access_token":"%s","refresh_token":"1//%s","expiry":"%s"},"id_token_email":"%s@example.com","tier_display_name":"g1-pro-tier"}' "$1" "$2" "$3" "$2" > "$f.new"
    mv "$f.new" "$f"
}
case "$1" in
login)
    printf 'Open:\n  https://accounts.example/auth\n'
    read -r code
    printf 'Select a plan for %s:\n  1. g1-pro-tier\nEnter plan number (1-1): ' "$code"
    read -r n
    save "ya29.$code" "$code" 2030-01-01T00:00:00Z ;;
*)  who=$(sed -n 's/.*1\/\/\([a-z]*\).*/\1/p' "$f")
    save "ya29.renewed-$who" "$who" 2031-01-01T00:00:00Z ;;
esac
"#,
    );
    let tool = script(
        "bin/secret-tool",
        r#"#!/bin/sh
i="$HOME/ring"
case "$1" in
lookup) [ -e "$i" ] && cat "$i" ;;
store) cat > "$i" ;;
clear) rm -f "$i" ;;
esac
"#,
    );
    let command = |args: &[&str]| {
        let mut command = home.command(args);
        if secret_service {
            command
                .env_remove("REMUDA_TEST_SECURITY")
                .env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nowhere")
                .env("REMUDA_TEST_SECRET_TOOL", &tool);
        }
        command
    };
    let item = home.path(if secret_service {
        "ring"
    } else {
        "keychain/gemini"
    });
    let ring = || {
        use base64::Engine;
        let held = std::fs::read_to_string(&item).unwrap();
        let text = match held.strip_prefix("go-keyring-base64:") {
            None => held,
            Some(encoded) => String::from_utf8(
                base64::engine::general_purpose::STANDARD
                    .decode(encoded.trim())
                    .unwrap(),
            )
            .unwrap(),
        };
        serde_json::from_str::<Value>(&text).unwrap()
    };
    let ok = |args: &[&str]| {
        let out = command(args).output().unwrap();
        let err = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(out.status.success(), "{args:?}: {err}");
        String::from_utf8(out.stdout).unwrap()
    };
    for name in ["work", "perso"] {
        let mut login = command(&["login", name, "-p", "antigravity", "--no-browser"]);
        let mut child = login
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        writeln!(child.stdin.take().unwrap(), "{name}").unwrap();
        let out = child.wait_with_output().unwrap();
        let said = String::from_utf8_lossy(&out.stdout);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(said.contains("https://accounts.example/auth"), "{said}");
    }
    let file = home.path(".gemini/antigravity-cli/antigravity-oauth-token-unified");
    assert!(!file.exists() && !item.exists());

    ok(&["use", "antigravity/work"]);
    assert_eq!(read(&file)["token"]["refresh_token"], "1//work");
    assert_eq!(ring(), read(&file));
    let listed = ok(&["ls"]);
    assert!(listed.contains("* work"), "{listed}");
    assert!(listed.contains("g1-pro-tier"), "{listed}");

    ok(&["refresh", "--force", "antigravity/perso"]);
    let stored = read(&home.path(".local/share/remuda/credentials/antigravity/perso.json"));
    assert_eq!(stored["token"]["access_token"], "ya29.renewed-perso");
    assert_eq!(read(&file)["token"]["refresh_token"], "1//work");

    ok(&["use", "antigravity/perso"]);
    assert_eq!(ring(), stored);
    let over_ssh = command(&["ls"])
        .env("SSH_TTY", "/dev/pts/0")
        .output()
        .unwrap();
    assert!(String::from_utf8_lossy(&over_ssh.stdout).contains("* perso"));

    let refused = command(&["run", "antigravity/work"]).output().unwrap();
    assert!(!refused.status.success());

    ok(&["signout", "antigravity"]);
    assert!(!file.exists() && !item.exists());
}

fn wait_until(what: &str, done: impl Fn() -> bool) {
    let until = std::time::Instant::now() + std::time::Duration::from_secs(8);
    while !done() {
        assert!(std::time::Instant::now() < until, "waited for {what}");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

/// Gone, or dead and waiting for a parent to notice, as the first process of a
/// container may never do.
fn stopped(pid: i32) -> bool {
    // SAFETY: signal 0 only asks whether the process exists.
    let gone = unsafe { libc::kill(pid, 0) } != 0;
    gone || std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|s| s.contains(") Z "))
}

#[test]
fn a_renewal_cut_short_stops_agy_and_removes_its_copy_of_the_login() {
    use std::os::unix::fs::PermissionsExt;
    let home = Home::new();
    let agy = home.path("bin/agy");
    std::fs::write(
        &agy,
        "#!/bin/sh\n[ -n \"$HOME\" ] || exit 1\necho $$ > \"$0.pid.new\"\nmv \"$0.pid.new\" \"$0.pid\"\nexec sleep 25\n",
    )
    .unwrap();
    std::fs::set_permissions(&agy, std::fs::Permissions::from_mode(0o755)).unwrap();
    let live = home.path(".gemini/antigravity-cli/antigravity-oauth-token-unified");
    std::fs::create_dir_all(live.parent().unwrap()).unwrap();
    std::fs::write(
        &live,
        json!({
            "token": {
                "access_token": "ya29.work",
                "refresh_token": "1//work",
                "expiry": "2030-01-01T00:00:00Z",
            },
            "id_token_email": "work@example.com",
        })
        .to_string(),
    )
    .unwrap();
    std::fs::write(
        home.path(".gemini/antigravity-cli/antigravity-oauth-token-unified-session"),
        "",
    )
    .unwrap();
    let runtime = home.path("runtime");
    std::fs::create_dir_all(&runtime).unwrap();
    let command = |args: &[&str]| {
        let mut command = home.command(args);
        command
            .env("SSH_TTY", "/dev/pts/0")
            .env("XDG_RUNTIME_DIR", &runtime);
        command
    };
    let out = command(&["import", "work", "-p", "antigravity"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    std::fs::remove_file(&live).unwrap();
    let copies = || {
        std::fs::read_dir(&runtime)
            .unwrap()
            .filter(|e| {
                let name = e.as_ref().unwrap().file_name();
                name.to_string_lossy().starts_with("remuda-agy-")
            })
            .count()
    };
    let pid_file = home.path("bin/agy.pid");
    for signal in [libc::SIGINT, libc::SIGTERM, libc::SIGKILL] {
        let _ = std::fs::remove_file(&pid_file);
        let mut renewal = command(&["refresh", "--force", "antigravity/work"])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        wait_until("agy to start", || pid_file.exists());
        assert_eq!(copies(), 1);
        let agy: i32 = std::fs::read_to_string(&pid_file)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        // SAFETY: the child has not been waited for, so its pid is its own.
        unsafe { libc::kill(i32::try_from(renewal.id()).unwrap(), signal) };
        renewal.wait().unwrap();
        wait_until("the copy to go", || copies() == 0);
        wait_until("agy to stop", || stopped(agy));
    }
}

#[test]
fn key_providers_are_signed_in_listed_and_switched() {
    let home = Home::new();
    let store = home.path(".local/share/remuda/credentials");
    let said = type_into(
        &home,
        &["login", "cn", "-p", "minimax", "--no-browser"],
        "mm-key-1\ncn\n",
    );
    assert!(said.contains("Pick the region (global or cn)"), "{said}");
    type_into(
        &home,
        &["login", "o", "-p", "openrouter", "--no-browser"],
        "or-key-1\nmg-key-1\n",
    );
    type_into(
        &home,
        &["login", "d", "-p", "deepseek", "--no-browser"],
        "ds-key-1\n",
    );
    type_into(
        &home,
        &["login", "c", "-p", "copilot", "--no-browser"],
        "ghp_c1\n",
    );
    assert_eq!(
        read(&store.join("minimax/cn.json")),
        json!({"key": "mm-key-1", "region": "cn"})
    );
    assert_eq!(
        read(&store.join("openrouter/o.json")),
        json!({"key": "or-key-1", "management": "mg-key-1"})
    );
    assert_eq!(
        read(&store.join("deepseek/d.json")),
        json!({"key": "ds-key-1"})
    );
    assert_eq!(
        read(&store.join("copilot/c.json")),
        json!({"key": "ghp_c1"})
    );
    let meta = read(&store.join("copilot/c.meta.json"));
    assert!(
        meta["accountId"].as_str().unwrap().starts_with("key-"),
        "{meta}"
    );

    let listed: Value = serde_json::from_str(&home.ok(&["ls", "--json"])).unwrap();
    let mut providers: Vec<&str> = listed["credentials"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["provider"].as_str().unwrap())
        .collect();
    providers.sort_unstable();
    assert_eq!(providers, ["copilot", "deepseek", "minimax", "openrouter"]);
    let region = |provider: &str| {
        listed["credentials"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["provider"] == provider)
            .unwrap()["region"]
            .clone()
    };
    assert_eq!(region("minimax"), "cn");
    assert_eq!(region("deepseek"), Value::Null);

    assert_eq!(
        home.ok(&["env", "minimax/cn"]),
        "export MINIMAX_API_KEY='mm-key-1'\nexport MINIMAX_REGION='cn'\n"
    );
    assert_eq!(
        home.ok(&["env", "openrouter/o"]),
        "export OPENROUTER_API_KEY='or-key-1'\nexport OPENROUTER_MANAGEMENT_KEY='mg-key-1'\n"
    );
    assert_eq!(
        home.ok(&["env", "copilot/c"]),
        "unset COPILOT_QUOTA_TOKEN\nunset COPILOT_GITHUB_TOKEN\nexport GH_TOKEN='ghp_c1'\n"
    );

    home.ok(&["use", "deepseek/d"]);
    home.ok(&["use", "minimax/cn"]);
    let auth = read(&home.path(".local/share/opencode/auth.json"));
    assert_eq!(auth["deepseek"], json!({"type": "api", "key": "ds-key-1"}));
    assert_eq!(
        auth["minimax-cn"],
        json!({"type": "api", "key": "mm-key-1"})
    );
    assert!(
        home.fails(&["use", "openrouter/o"])
            .contains("eval \"$(remuda env openrouter/o)\"")
    );
    assert!(
        home.fails(&["use", "copilot/c"])
            .contains("eval \"$(remuda env copilot/c)\"")
    );
}

#[test]
fn copilot_is_signed_in_as_the_github_cli_is() {
    use std::os::unix::fs::PermissionsExt;
    let home = Home::new();
    let gh = home.path("bin/gh");
    std::fs::create_dir_all(gh.parent().unwrap()).unwrap();
    std::fs::write(&gh, "#!/bin/sh\necho gho_from_cli1\n").unwrap();
    std::fs::set_permissions(&gh, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(
        home.ok(&["import", "-p", "copilot", "cli"]),
        "stored copilot/cli (key ending cli1, -)\n"
    );
    let ls = home.ok(&["ls"]);
    assert!(ls.contains("* cli"), "{ls}");
    assert_eq!(
        read(&home.path(".local/share/remuda/credentials/copilot/cli.json")),
        json!({"key": "gho_from_cli1"})
    );
}

#[cfg(not(target_os = "macos"))]
#[test]
fn cursor_login_is_read_from_the_config_home_whatever_cursor_config_dir_says() {
    let home = Home::new();
    write(
        &home.path(".config/cursor/auth.json"),
        &json!({"accessToken": "a.b.c", "refreshToken": "r"}),
    );
    let out = home
        .command(&["import", "-p", "cursor", "work"])
        .env("CURSOR_CONFIG_DIR", home.path("elsewhere"))
        .env_remove("REMUDA_TEST_SECURITY")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(!said.contains("not signed in"), "{said}");
    assert!(
        said.contains("could not confirm whose Cursor login"),
        "{said}"
    );
}

fn routing_id(provider: &str, account: &str) -> String {
    use sha2::{Digest, Sha256};
    format!("{provider}/{:x}", Sha256::digest(account.as_bytes()))
}

fn write_rules(file: &Path, routing: &Value) {
    use sha2::{Digest, Sha256};
    let version = format!("{:x}", Sha256::digest(routing.to_string().as_bytes()));
    write(file, &json!({"version": version, "routing": routing}));
}

fn project_rules(home: &Home) -> PathBuf {
    let store = home.path(".local/share/remuda/credentials");
    let id = read(&store.join("claude/work.meta.json"))["accountId"]
        .as_str()
        .unwrap()
        .to_owned();
    let grant = routing_id("claude", &id);
    let file = store.join(".routing/rules.json");
    write_rules(
        &file,
        &json!({
            "groups":[{"name":"company","accounts":[grant]}],
            "policies":[{"name":"work","accounts":[],"groups":["company"],"useAuto":false,"requireQuota":false}],
            "projects":[{"kind":"directory","pattern":home.dir.path().canonicalize().unwrap(),"policy":"work","exception":false}],
            "unmatched":"deny","aliases":[]
        }),
    );
    file
}

#[test]
fn routing_follows_the_verified_seat_through_rename_and_refuses_a_replacement_or_pin() {
    let home = Home::new();
    home.sign_in("a-work", "r-work", "u-work");
    home.ok(&["import", "work"]);
    let file = project_rules(&home);
    home.ok(&["rename", "work", "team"]);
    home.sign_in("a-personal", "r-personal", "u-personal");
    home.ok(&["import", "work"]);
    let path = fake_claude(&home);
    let invoke = |args: &[&str]| {
        home.command(args)
            .current_dir(home.dir.path())
            .env("PATH", &path)
            .output()
            .unwrap()
    };
    let route = invoke(&["route", "claude"]);
    assert_eq!(
        serde_json::from_slice::<Value>(&route.stdout).unwrap()["selected"],
        "team"
    );
    assert!(!invoke(&["claude", "work"]).status.success());
    assert!(invoke(&["pin", "claude/work"]).status.success());
    let refused = invoke(&["run", "claude"]);
    assert!(String::from_utf8_lossy(&refused.stderr).contains("forbidden"));
    assert!(!home.path("seen-dir").exists());
    std::fs::remove_file(file).unwrap();
    assert!(!invoke(&["run", "claude/team"]).status.success());
    assert!(!home.path("seen-dir").exists());
}

#[test]
fn routing_shim_keeps_active_work_isolated_during_a_global_switch_and_personal_run() {
    let home = Home::new();
    home.sign_in("a-personal", "r-personal", "u-personal");
    home.ok(&["import", "personal"]);
    home.sign_in("a-work", "r-work", "u-work");
    home.ok(&["import", "work"]);
    let file = project_rules(&home);
    let personal = home.path("personal");
    // Exercise the same path aliasing as macOS's /var and /private/var.
    std::fs::create_dir(home.path("personal-project")).unwrap();
    std::os::unix::fs::symlink("personal-project", &personal).unwrap();
    let mut rules = read(&file)["routing"].take();
    let id = routing_id("claude", "u-personal__o-1");
    rules["policies"].as_array_mut().unwrap().push(
        json!({"name":"personal","accounts":[id],"groups":[],"useAuto":false,"requireQuota":false}),
    );
    rules["projects"].as_array_mut().unwrap().push(json!({"kind":"directory","pattern":personal.canonicalize().unwrap(),"policy":"personal","exception":true}));
    write_rules(&file, &rules);
    let path = fake_claude(&home);
    std::fs::write(
        home.path("bin/claude"),
        r#"#!/bin/sh
set -eu
test -z "${ANTHROPIC_API_KEY-}"
if [ . -ef "$HOME/personal" ]; then
  cp "$CLAUDE_CONFIG_DIR/.credentials.json" "$HOME/personal-result"
else
  test . -ef "$HOME"
  touch "$HOME/ready"
  for i in $(seq 1 200); do [ -f "$HOME/done" ] && break; sleep 0.05; done
  test -f "$HOME/done"
  cp "$CLAUDE_CONFIG_DIR/.credentials.json" "$HOME/work-result"
fi
"#,
    )
    .unwrap();
    let shims = home.ok(&["shims"]);
    let shim = Path::new(shims.trim()).join("claude");
    let cmd = home.command(&[]);
    let mut launch = Command::new(&shim);
    launch
        .env_clear()
        .envs(cmd.get_envs().filter_map(|(k, v)| Some((k, v?))))
        .env("PATH", format!("{}:{path}", shims.trim()))
        .env("ANTHROPIC_API_KEY", "wrong")
        .current_dir(home.dir.path());
    let mut work = launch.spawn().unwrap();
    for _ in 0..200 {
        if home.path("ready").exists() {
            break;
        }
        assert!(work.try_wait().unwrap().is_none());
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    assert!(home.path("ready").exists());
    home.ok(&["use", "personal"]);
    assert!(launch.current_dir(personal).status().unwrap().success());
    std::fs::write(home.path("done"), "").unwrap();
    assert!(work.wait().unwrap().success());
    for name in ["work", "personal"] {
        let v = read(&home.path(&format!("{name}-result")));
        assert_eq!(v["claudeAiOauth"]["accessToken"], format!("a-{name}"));
        assert_eq!(v["claudeAiOauth"]["refreshToken"], "");
        let v = read(&home.path(&format!(
            ".local/share/remuda/credentials/claude/{name}.json"
        )));
        assert_eq!(v["claudeAiOauth"]["refreshToken"], format!("r-{name}"));
    }
    assert_eq!(
        read(&home.creds())["claudeAiOauth"]["accessToken"],
        "a-personal"
    );
    home.ok(&["shims", "--remove"]);
    assert!(!shim.exists());
}

#[test]
fn routing_shims_preserve_omarchy_and_nested_launches_resolve_a_new_project() {
    use std::os::unix::fs::PermissionsExt;
    let home = Home::new();
    home.sign_in("a-work", "r-work", "u-work");
    home.ok(&["import", "work"]);
    let bin = fake_claude(&home);
    let shims = home.ok(&["shims"]);
    let dispatch = home.path("omarchy/agent-accounts/bin");
    std::fs::create_dir_all(&dispatch).unwrap();
    let wrapper = dispatch.join("claude");
    let script = r#"#!/bin/sh
set -eu
case "$PATH" in *".shims"*) exit 42;; esac
touch "$HOME/dispatched"
"#;
    std::fs::write(&wrapper, script).unwrap();
    std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755)).unwrap();
    let link = home.path("dispatcher");
    std::os::unix::fs::symlink(&dispatch, &link).unwrap();
    let path = format!("{}:{}:{bin}", shims.trim(), link.display());
    let invoke = || {
        home.command(&["run", "claude"])
            .current_dir(home.dir.path())
            .env("PATH", &path)
            .output()
            .unwrap()
    };
    assert!(invoke().status.success());
    assert!(home.path("dispatched").exists());
    std::fs::remove_file(home.path("dispatched")).unwrap();
    let file = project_rules(&home);
    let mut rules = read(&file)["routing"].take();
    let blocked = home.path("blocked");
    std::fs::create_dir(&blocked).unwrap();
    rules["policies"].as_array_mut().unwrap().push(
        json!({"name":"blocked","accounts":[],"groups":[],"useAuto":false,"requireQuota":false}),
    );
    rules["projects"].as_array_mut().unwrap().push(json!({
        "kind":"directory","pattern":blocked.canonicalize().unwrap(),"policy":"blocked","exception":false
    }));
    write_rules(&file, &rules);
    std::fs::write(
        home.path("bin/claude"),
        r#"#!/bin/sh
set -eu
test -z "${NESTED-}"
if [ -f "$HOME/unmanaged" ]; then
  test -z "${CLAUDE_CONFIG_DIR+x}"
else
  test -n "$CLAUDE_CONFIG_DIR"
fi
cd "$HOME/blocked"
if NESTED=1 claude 2>"$HOME/denial"; then exit 43; fi
grep -q 'routing refused' "$HOME/denial"
"#,
    )
    .unwrap();
    let out = invoke();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(home.path("denial").exists());
    assert!(!home.path("dispatched").exists());
    std::fs::remove_file(home.path("denial")).unwrap();
    rules["projects"].as_array_mut().unwrap().remove(0);
    rules["unmatched"] = json!("unmanaged");
    write_rules(&file, &rules);
    std::fs::write(home.path("unmanaged"), "").unwrap();
    assert!(invoke().status.success());
    assert!(home.path("denial").exists());
    assert!(!home.path("dispatched").exists());
    home.ok(&["shims", "--remove"]);
    assert_eq!(std::fs::read_to_string(wrapper).unwrap(), script);
}

#[test]
fn routing_codex_uses_the_effective_directory_and_rejects_ambiguous_launches() {
    use std::os::unix::fs::PermissionsExt;
    let home = Home::new();
    let mut auth = codex_auth("seat", "refresh");
    auth["tokens"]["access_token"] = json!(jwt(json!({
        "exp":now_ms()/1000+3600,
        "https://api.openai.com/auth":{"chatgpt_account_user_id":"seat","chatgpt_account_id":"workspace"}
    })));
    auth["tokens"]["account_id"] = json!("workspace");
    write(&home.path(".codex/auth.json"), &auth);
    home.ok(&["import", "-p", "codex", "team"]);
    let project = home.path("company");
    std::fs::create_dir(&project).unwrap();
    let grant = routing_id("codex", "seat");
    write_rules(
        &home.path(".local/share/remuda/credentials/.routing/rules.json"),
        &json!({
            "groups":[],"policies":[{"name":"work","accounts":[grant],"groups":[],"useAuto":false,"requireQuota":false}],
            "projects":[{"kind":"directory","pattern":project.canonicalize().unwrap(),"policy":"work","exception":false}],
            "aliases":[],"unmatched":"deny"
        }),
    );
    let fake = home.path("bin/codex");
    std::fs::write(
        &fake,
        r#"#!/bin/sh
set -eu
touch "$HOME/codex-started"
[ "$REMUDA_OUTER_CODEX_HOME" -ef "$HOME/.codex" ]
[ -z "${OPENAI_API_KEY-}" ]
[ "$PWD" -ef "$HOME/company" ]
[ "$REMUDA_STORE" -ef "$HOME/.local/share/remuda/credentials" ]
[ "$CODEX_HOME" != "$HOME/.codex" ]
cp "$CODEX_HOME/auth.json" "$HOME/session-auth"
"#,
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    let run = |args: &[&str]| {
        home.command(&["run", "codex", "--"])
            .args(args)
            .current_dir(home.dir.path())
            .env("CODEX_HOME", ".codex")
            .env("REMUDA_STORE", ".local/share/remuda/credentials")
            .env("OPENAI_API_KEY", "wrong")
            .env(
                "PATH",
                format!("{}:/usr/bin:/bin", home.path("bin").display()),
            )
            .output()
            .unwrap()
    };
    for args in [
        vec![],
        vec!["-C", "company", "--cd=company"],
        vec!["-C", "company", "resume"],
        vec!["-Ccompany", "-c", "model_provider='other'"],
    ] {
        assert!(!run(&args).status.success());
        assert!(!home.path("codex-started").exists());
        assert!(!home.path("session-auth").exists());
    }
    let out = run(&["--cd=company", "exec", "hi"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        read(&home.path("session-auth"))["tokens"]["refresh_token"],
        ""
    );
    assert_eq!(read(&home.path(".codex/auth.json")), auth);
    std::fs::remove_file(home.path("session-auth")).unwrap();
    std::fs::remove_file(home.path("codex-started")).unwrap();
    auth["tokens"]["account_id"] = json!("another-workspace");
    write(&home.path(".codex/auth.json"), &auth);
    let out = run(&["-C", "company"]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("seat and workspace"));
    assert!(!home.path("codex-started").exists());
    assert!(!home.path("session-auth").exists());
}

fn grok_auth(user: &str, access: &str, refresh: &str) -> Value {
    json!({"https://auth.x.ai::client": {
        "key": jwt(json!({"sub": user, "tag": access, "exp": now_ms() / 1000 + 7200})),
        "auth_mode": "oidc",
        "user_id": user,
        "email": format!("{user}@example.com"),
        "refresh_token": refresh,
    }})
}

fn fake_grok(home: &Home, script: &str) -> String {
    use std::os::unix::fs::PermissionsExt;
    let fake = home.path("bin/grok");
    std::fs::create_dir_all(fake.parent().unwrap()).unwrap();
    std::fs::write(&fake, format!("#!/bin/sh\nset -eu\n{script}")).unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    format!("{}:/usr/bin:/bin", home.path("bin").display())
}

#[test]
fn a_grok_session_and_a_nested_remuda_each_see_their_own_login() {
    let home = Home::new();
    let live = home.path("secrets/login.json");
    std::fs::create_dir_all(home.path(".grok/sessions")).unwrap();
    let grok = |args: &[&str]| {
        let mut cmd = home.command(args);
        cmd.env("GROK_AUTH_PATH", &live)
            .env("GROK_AUTH", "wrong")
            .env("GROK_LEADER_SOCKET", "/leader");
        cmd
    };
    for name in ["work", "perso"] {
        write(&live, &grok_auth(name, name, &format!("r-{name}")));
        assert!(
            grok(&["import", "-p", "grok", name])
                .status()
                .unwrap()
                .success()
        );
    }
    let path = fake_grok(
        &home,
        r#"
if [ -n "${REMUDA_OUTER_GROK_HOME+set}" ]; then
  [ -z "${GROK_AUTH_PATH+set}${GROK_AUTH+set}${GROK_LEADER_SOCKET+set}" ]
  test -L "$GROK_HOME/sessions"
  cp "$GROK_HOME/auth.json" "$HOME/session-auth"
  printf '[{"session_id":"s-1","pid":%s}]' "$$" > "$GROK_HOME/active_sessions.json"
  mkdir -p "$GROK_HOME/sessions/w/s-2"
  printf '{"info":{"id":"s-2"},"grok_home":"%s"}' "$GROK_HOME" > "$GROK_HOME/sessions/w/s-2/summary.json"
  "$REMUDA" ls --json > "$HOME/nested-ls"
  "$REMUDA" run grok/perso -- nested
  sed s/r-work/r-rotated/ "$GROK_HOME/auth.json" > "$HOME/rotated"
  cat "$HOME/rotated" > "$GROK_HOME/auth.json"
  sleep 0.6
else
  printf '%s|%s|%s|%s' "${GROK_HOME-}" "$GROK_AUTH_PATH" "$GROK_AUTH" "$*" > "$HOME/nested-run"
fi
"#,
    );
    let out = grok(&["run", "grok/work", "--", "-p", "hi"])
        .env("PATH", &path)
        .env("REMUDA", env!("CARGO_BIN_EXE_remuda"))
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let refresh = |file: &Path| read(file)["https://auth.x.ai::client"]["refresh_token"].clone();
    assert_eq!(refresh(&home.path("session-auth")), "r-work");
    assert_eq!(refresh(&live), "r-perso");
    let store = home.path(".local/share/remuda/credentials");
    assert_eq!(refresh(&store.join("grok/work.json")), "r-rotated");
    let listed = read(&home.path("nested-ls"));
    let active: Vec<_> = listed["credentials"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["active"] == true)
        .map(|c| c["name"].clone())
        .collect();
    assert_eq!(active, ["perso"]);
    assert_eq!(
        std::fs::read_to_string(home.path("nested-run")).unwrap(),
        format!("|{}|wrong|nested", live.display())
    );
    let ledger = std::fs::read_to_string(store.join(".attribution.jsonl")).unwrap();
    for session in ["\"s-1\"", "\"s-2\""] {
        assert!(
            ledger
                .lines()
                .any(|l| l.contains(session) && l.contains("\"work\"")),
            "{ledger}"
        );
    }
    assert!(!home.path(".grok/active_sessions.json").exists());
}

#[test]
fn a_routed_grok_starts_in_the_project_on_a_copy_that_cannot_renew() {
    let home = Home::new();
    let live = grok_auth("u-work", "a", "r-work");
    write(&home.path(".grok/auth.json"), &live);
    home.ok(&["import", "-p", "grok", "work"]);
    let project = home.path("company");
    std::fs::create_dir(&project).unwrap();
    write_rules(
        &home.path(".local/share/remuda/credentials/.routing/rules.json"),
        &json!({
            "groups":[],"policies":[{"name":"work","accounts":[routing_id("grok", "u-work")],"groups":[],"useAuto":false,"requireQuota":false}],
            "projects":[{"kind":"directory","pattern":project.canonicalize().unwrap(),"policy":"work","exception":false}],
            "aliases":[],"unmatched":"deny"
        }),
    );
    let path = fake_grok(
        &home,
        r#"
touch "$HOME/started"
[ "$PWD" -ef "$HOME/company" ]
[ -z "${XAI_API_KEY-}${GROK_AUTH_PROVIDER_COMMAND-}${GROK_CONFIG-}" ]
cp "$GROK_HOME/auth.json" "$HOME/session-auth"
printf %s "$REMUDA_OUTER_GROK_AUTH_PATH" > "$HOME/outer-auth"
"#,
    );
    let shims = home.ok(&["shims"]);
    let shim = Path::new(shims.trim()).join("grok");
    let run = |args: &[&str]| {
        let cmd = home.command(&[]);
        Command::new(&shim)
            .args(args)
            .env_clear()
            .envs(cmd.get_envs().filter_map(|(k, v)| Some((k, v?))))
            .env("PATH", format!("{}:{path}", shims.trim()))
            .env("XAI_API_KEY", "wrong")
            .env("GROK_AUTH_PROVIDER_COMMAND", "wrong")
            .env("GROK_CONFIG", "{}")
            .env("GROK_AUTH_PATH", ".grok/auth.json")
            .current_dir(home.dir.path())
            .output()
            .unwrap()
    };
    assert!(!run(&[]).status.success(), "outside the project");
    assert!(!run(&["--cwd", "company", "--resume", "x"]).status.success());
    let config = home.path(".grok/config.toml");
    std::fs::write(&config, "[model.mine]\napi_key = \"k\"\n").unwrap();
    let out = run(&["--cwd", "company", "-p", "hi"]);
    assert!(String::from_utf8_lossy(&out.stderr).contains("model.mine.api_key"));
    assert!(!home.path("started").exists());
    std::fs::remove_file(config).unwrap();

    let out = run(&["--cwd=company", "-p", "hi"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let entry = &read(&home.path("session-auth"))["https://auth.x.ai::client"];
    assert_eq!(entry["user_id"], "u-work");
    assert_eq!(entry.get("refresh_token"), None);
    let outer = std::fs::read_to_string(home.path("outer-auth")).unwrap();
    assert!(Path::new(&outer).is_absolute(), "{outer}");
    assert_eq!(read(Path::new(&outer)), live);
    assert_eq!(read(&home.path(".grok/auth.json")), live);
    home.ok(&["shims", "--remove"]);
    assert!(!shim.exists());
}

#[test]
fn shims_preflight_both_links_before_install_or_removal() {
    let home = Home::new();
    let dir = home.path(".local/share/remuda/credentials/.shims");
    std::fs::create_dir_all(&dir).unwrap();
    let claude = dir.join("claude");
    let codex = dir.join("codex");
    std::fs::write(&codex, "unrelated").unwrap();
    assert!(home.fails(&["shims"]).contains("refusing to change"));
    assert!(!claude.is_symlink());
    std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_remuda"), &claude).unwrap();
    assert!(
        home.fails(&["shims", "--remove"])
            .contains("refusing to change")
    );
    assert!(claude.is_symlink());
    assert_eq!(std::fs::read_to_string(codex).unwrap(), "unrelated");
}

mod codex_recovery {
    use super::*;
    use remuda_core::codex::testing::{access_token, auth, codex};
    use remuda_core::{Store, fsx, session};
    use std::fs::{self, File, TryLockError};

    const STORE: &str = ".local/share/remuda/credentials";
    const LIVE: &str = ".codex/auth.json";
    const GAUGE: &str = ".local/state/tokengauge";
    const SCHEDULED: &[&str] = &["refresh", "--scheduled"];

    fn setup() -> Home {
        let home = Home::new();
        fs::create_dir(home.path("proc")).unwrap();
        let exp = now_ms() / 1000 + 6 * 86_400;
        write(&home.path(LIVE), &auth("seat", "old", "initial", exp));
        home.ok(&["import", "-p", "codex", "work"]);
        home
    }

    fn command(home: &Home) -> Command {
        let mut cmd = home.command(SCHEDULED);
        cmd.env("REMUDA_TEST_PROC", home.path("proc"));
        cmd
    }

    fn refresh(home: &Home) -> String {
        let out = command(home).output().unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    }

    fn rejected(home: &Home, dir: &Path) {
        use sha2::{Digest, Sha256};
        let now = now_ms();
        let live = read(&home.path(LIVE));
        let access = live["tokens"]["access_token"].as_str().unwrap();
        fsx::write_json(
            &dir.join("tokengauge-codex-401.json"),
            &json!({
                "version":1, "accessTokenSha256":format!("{:x}", Sha256::digest(access.as_bytes())),
                "firstRejectedAtMs": now - 1_200_000, "lastRejectedAtMs":now,
            }),
        )
        .unwrap();
    }

    fn rotation() -> Value {
        json!({"access_token":access_token("seat","new",now_ms()/1000 + 7 * 86_400),
            "refresh_token":"rotated"})
    }

    #[test]
    fn scheduled_recovery_nudges_once_and_routing_waits_for_fresh_quota() {
        let home = setup();
        let store = home.path(STORE);
        let gauge = home.path(GAUGE);
        let daemon = gauge_daemon(&home);
        let grant = home
            .api
            .borrow_mut()
            .mock("POST", "/oauth/token")
            .match_body(mockito::Matcher::PartialJson(
                json!({"grant_type":"refresh_token","refresh_token":"initial"}),
            ))
            .with_body(rotation().to_string())
            .expect(1)
            .create();
        write_rules(
            &store.join(".routing/rules.json"),
            &json!({
                "groups":[],"policies":[{"name":"work","accounts":[routing_id("codex","seat")],"groups":[],"useAuto":false,"requireQuota":true}],
                "projects":[{"kind":"directory","pattern":home.dir.path().canonicalize().unwrap(),"policy":"work","exception":false}],
                "aliases":[],"unmatched":"deny"
            }),
        );
        let route = || {
            let out = home
                .command(&["route", "codex"])
                .current_dir(home.dir.path())
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "{}",
                String::from_utf8_lossy(&out.stderr)
            );
            serde_json::from_slice::<Value>(&out.stdout).unwrap()["selected"].clone()
        };
        let quota = |stale| {
            let now = now_ms();
            write(
                &gauge.join("tokengauge-usage.json"),
                &json!({
                    "meta":{"updatedAtMs":now}, "payloads":[{"provider":"codex","credential":"work","stale":stale,
                    "usage":{"updatedAt":jiff::Timestamp::from_millisecond(now).unwrap().to_string(),"primary":{"usedPercent":12}}}]
                }),
            );
        };
        quota(true);
        assert!(route().is_null());
        assert_eq!(refresh(&home), "");
        rejected(&home, &gauge);
        let config = home.path(".config/remuda/config.toml");
        fs::create_dir_all(config.parent().unwrap()).unwrap();
        for setting in ["active = false", "active_after = 21"] {
            fs::write(&config, format!("[refresh]\n{setting}\n")).unwrap();
            let out = command(&home).arg("--force").output().unwrap();
            assert!(out.status.success() && out.stdout.is_empty());
        }
        fs::remove_file(config).unwrap();
        assert!(
            !command(&home)
                .env("CODEX_HOME", home.path("other"))
                .output()
                .unwrap()
                .status
                .success()
        );
        let process = home.path("proc/4321");
        fs::create_dir(&process).unwrap();
        fs::write(process.join("comm"), "codex\n").unwrap();
        assert_eq!(refresh(&home), "");
        fs::remove_dir_all(process).unwrap();
        let core = Store::open(&store);
        let provider = codex(&home.path(".codex"), &home.api.borrow().url());
        let (lease, _, _) = {
            let _lock = core.lock().unwrap();
            session::start_managed(&core, &provider, "work").unwrap()
        };
        assert_eq!(refresh(&home), "");
        {
            let _lock = core.lock().unwrap();
            session::leave(&core, &provider, lease);
        }
        assert!(daemon.try_recv().is_err());
        assert_eq!(refresh(&home), "codex/work: refreshed while active\n");
        assert_eq!(daemon.try_recv().unwrap(), "{\"cmd\":\"refresh\"}\n");
        let live = read(&home.path(LIVE));
        assert_eq!(live["tokens"]["refresh_token"], "rotated");
        assert_eq!(live, read(&store.join("codex/work.json")));
        assert_eq!(
            read(&store.join(".last-refresh.json"))["refreshed"],
            json!(["codex/work"])
        );
        assert!(route().is_null());
        assert_eq!(refresh(&home), "");
        rejected(&home, &gauge);
        assert_eq!(refresh(&home), "");
        assert!(daemon.try_recv().is_err());
        fs::remove_file(gauge.join("tokengauge-codex-401.json")).unwrap();
        quota(false);
        assert_eq!(route(), "work");
        grant.assert();
    }

    #[test]
    fn a_failed_grant_stays_spent_across_runs_and_never_logs_the_response() {
        let home = setup();
        let dir = home.path("custom");
        let config = home.path(".config/tokengauge/config.toml");
        fs::create_dir_all(config.parent().unwrap()).unwrap();
        fs::write(
            config,
            format!("cache_file = '{}/usage.json'\n", dir.display()),
        )
        .unwrap();
        let grant = home
            .api
            .borrow_mut()
            .mock("POST", "/oauth/token")
            .with_status(503)
            .with_body("private-response-marker")
            .expect(1)
            .create();
        rejected(&home, &home.path(GAUGE));
        assert_eq!(refresh(&home), "");
        rejected(&home, &dir);
        let original = read(&home.path(LIVE));
        let out = command(&home).output().unwrap();
        assert!(!out.status.success());
        let err = String::from_utf8(out.stderr).unwrap();
        assert!(err.contains("Codex recovery failed"));
        for text in [
            err,
            fs::read_to_string(home.path(STORE).join(".log.jsonl")).unwrap(),
            fs::read_to_string(home.path(STORE).join(".last-refresh.json")).unwrap(),
        ] {
            assert!(!text.contains("private-response-marker"));
            assert!(!text.contains("accessTokenSha256"));
        }
        assert_eq!(refresh(&home), "");
        rejected(&home, &dir);
        assert_eq!(refresh(&home), "");
        assert_eq!(read(&home.path(LIVE)), original);
        grant.assert();
    }

    fn install_marker(home: &Home) -> PathBuf {
        use sha2::{Digest, Sha256};
        let store = home.path(STORE);
        let meta = read(&store.join("codex/work.meta.json"));
        let seat = Sha256::digest(meta["accountId"].as_str().unwrap().as_bytes());
        store.join(format!(".codex-install-{seat:x}"))
    }

    fn shorter_rotation() -> String {
        let mut response = rotation();
        response["access_token"] = json!(access_token("seat", "new", now_ms() / 1000 + 86_400));
        response.to_string()
    }

    #[test]
    fn an_invalid_marker_defers_recovery_without_spending_the_grant_or_budget() {
        let home = setup();
        let marker = install_marker(&home);
        let original = read(&home.path(LIVE));
        rejected(&home, &home.path(GAUGE));
        let grant = home
            .api
            .borrow_mut()
            .mock("POST", "/oauth/token")
            .with_body(shorter_rotation())
            .expect(1)
            .create();
        for bad in [
            "",
            &"x".repeat(64),
            &"a".repeat(129),
            &format!("{}\n{}", "a".repeat(64), "z".repeat(64)),
            &format!("{}\n{}\n{}", "a".repeat(64), "b".repeat(64), "c".repeat(64)),
        ] {
            fsx::write_private(&marker, bad).unwrap();
            let out = command(&home).output().unwrap();
            assert!(!out.status.success());
            assert!(
                String::from_utf8_lossy(&out.stderr).contains("invalid Codex installation marker")
            );
            assert_eq!(read(&home.path(LIVE)), original);
            assert_eq!(read(&home.path(STORE).join("codex/work.json")), original);
        }
        fs::remove_file(marker).unwrap();
        assert_eq!(refresh(&home), "codex/work: refreshed while active\n");
        assert_eq!(read(&home.path(LIVE))["tokens"]["refresh_token"], "rotated");
        grant.assert();
    }

    #[test]
    fn a_marker_failure_during_the_grant_does_not_skip_the_named_save() {
        let home = setup();
        rejected(&home, &home.path(GAUGE));
        let marker = install_marker(&home);
        let grant = home
            .api
            .borrow_mut()
            .mock("POST", "/oauth/token")
            .with_body_from_request(move |_| {
                fsx::write_private(&marker, "").unwrap();
                shorter_rotation().into_bytes()
            })
            .expect(1)
            .create();
        assert_eq!(refresh(&home), "codex/work: refreshed while active\n");
        let live = read(&home.path(LIVE));
        assert_eq!(live["tokens"]["refresh_token"], "rotated");
        assert_eq!(read(&home.path(STORE).join("codex/work.json")), live);
        assert_eq!(refresh(&home), "");
        grant.assert();
    }

    #[test]
    fn sync_recovers_a_shorter_lived_rotation_after_a_failed_named_save() {
        let home = setup();
        rejected(&home, &home.path(GAUGE));
        let marker = install_marker(&home);
        let directory = home.path(STORE).join("codex");
        let saved = directory.join("work.json");
        let target = saved.clone();
        let grant = home
            .api
            .borrow_mut()
            .mock("POST", "/oauth/token")
            .with_body_from_request(move |_| {
                fs::rename(&target, target.with_extension("bak")).unwrap();
                fs::create_dir(&target).unwrap();
                shorter_rotation().into_bytes()
            })
            .expect(1)
            .create();
        let out = command(&home).output().unwrap();
        assert!(!out.status.success());
        let live = read(&home.path(LIVE));
        assert_eq!(live["tokens"]["refresh_token"], "rotated");
        let copy = fs::read_dir(&directory)
            .unwrap()
            .flatten()
            .find(|f| f.file_name().to_string_lossy().starts_with(".set-aside-"))
            .unwrap()
            .path();
        assert!(String::from_utf8_lossy(&out.stderr).contains(copy.to_str().unwrap()));
        assert_eq!(read(&copy), live);
        assert!(marker.exists());
        fs::remove_dir(&saved).unwrap();
        fs::rename(saved.with_extension("bak"), &saved).unwrap();
        assert_eq!(refresh(&home), "");
        assert_eq!(read(&saved), live);
        assert!(!marker.exists());
        grant.assert();
    }

    #[test]
    fn a_concurrent_cli_change_wins_and_the_saved_rotation_needs_no_second_grant() {
        for equal_expiry in [false, true] {
            retry_saved_rotation(equal_expiry);
        }
    }

    fn retry_saved_rotation(equal_expiry: bool) {
        let home = setup();
        let path = home.path(LIVE);
        let original = read(&path);
        let access = original["tokens"]["access_token"].as_str().unwrap();
        let exp = remuda_core::oauth::claims(access).unwrap()["exp"]
            .as_i64()
            .unwrap();
        let mut response = rotation();
        if equal_expiry {
            response["access_token"] = json!(access_token("seat", "new", exp));
        }
        let other = auth("another", "cli", "other", now_ms() / 1000 + 86_400);
        let replacement = other.clone();
        let store = home.path(STORE);
        let lock = store.join(".lock");
        let grant = home
            .api
            .borrow_mut()
            .mock("POST", "/oauth/token")
            .with_body_from_request(move |_| {
                for file in [&lock, &path.with_file_name("auth.json.lock")] {
                    assert!(matches!(
                        File::open(file).unwrap().try_lock(),
                        Err(TryLockError::WouldBlock)
                    ));
                }
                write(&path, &replacement);
                response.to_string().into_bytes()
            })
            .expect(1)
            .create();
        rejected(&home, &home.path(GAUGE));
        let out = command(&home).output().unwrap();
        assert!(!out.status.success());
        assert!(String::from_utf8_lossy(&out.stderr).contains("changed its login"));
        assert_eq!(read(&home.path(LIVE)), other);
        let saved = read(&store.join("codex/work.json"));
        assert_eq!(saved["tokens"]["refresh_token"], "rotated");
        write(&home.path(LIVE), &original);
        assert_eq!(refresh(&home), "codex/work: refreshed while active\n");
        assert_eq!(read(&home.path(LIVE)), saved);
        if equal_expiry {
            let login = auth("seat", "cli", "later", exp);
            write(&home.path(LIVE), &login);
            assert_eq!(refresh(&home), "");
            assert_eq!(read(&store.join("codex/work.json")), login);
        }
        grant.assert();
    }

    #[test]
    #[cfg(debug_assertions)]
    fn a_session_starting_during_reservation_cancels_the_attempt() {
        let Ok(proc) = std::env::var("REMUDA_LATE_SESSION_TEST") else {
            let proc = tempfile::tempdir().unwrap();
            let status = Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "codex_recovery::a_session_starting_during_reservation_cancels_the_attempt",
                ])
                .env("REMUDA_LATE_SESSION_TEST", proc.path())
                .env("REMUDA_TEST_PROC", proc.path())
                .env("REMUDA_TEST_OPENAI_API", "http://127.0.0.1")
                .status()
                .unwrap();
            assert!(status.success());
            return;
        };
        let home = setup();
        let core = Store::open(&home.path(STORE));
        let provider = codex(&home.path(".codex"), &home.api.borrow().url());
        let grant = home
            .api
            .borrow_mut()
            .mock("POST", "/oauth/token")
            .expect(0)
            .create();
        let _lock = core.lock().unwrap();
        let cancelled = home.path("cancelled");
        let marker = cancelled.clone();
        let renewed = remuda_core::ops::refresh_active_with_recovery(
            &core,
            &provider,
            "work",
            900_000,
            |_, _, _| {
                let process = Path::new(&proc).join("4294967294");
                fs::create_dir(&process)?;
                fs::write(process.join("comm"), "codex\n")?;
                Ok(Some(Box::new(move || Ok(fs::write(marker, "")?))))
            },
        )
        .unwrap();
        assert!(!renewed);
        assert!(cancelled.exists());
        grant.assert();
    }

    #[test]
    fn ambiguous_logins_and_unverifiable_rotations_do_not_go_live() {
        let home = setup();
        let live = home.path(LIVE);
        let original = read(&live);
        let mut ambiguous = original.clone();
        ambiguous["tokens"]["account_id"] = json!("wrong-workspace");
        write(&live, &ambiguous);
        rejected(&home, &home.path(GAUGE));
        let grant = home
            .api
            .borrow_mut()
            .mock("POST", "/oauth/token")
            .with_body(json!({"access_token":"opaque", "refresh_token":"keep-this"}).to_string())
            .expect(1)
            .create();
        assert_eq!(refresh(&home), "");
        write(&live, &original);
        let out = command(&home).output().unwrap();
        assert!(!out.status.success());
        assert_eq!(read(&live), original);
        let dir = home.path(STORE).join("codex");
        let kept = fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .find(|f| f.file_name().to_string_lossy().starts_with(".set-aside-"))
            .unwrap();
        assert_eq!(read(&kept.path())["tokens"]["refresh_token"], "keep-this");
        assert_eq!(read(&dir.join("work.json")), original);
        assert_eq!(refresh(&home), "");
        grant.assert();
    }

    #[test]
    fn the_expiry_grace_and_normal_renewal_ignore_the_early_budget() {
        let home = setup();
        let grant = home
            .api
            .borrow_mut()
            .mock("POST", "/oauth/token")
            .with_body(rotation().to_string())
            .expect(2)
            .create();
        rejected(&home, &home.path(GAUGE));
        assert_eq!(refresh(&home), "codex/work: refreshed while active\n");
        let store = Store::open(&home.path(STORE));
        let mut entry = store.get("codex", "work").unwrap().unwrap();
        for (age, expected) in [(60, ""), (3600, "codex/work: refreshed while active\n")] {
            entry.creds = auth("seat", "expired", "rotated", now_ms() / 1000 - age);
            store.save(&entry).unwrap();
            write(&home.path(LIVE), &entry.creds);
            rejected(&home, &home.path(GAUGE));
            assert_eq!(refresh(&home), expected);
        }
        grant.assert();
    }
}

#[test]
fn planned_resets_are_scoped_sorted_and_cancellable() {
    let home = Home::new();
    home.sign_in("a-work", "r-work", "u-work");
    home.ok(&["import", "work"]);
    let plan = [
        "reset",
        "plan",
        "claude",
        "--at",
        "2099-12-26 16:00 PST",
        "--login",
        "work",
        "--window",
        "weekly",
    ];
    home.ok(&plan);
    assert!(home.fails(&plan).contains("already planned"));
    home.ok(&["reset", "plan", "codex", "--at", "2099-12-25T18:00Z"]);
    let list = home.ok(&["reset", "list"]);
    let lines: Vec<_> = list.lines().collect();
    assert_eq!(lines.len(), 2);
    assert!(lines[0].contains("codex  all logins  all windows"));
    assert!(
        lines[1].contains("claude  work  10080m  2099-12-27T00:00:00Z"),
        "{list}"
    );
    for line in lines {
        let id = line.split_whitespace().next().unwrap();
        home.ok(&["reset", "cancel", id]);
        assert!(home.fails(&["reset", "cancel", id]).contains("no such"));
    }
    assert!(home.ok(&["reset", "list"]).is_empty());
    for at in ["2001-01-01T00:00Z", "2099-01-01 01:00", "nonsense"] {
        home.fails(&["reset", "plan", "claude", "--at", at]);
    }
    for (flag, value) in [
        ("--window", "0"),
        ("--window", "oops"),
        ("--login", "missing"),
    ] {
        home.fails(&[
            "reset",
            "plan",
            "claude",
            "--at",
            "2099-01-01T00:00Z",
            flag,
            value,
        ]);
    }
    let file = home.path(".local/share/remuda/credentials/.planned-resets.json");
    std::fs::write(&file, "{").unwrap();
    home.fails(&["reset", "plan", "codex", "--at", "2099-01-01T00:00Z"]);
    assert_eq!(std::fs::read_to_string(file).unwrap(), "{");
}

#[test]
fn invalid_plans_only_hold_balanced_auto_previews() {
    let home = Home::new();
    home.sign_in("a-work", "r-work", "u-work");
    home.ok(&["import", "work"]);
    std::fs::create_dir_all(home.path(".config/remuda")).unwrap();
    std::fs::write(
        home.path(".config/remuda/config.toml"),
        "[auto.claude]\nlogins = [\"work\"]\n[auto.codex]\nbalance = true\nlogins = [\"other\"]\n[warm]\nclaude = [\"work\"]\n",
    )
    .unwrap();
    write(
        &home.path(".local/state/tokengauge/tokengauge-usage.json"),
        &json!({
            "meta":{"schemaVersion":2,"updatedAtMs":now_ms()},
            "payloads":[{"provider":"claude","credential":"work",
                "usage":{"primary":{"usedPercent":20,"windowMinutes":300}}}]
        }),
    );
    let preview = home.ok(&["auto"]);
    write(
        &home.path(".local/share/remuda/credentials/.planned-resets.json"),
        &json!([{}]),
    );
    let out = home.ok(&["auto"]);
    assert!(out.contains("hold: invalid planned resets"), "{out}");
    assert_eq!(out.matches("invalid planned resets").count(), 1);
    assert_eq!(out.split("\n\n").next(), preview.split("\n\n").next());
    assert!(out.contains("keep warm claude/work:"), "{out}");
    assert_eq!(out.lines().last(), preview.lines().last());
}

#[test]
fn reset_list_confirms_only_fresh_unnamed_windows_for_the_active_login() {
    let home = Home::new();
    home.sign_in("a-work", "r-work", "u-work");
    home.ok(&["import", "work"]);
    let now = now_ms();
    let file = home.path(".local/share/remuda/credentials/.planned-resets.json");
    let plans = json!([{"id":"work-plan","provider":"claude","login":"work","at":now-6000,"created":now-7000}]);
    write(&file, &plans);
    write(
        &home.path(".local/share/remuda/credentials/.last-switch.json"),
        &json!({"claude":now-2000}),
    );
    let list = |updated| {
        write(
            &home.path(".local/state/tokengauge/tokengauge-usage.json"),
            &json!({
                "meta":{"schemaVersion":2,"updatedAtMs":updated},
                "payloads":[{"provider":"claude","usage":{"primary":{
                    "usedPercent":1,"windowMinutes":300,
                    "openedAt":jiff::Timestamp::from_millisecond(now-4000).unwrap().to_string()
                }}}]
            }),
        );
        home.ok(&["reset", "list"])
    };
    assert!(list(now - 3000).contains("work-plan"));
    assert!(list(now).is_empty());
    home.sign_in("a-perso", "r-perso", "u-perso");
    home.ok(&["import", "perso"]);
    assert!(list(now_ms()).contains("work-plan"));
    assert_eq!(read(&file), plans);
}
