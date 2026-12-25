use std::env;
use std::ffi::OsStr;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime};

use crate::{dirs, fsx, paths, pkce};

/// Long enough for a browser to have read its redirect page.
const REDIRECT_KEPT: Duration = Duration::from_secs(600);

/// `xdg-settings` asks the desktop; a sign-in does not wait on it for longer.
const ASK_DESKTOP: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Copy, PartialEq)]
enum Family {
    Chromium,
    Edge,
    Ardia,
    Firefox,
}

impl Family {
    fn private_flag(self) -> &'static str {
        match self {
            Family::Chromium | Family::Ardia => "--incognito",
            Family::Edge => "--inprivate",
            Family::Firefox => "--private-window",
        }
    }
}

/// A browser remuda knows how to ask for a private window: its desktop
/// entries and the executables those run. Each release channel runs its own
/// executable and never the stable one.
#[derive(Debug, PartialEq)]
pub struct Browser {
    pub id: &'static str,
    pub name: &'static str,
    desktop: &'static [&'static str],
    programs: &'static [&'static str],
    family: Family,
}

const fn known(
    id: &'static str,
    name: &'static str,
    desktop: &'static [&'static str],
    programs: &'static [&'static str],
    family: Family,
) -> Browser {
    Browser {
        id,
        name,
        desktop,
        programs,
        family,
    }
}

pub const BROWSERS: &[Browser] = &[
    known(
        "brave",
        "Brave",
        &["brave-browser", "brave"],
        &["brave-browser", "brave"],
        Family::Chromium,
    ),
    known(
        "brave-beta",
        "Brave Beta",
        &["brave-browser-beta"],
        &["brave-browser-beta"],
        Family::Chromium,
    ),
    known(
        "brave-nightly",
        "Brave Nightly",
        &["brave-browser-nightly"],
        &["brave-browser-nightly"],
        Family::Chromium,
    ),
    known(
        "chrome",
        "Google Chrome",
        &["google-chrome"],
        &["google-chrome-stable", "google-chrome"],
        Family::Chromium,
    ),
    known(
        "chrome-beta",
        "Google Chrome Beta",
        &["google-chrome-beta"],
        &["google-chrome-beta"],
        Family::Chromium,
    ),
    known(
        "chrome-unstable",
        "Google Chrome Dev",
        &["google-chrome-unstable"],
        &["google-chrome-unstable"],
        Family::Chromium,
    ),
    known(
        "chromium",
        "Chromium",
        &["chromium", "chromium-browser"],
        &["chromium", "chromium-browser"],
        Family::Chromium,
    ),
    known(
        "vivaldi",
        "Vivaldi",
        &["vivaldi-stable"],
        &["vivaldi-stable", "vivaldi"],
        Family::Chromium,
    ),
    known(
        "vivaldi-snapshot",
        "Vivaldi Snapshot",
        &["vivaldi-snapshot"],
        &["vivaldi-snapshot"],
        Family::Chromium,
    ),
    known(
        "edge",
        "Microsoft Edge",
        &["microsoft-edge"],
        &["microsoft-edge-stable", "microsoft-edge"],
        Family::Edge,
    ),
    known(
        "edge-beta",
        "Microsoft Edge Beta",
        &["microsoft-edge-beta"],
        &["microsoft-edge-beta"],
        Family::Edge,
    ),
    known(
        "edge-dev",
        "Microsoft Edge Dev",
        &["microsoft-edge-dev"],
        &["microsoft-edge-dev"],
        Family::Edge,
    ),
    known(
        "firefox",
        "Firefox",
        &["firefox"],
        &["firefox"],
        Family::Firefox,
    ),
    known(
        "firefox-esr",
        "Firefox ESR",
        &["firefox-esr"],
        &["firefox-esr"],
        Family::Firefox,
    ),
    known(
        "firefox-developer-edition",
        "Firefox Developer Edition",
        &["firefox-developer-edition"],
        &["firefox-developer-edition"],
        Family::Firefox,
    ),
    known(
        "librewolf",
        "LibreWolf",
        &["librewolf"],
        &["librewolf"],
        Family::Firefox,
    ),
    known(
        "zen",
        "Zen",
        &["zen", "zen-browser"],
        &["zen-browser", "zen"],
        Family::Firefox,
    ),
    known(
        "helium",
        "Helium",
        &["helium"],
        &["helium-browser", "helium"],
        Family::Chromium,
    ),
    known("opera", "Opera", &["opera"], &["opera"], Family::Chromium),
    known("ardia", "Ardia", &["ardia"], &["ardia"], Family::Ardia),
];

/// A page that sends the browser on to `url`. The browser is handed this
/// file rather than the URL, because a command line is readable by every
/// local user and these URLs carry the page's token or a sign-in's state.
fn redirect_page(url: &str) -> String {
    let attr = url
        .replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;");
    let js = serde_json::to_string(url)
        .unwrap_or_default()
        .replace('<', "\\u003c");
    format!(
        "<!doctype html><meta charset=utf-8><meta name=referrer content=no-referrer>\
         <meta http-equiv=refresh content=\"0;url={attr}\">\
         <script>location.replace({js})</script><a href=\"{attr}\">Continue</a>\n"
    )
}

fn redirect_file(url: &str) -> Option<PathBuf> {
    redirect_file_in(&paths::runtime_dir(), url, SystemTime::now())
}

/// One file per open, so two sign-ins started together each reach their own
/// URL; the ones a browser has long since read are removed.
fn redirect_file_in(dir: &Path, url: &str, now: SystemTime) -> Option<PathBuf> {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let stale = entry
            .metadata()
            .and_then(|m| m.modified())
            .is_ok_and(|t| now.duration_since(t).is_ok_and(|age| age > REDIRECT_KEPT));
        if name.starts_with("open-") && name.ends_with(".html") && stale {
            let _ = std::fs::remove_file(entry.path());
        }
    }
    let page = dir.join(format!("open-{}.html", pkce::random().ok()?));
    fsx::write_private(&page, &redirect_page(url)).ok()?;
    Some(page)
}

fn spawn(program: &Path, args: &[&OsStr], session: &[(String, String)]) -> bool {
    let child = Command::new(program)
        .args(args)
        .envs(session.iter().map(|(k, v)| (k, v)))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    let Ok(mut child) = child else {
        return false;
    };
    std::thread::spawn(move || child.wait());
    true
}

/// The desktop's own opener, which hands a file to the default browser.
const OPENER: &str = if cfg!(target_os = "macos") {
    "/usr/bin/open"
} else {
    "xdg-open"
};

pub fn open(url: &str) {
    if let Some(page) = redirect_file(url) {
        spawn(Path::new(OPENER), &[page.as_os_str()], &[]);
    }
}

/// Where a sign-in opens: a private window (the default) leaves the
/// browser's own sessions alone, a profile kept for the login stays signed in
/// for the next time, and a normal window uses the browser as it is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Window {
    #[default]
    Private,
    Profile,
    Normal,
}

impl Window {
    pub fn is_private(&self) -> bool {
        *self == Window::Private
    }
}

impl std::str::FromStr for Window {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "private" => Ok(Window::Private),
            "profile" => Ok(Window::Profile),
            "normal" => Ok(Window::Normal),
            _ => Err(format!("{s} is not private, profile or normal")),
        }
    }
}

/// The browser a sign-in opens in, and how; no browser is the desktop's
/// own opener, which cannot be asked for a window.
#[derive(Debug, PartialEq)]
pub struct Choice {
    browser: Option<(&'static Browser, PathBuf)>,
    window: Window,
    session: Vec<(String, String)>,
}

/// `named` when it is installed, else the desktop's default browser when
/// remuda knows it.
pub fn choose(named: Option<&str>, window: Window) -> Choice {
    let session = desktop_session();
    let path = env::var_os("PATH");
    let browser = named
        .and_then(|id| installed_as(id, path.as_deref()))
        .or_else(|| {
            default_browser(&session).and_then(|desktop| launcher(&desktop, path.as_deref()))
        });
    Choice {
        browser,
        window,
        session,
    }
}

/// What a window needs, which the desktop exports when its session starts.
const SESSION: &[&str] = &[
    "DISPLAY",
    "WAYLAND_DISPLAY",
    "XAUTHORITY",
    "XDG_CURRENT_DESKTOP",
    "XDG_SESSION_TYPE",
];

/// The desktop session's variables this process lacks. A service started
/// before the desktop keeps the environment it started with, so it asks the
/// service manager, which the desktop tells once it is up.
fn desktop_session() -> Vec<(String, String)> {
    let own = |v: &str| env::var_os(v).is_some_and(|v| !v.is_empty());
    if cfg!(target_os = "macos") || shows(&own) || !dirs::is_service(false) {
        return Vec::new();
    }
    let mut ask = Command::new(systemctl());
    ask.args(["--user", "show-environment"]);
    output_within(ask, ASK_DESKTOP)
        .map(|printed| missing(&printed, &own))
        .unwrap_or_default()
}

fn systemctl() -> std::ffi::OsString {
    #[cfg(debug_assertions)]
    if let Some(program) = env::var_os("REMUDA_TEST_SYSTEMCTL") {
        return program;
    }
    "systemctl".into()
}

/// The session's variables in `systemctl show-environment`'s output that
/// `own` lacks; a quoted value it cannot read back is left out.
fn missing(printed: &str, own: &dyn Fn(&str) -> bool) -> Vec<(String, String)> {
    printed
        .lines()
        .filter_map(|line| line.split_once('='))
        .filter(|(k, _)| SESSION.contains(k) && !own(k))
        .filter_map(|(k, v)| Some((k.to_owned(), unquoted(v)?)))
        .filter(|(_, v)| !v.is_empty())
        .collect()
}

/// A value as `systemctl show-environment` prints it: as it is, or in
/// `$'...'` with C escapes when it holds whitespace or shell characters.
fn unquoted(value: &str) -> Option<String> {
    let Some(inner) = value.strip_prefix("$'") else {
        return Some(value.to_owned());
    };
    let inner = inner.strip_suffix('\'')?;
    let mut bytes = Vec::new();
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            let mut buf = [0; 4];
            bytes.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
            continue;
        }
        let byte = match chars.next()? {
            'a' => 0x07,
            'b' => 0x08,
            'e' => 0x1b,
            'f' => 0x0c,
            'n' => b'\n',
            'r' => b'\r',
            't' => b'\t',
            'v' => 0x0b,
            c @ ('\\' | '\'' | '"') => c as u8,
            'x' => {
                let hex: String = chars.by_ref().take(2).collect();
                u8::from_str_radix(&hex, 16).ok()?
            }
            d @ '0'..='7' => {
                let rest: String = chars.by_ref().take(2).collect();
                u8::from_str_radix(&format!("{d}{rest}"), 8).ok()?
            }
            _ => return None,
        };
        bytes.push(byte);
    }
    String::from_utf8(bytes).ok()
}

fn installed_as(id: &str, path: Option<&OsStr>) -> Option<(&'static Browser, PathBuf)> {
    let browser = BROWSERS.iter().find(|b| b.id == id)?;
    Some((browser, program(browser, path)?))
}

/// The browsers on `PATH`, for a choice to offer.
pub fn installed() -> Vec<&'static Browser> {
    let path = env::var_os("PATH");
    BROWSERS
        .iter()
        .filter(|b| program(b, path.as_deref()).is_some())
        .collect()
}

/// Whether the session evidently has no browser of its own, so a browser on
/// another machine would have to sign in: an SSH login, or on Linux no
/// display. `set` says whether an environment variable is set and not empty.
pub fn remote(set: &dyn Fn(&str) -> bool) -> bool {
    set("SSH_CONNECTION")
        || set("SSH_TTY")
        || (cfg!(target_os = "linux") && !set("DISPLAY") && !set("WAYLAND_DISPLAY"))
}

fn shows(set: &dyn Fn(&str) -> bool) -> bool {
    match cfg!(target_os = "macos") {
        true => !set("SSH_CONNECTION") && !set("SSH_TTY"),
        false => set("DISPLAY") || set("WAYLAND_DISPLAY"),
    }
}

/// A login's own browser profile, under the store, so its sessions are kept
/// with it and never in a profile the user browses with.
pub fn profile_dir(store: &Path, provider: &str, name: &str) -> PathBuf {
    store.join(".browser").join(provider).join(name)
}

impl Choice {
    /// Whether a window can be shown here: on Linux `DISPLAY` or
    /// `WAYLAND_DISPLAY` set, in this process or in the desktop session, on
    /// macOS anything but an SSH login.
    pub fn displayed(&self) -> bool {
        shows(&|v| {
            env::var_os(v).is_some_and(|v| !v.is_empty())
                || self.session.iter().any(|(k, _)| k == v)
        })
    }

    pub fn describe(&self) -> String {
        match &self.browser {
            None => "the default browser".to_owned(),
            Some((b, _)) => match self.window {
                Window::Private => format!("a private window of {}", b.name),
                Window::Profile => format!("{}, in this login's own profile", b.name),
                Window::Normal => b.name.to_owned(),
            },
        }
    }

    /// False when there is no display or nothing could be started.
    pub fn open(&self, url: &str, profile: &Path) -> bool {
        if !self.displayed() {
            return false;
        }
        let Some(page) = redirect_file(url) else {
            return false;
        };
        match &self.browser {
            None => spawn(Path::new(OPENER), &[page.as_os_str()], &self.session),
            Some((b, program)) => {
                if self.window == Window::Profile && fsx::create_private_dir(profile).is_err() {
                    return false;
                }
                let args = arguments(b, self.window, profile, &page);
                let args: Vec<&OsStr> = args.iter().map(|a| a.as_os_str()).collect();
                spawn(program, &args, &self.session)
            }
        }
    }
}

fn arguments(b: &Browser, window: Window, profile: &Path, page: &Path) -> Vec<std::ffi::OsString> {
    let mut args: Vec<std::ffi::OsString> = match (window, b.family) {
        (Window::Private, family) => vec![family.private_flag().into()],
        (Window::Profile, Family::Firefox) => {
            vec!["--new-instance".into(), "--profile".into(), profile.into()]
        }
        (Window::Profile, family) => {
            // A running Ardia takes over a link sent with only `--user-data-dir`
            // and opens it in its normal profile.
            let mut dir = std::ffi::OsString::from(match family {
                Family::Ardia => "--data-dir=",
                _ => "--user-data-dir=",
            });
            dir.push(profile);
            vec![
                dir,
                "--no-first-run".into(),
                "--no-default-browser-check".into(),
            ]
        }
        (Window::Normal, _) => Vec::new(),
    };
    args.push(page.into());
    args
}

fn default_browser(session: &[(String, String)]) -> Option<String> {
    if cfg!(target_os = "macos") {
        return None;
    }
    let mut ask = Command::new("xdg-settings");
    ask.args(["get", "default-web-browser"])
        .envs(session.iter().map(|(k, v)| (k, v)));
    let id = output_within(ask, ASK_DESKTOP)?.trim().to_owned();
    (!id.is_empty()).then_some(id)
}

/// The standard output of a command that succeeded within `limit`. The
/// command runs in its own process group, so giving up on it also stops
/// whatever it started that still holds its output open.
fn output_within(mut cmd: Command, limit: Duration) -> Option<String> {
    let mut child = std::os::unix::process::CommandExt::process_group(&mut cmd, 0)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut stdout = child.stdout.take()?;
    let (read, answer) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut out = String::new();
        let _ = read.send(std::io::Read::read_to_string(&mut stdout, &mut out).map(|_| out));
    });
    let stop = |child: &mut std::process::Child| {
        if let Ok(group) = libc::pid_t::try_from(child.id()) {
            unsafe { libc::kill(-group, libc::SIGKILL) };
        }
        let _ = child.wait();
    };
    let deadline = std::time::Instant::now() + limit;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if std::time::Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(10));
            }
            _ => {
                stop(&mut child);
                return None;
            }
        }
    };
    let left = deadline.saturating_duration_since(std::time::Instant::now());
    let Ok(Ok(out)) = answer.recv_timeout(left) else {
        stop(&mut child);
        return None;
    };
    status.success().then_some(out)
}

fn launcher(desktop: &str, path: Option<&OsStr>) -> Option<(&'static Browser, PathBuf)> {
    let id = desktop.strip_suffix(".desktop").unwrap_or(desktop);
    let browser = BROWSERS.iter().find(|b| b.desktop.contains(&id))?;
    Some((browser, program(browser, path)?))
}

fn program(browser: &Browser, path: Option<&OsStr>) -> Option<PathBuf> {
    let dirs: Vec<PathBuf> = env::split_paths(path?).collect();
    browser
        .programs
        .iter()
        .flat_map(|p| dirs.iter().map(move |d| d.join(p)))
        .find(|p| {
            p.metadata()
                .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_over_ssh_or_with_no_display_is_remote() {
        let only = |vars: &'static [&'static str]| move |var: &str| vars.contains(&var);
        assert!(remote(&only(&["SSH_CONNECTION", "DISPLAY"])));
        assert!(remote(&only(&["SSH_TTY", "WAYLAND_DISPLAY"])));
        assert!(!remote(&only(&["DISPLAY"])));
        assert!(!remote(&only(&["WAYLAND_DISPLAY"])));
        assert_eq!(remote(&only(&[])), cfg!(target_os = "linux"));
    }

    #[test]
    fn a_window_shows_on_linux_with_a_display_and_on_a_mac_but_over_ssh() {
        let only = |vars: &'static [&'static str]| move |var: &str| vars.contains(&var);
        let mac = cfg!(target_os = "macos");
        assert_eq!(shows(&only(&[])), mac);
        assert!(shows(&only(&["DISPLAY"])));
        assert!(shows(&only(&["WAYLAND_DISPLAY"])));
        assert!(!shows(&only(&["SSH_TTY"])));
        assert_eq!(shows(&only(&["SSH_CONNECTION", "DISPLAY"])), !mac);
    }

    #[test]
    fn a_service_takes_the_desktop_session_it_lacks_from_the_manager() {
        let printed = "HOME=/home/u\nDISPLAY=:0\nWAYLAND_DISPLAY=wayland-1\n\
                       XDG_CURRENT_DESKTOP=$'Hy\\qprland'\nXAUTHORITY=\nPATH=/usr/bin\n";
        let pair = |k: &str, v: &str| (k.to_owned(), v.to_owned());
        assert_eq!(
            missing(printed, &|_| false),
            [pair("DISPLAY", ":0"), pair("WAYLAND_DISPLAY", "wayland-1")]
        );
        assert_eq!(
            missing(printed, &|v| v == "DISPLAY"),
            [pair("WAYLAND_DISPLAY", "wayland-1")]
        );
        assert!(missing("", &|_| false).is_empty());
        assert_eq!(
            missing("XAUTHORITY=$'/home/a b/.Xauthority'\n", &|_| false),
            [pair("XAUTHORITY", "/home/a b/.Xauthority")]
        );
        assert_eq!(unquoted("wayland-1").as_deref(), Some("wayland-1"));
        assert_eq!(
            unquoted(r"$'it\'s\t\x41\101\\'").as_deref(),
            Some("it's\tAA\\")
        );
        assert_eq!(unquoted("$'caf\\303\\251'").as_deref(), Some("café"));
        assert_eq!(unquoted("$'unterminated"), None);
        assert_eq!(unquoted(r"$'\q'"), None);

        if cfg!(target_os = "linux") {
            let choice = Choice {
                browser: None,
                window: Window::Private,
                session: vec![pair("WAYLAND_DISPLAY", "wayland-1")],
            };
            assert!(choice.displayed());
        }
    }

    #[test]
    fn the_redirect_page_quotes_the_url_for_both_of_its_uses() {
        let page = redirect_page("http://127.0.0.1:1/#a&b\"<c");
        assert!(page.contains("url=http://127.0.0.1:1/#a&amp;b&quot;&lt;c\""));
        assert!(page.contains(r#"location.replace("http://127.0.0.1:1/#a&b\"\u003cc")"#));
        assert!(!page.contains("\"<c"));
    }

    fn bin(dir: &Path, name: &str, mode: u32) {
        let p = dir.join(name);
        std::fs::write(&p, "").unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(mode)).unwrap();
    }

    #[test]
    fn helium_opera_and_zen_are_found_as_their_packages_install_them() {
        let found = |desktop: &str, installed: &str| {
            let tmp = tempfile::tempdir().unwrap();
            bin(tmp.path(), installed, 0o755);
            launcher(desktop, Some(tmp.path().as_os_str()))
                .map(|(b, _)| (b.id, b.family.private_flag()))
        };
        let helium = Some(("helium", "--incognito"));
        assert_eq!(found("helium.desktop", "helium"), helium);
        assert_eq!(found("helium.desktop", "helium-browser"), helium);
        assert_eq!(
            found("opera.desktop", "opera"),
            Some(("opera", "--incognito"))
        );
        let zen = Some(("zen", "--private-window"));
        assert_eq!(found("zen.desktop", "zen-browser"), zen);
        assert_eq!(found("zen-browser.desktop", "zen"), zen);
        assert_eq!(found("opera-beta.desktop", "opera"), None);
    }

    #[test]
    fn a_known_default_browser_is_launched_with_its_private_flag() {
        let tmp = tempfile::tempdir().unwrap();
        bin(tmp.path(), "brave-browser", 0o755);
        bin(tmp.path(), "firefox", 0o755);
        bin(tmp.path(), "google-chrome-stable", 0o755);
        let path = env::join_paths(["/nonexistent".into(), tmp.path().to_owned()]).unwrap();

        let flag = |desktop: &str| {
            launcher(desktop, Some(&path)).map(|(b, program)| (program, b.family.private_flag()))
        };
        assert_eq!(
            flag("brave-browser.desktop"),
            Some((tmp.path().join("brave-browser"), "--incognito"))
        );
        assert_eq!(
            flag("firefox.desktop"),
            Some((tmp.path().join("firefox"), "--private-window"))
        );
        assert_eq!(launcher("google-chrome-beta.desktop", Some(&path)), None);
        assert_eq!(launcher("firefox-esr.desktop", Some(&path)), None);
    }

    #[test]
    fn an_unknown_or_missing_browser_has_no_launcher() {
        let tmp = tempfile::tempdir().unwrap();
        bin(tmp.path(), "chromium", 0o644);
        bin(tmp.path(), "bravery", 0o755);
        let path = tmp.path().as_os_str();

        assert_eq!(launcher("chromium.desktop", Some(path)), None);
        assert_eq!(launcher("google-chrome.desktop", Some(path)), None);
        assert_eq!(launcher("bravery.desktop", Some(path)), None);
        assert_eq!(launcher("com.brave.Browser.desktop", Some(path)), None);
        assert_eq!(launcher("firefox_firefox.desktop", Some(path)), None);
        assert_eq!(launcher("brave-browser.desktop", None), None);
    }

    #[test]
    fn each_family_is_asked_for_its_window_its_own_way() {
        let by = |id: &str| BROWSERS.iter().find(|b| b.id == id).unwrap();
        let profile = Path::new("/s/.browser/claude/work");
        let page = Path::new("/run/open-x.html");
        let args = |id: &str, window| -> Vec<String> {
            arguments(by(id), window, profile, page)
                .iter()
                .map(|a| a.to_string_lossy().into_owned())
                .collect()
        };

        assert_eq!(
            args("brave", Window::Private),
            ["--incognito", "/run/open-x.html"]
        );
        assert_eq!(
            args("edge", Window::Private),
            ["--inprivate", "/run/open-x.html"]
        );
        assert_eq!(
            args("librewolf", Window::Private),
            ["--private-window", "/run/open-x.html"]
        );
        assert_eq!(
            args("chromium", Window::Profile),
            [
                "--user-data-dir=/s/.browser/claude/work",
                "--no-first-run",
                "--no-default-browser-check",
                "/run/open-x.html"
            ]
        );
        assert_eq!(
            args("ardia", Window::Private),
            ["--incognito", "/run/open-x.html"]
        );
        assert_eq!(
            args("ardia", Window::Profile),
            [
                "--data-dir=/s/.browser/claude/work",
                "--no-first-run",
                "--no-default-browser-check",
                "/run/open-x.html"
            ]
        );
        assert_eq!(
            args("firefox", Window::Profile),
            [
                "--new-instance",
                "--profile",
                "/s/.browser/claude/work",
                "/run/open-x.html"
            ]
        );
        assert_eq!(args("vivaldi", Window::Normal), ["/run/open-x.html"]);
    }

    #[test]
    fn a_named_browser_is_found_by_its_id_and_said_with_its_window() {
        let tmp = tempfile::tempdir().unwrap();
        bin(tmp.path(), "vivaldi", 0o755);
        let path = tmp.path().as_os_str();

        let (b, program) = installed_as("vivaldi", Some(path)).unwrap();
        assert_eq!((b.name, program), ("Vivaldi", tmp.path().join("vivaldi")));
        assert_eq!(installed_as("chromium", Some(path)), None);
        assert_eq!(installed_as("lynx", Some(path)), None);

        let choice = |window| Choice {
            browser: installed_as("vivaldi", Some(path)),
            window,
            session: Vec::new(),
        };
        assert_eq!(
            choice(Window::Private).describe(),
            "a private window of Vivaldi"
        );
        assert_eq!(
            choice(Window::Profile).describe(),
            "Vivaldi, in this login's own profile"
        );
        assert_eq!(choice(Window::Normal).describe(), "Vivaldi");
        let desktop = Choice {
            browser: None,
            window: Window::Profile,
            session: Vec::new(),
        };
        assert_eq!(desktop.describe(), "the default browser");
        assert_eq!(
            profile_dir(Path::new("/s"), "codex", "work"),
            Path::new("/s/.browser/codex/work")
        );
        assert_eq!("profile".parse::<Window>(), Ok(Window::Profile));
        assert!("incognito".parse::<Window>().is_err());
    }

    #[test]
    fn each_open_gets_its_own_redirect_file_and_old_ones_go() {
        let tmp = tempfile::tempdir().unwrap();
        let now = SystemTime::now();
        let old = tmp.path().join("open-old.html");
        std::fs::write(&old, "").unwrap();
        std::fs::File::options()
            .write(true)
            .open(&old)
            .unwrap()
            .set_modified(now - REDIRECT_KEPT - Duration::from_secs(1))
            .unwrap();
        let other = tmp.path().join("keep.html");
        std::fs::write(&other, "").unwrap();

        let a = redirect_file_in(tmp.path(), "https://a.example/", now).unwrap();
        let b = redirect_file_in(tmp.path(), "https://b.example/", now).unwrap();

        assert_ne!(a, b);
        assert!(
            std::fs::read_to_string(&a)
                .unwrap()
                .contains("https://a.example/")
        );
        assert!(
            std::fs::read_to_string(&b)
                .unwrap()
                .contains("https://b.example/")
        );
        assert!(!old.exists());
        assert!(other.exists());
    }

    #[test]
    fn asking_the_desktop_gives_up_after_its_limit() {
        let mut quick = Command::new("sh");
        quick.args(["-c", "echo brave-browser.desktop"]);
        assert_eq!(
            output_within(quick, Duration::from_secs(5)).as_deref(),
            Some("brave-browser.desktop\n")
        );

        let mut large = Command::new("sh");
        large.args(["-c", "head -c 200000 /dev/zero | tr '\\0' a"]);
        assert_eq!(
            output_within(large, Duration::from_secs(5)).map(|out| out.len()),
            Some(200_000)
        );

        let mut failing = Command::new("sh");
        failing.args(["-c", "echo x; exit 1"]);
        assert_eq!(output_within(failing, Duration::from_secs(5)), None);

        let tmp = tempfile::tempdir().unwrap();
        let pid_file = tmp.path().join("pid");
        let mut forked = Command::new("sh");
        forked
            .args(["-c", "sleep 30 & echo $! > \"$1\"; echo x", "sh"])
            .arg(&pid_file);
        let started = std::time::Instant::now();
        assert_eq!(output_within(forked, Duration::from_millis(200)), None);
        assert!(started.elapsed() < Duration::from_secs(5));
        let pid: libc::pid_t = std::fs::read_to_string(&pid_file)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        let zombie = || {
            std::fs::read_to_string(format!("/proc/{pid}/stat"))
                .ok()
                .and_then(|stat| Some(stat.rsplit_once(')')?.1.trim_start().starts_with('Z')))
                .unwrap_or(false)
        };
        let alive = || unsafe { libc::kill(pid, 0) } == 0 && !zombie();
        let killed = std::time::Instant::now();
        while alive() && killed.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(!alive(), "the forked sleep {pid} outlived the timeout");

        let mut stuck = Command::new("sleep");
        stuck.arg("30");
        let started = std::time::Instant::now();
        assert_eq!(output_within(stuck, Duration::from_millis(100)), None);
        assert!(started.elapsed() < Duration::from_secs(5));
    }
}
