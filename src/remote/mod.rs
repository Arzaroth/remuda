//! Letting other machines use the page: the addresses it listens on besides
//! loopback, the host names it answers to, and who may sign in.

pub mod auth;
pub mod doors;

use std::net::IpAddr;
use std::path::{Path, PathBuf};

use anyhow::{Result, anyhow, bail};
use serde::{Deserialize, Serialize};

use crate::fsx;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    #[serde(default)]
    pub enabled: bool,
    /// An unspecified address stands for every address of its family.
    #[serde(default)]
    pub listen: Vec<IpAddr>,
    /// Lowercase, an IPv6 address in brackets, with a port only when it is
    /// another than the page's own.
    #[serde(default)]
    pub names: Vec<String>,
}

/// What to change of the settings; the rest stays as it is.
#[derive(Default)]
pub struct Change {
    pub enabled: Option<bool>,
    pub listen: Option<Vec<IpAddr>>,
    pub names: Option<Vec<String>>,
}

/// Saves a change once it is known to make sense. Turning remote access off
/// signs every browser out, and turning it on does too, for the sessions an
/// interrupted turning off left behind.
pub fn change(store: &Path, change: Change) -> Result<Settings> {
    let (file, auth) = (File::at(store), auth::File::at(store));
    let now = file.read()?;
    let settings = Settings {
        enabled: change.enabled.unwrap_or(now.enabled),
        listen: change.listen.unwrap_or(now.listen),
        names: change.names.unwrap_or(now.names),
    }
    .checked()?;
    if settings.enabled
        && let Some(why) = settings.refused(auth.has_password()?)
    {
        bail!("{why}");
    }
    if settings.enabled && !now.enabled {
        auth.end_sessions()?;
    }
    file.write(&settings)?;
    if !settings.enabled {
        auth.end_sessions()?;
    }
    Ok(settings)
}

/// What `remuda remote` prints: the settings, and what keeps them from
/// working as far as this machine can tell.
pub fn describe(store: &Path, here: &[(String, IpAddr)]) -> Result<String> {
    use std::fmt::Write;
    let s = File::at(store).read()?;
    let password = auth::File::at(store).has_password()?;
    let mut out = String::new();
    let state = if s.enabled { "on" } else { "off" };
    writeln!(out, "remote access is {state}")?;
    let set = if password { "set" } else { "not set" };
    writeln!(out, "password: {set}")?;
    let or_none = |l: Vec<String>| match l.is_empty() {
        true => "none".to_owned(),
        false => l.join(", "),
    };
    writeln!(out, "answers to: {}", or_none(s.names.clone()))?;
    let listens = s.listen.iter().map(|ip| {
        if ip.is_unspecified() {
            return format!("{ip} (every address)");
        }
        match crate::interfaces::of(here, *ip) {
            Some(interface) => format!("{ip} ({interface})"),
            None => format!("{ip} (not an address of this machine now)"),
        }
    });
    let listens = or_none(listens.collect());
    writeln!(out, "listens besides 127.0.0.1 on: {listens}")?;
    if let Some(why) = s.refused(password).filter(|_| s.enabled) {
        writeln!(out, "nobody gets in: {why}")?;
    }
    let own = here.iter().map(|(name, ip)| format!("{ip} ({name})"));
    writeln!(out, "this machine's addresses: {}", or_none(own.collect()))?;
    Ok(out)
}

pub struct File {
    path: PathBuf,
}

impl File {
    pub fn at(store: &Path) -> Self {
        File {
            path: store.join(".remote.json"),
        }
    }

    pub fn read(&self) -> Result<Settings> {
        let Some(v) = fsx::read_json(&self.path)? else {
            return Ok(Settings::default());
        };
        let settings: Settings = serde_json::from_value(v)
            .map_err(|e| anyhow!("{} is not remote access settings: {e}", self.path.display()))?;
        settings.checked()
    }

    pub fn write(&self, settings: &Settings) -> Result<()> {
        fsx::write_json(&self.path, &serde_json::to_value(settings)?)
    }
}

impl Settings {
    /// The same settings, each entry valid, in its canonical form and once.
    pub fn checked(self) -> Result<Settings> {
        let mut listen = Vec::new();
        for ip in self.listen {
            if ip.is_loopback() {
                bail!("the page always listens on 127.0.0.1; {ip} needs no entry");
            }
            if matches!(ip, IpAddr::V6(v6) if v6.is_unicast_link_local()) || ip.is_multicast() {
                bail!("the page cannot listen on {ip}; use another address of that interface");
            }
            if !listen.contains(&ip) {
                listen.push(ip);
            }
        }
        let mut names = Vec::new();
        for raw in &self.names {
            let name = host_name(raw)?;
            if !names.contains(&name) {
                names.push(name);
            }
        }
        Ok(Settings {
            enabled: self.enabled,
            listen,
            names,
        })
    }

    /// Why these settings may not be turned on, if they may not.
    pub fn refused(&self, password: bool) -> Option<&'static str> {
        if !password {
            Some("set a password before turning remote access on")
        } else if self.names.is_empty() {
            Some("add the host name people will open before turning remote access on")
        } else {
            None
        }
    }

    /// Whether a `Host` header names this page: a name as it is, where a
    /// front end such as `tailscale serve` holds the usual port, or with the
    /// port the page itself listens on.
    pub fn answers_to(&self, host: &str, port: u16) -> bool {
        let host = host.to_ascii_lowercase();
        self.names.iter().any(|name| {
            host == *name || (port_of(name).is_none() && host == format!("{name}:{port}"))
        })
    }

    /// The addresses to listen on now, an unspecified one replaced by those
    /// the machine has. Binding them one by one leaves 127.0.0.1 to the
    /// listener that already holds it.
    pub fn addresses(&self, here: &[(String, IpAddr)]) -> Vec<IpAddr> {
        let mut out = Vec::new();
        for ip in &self.listen {
            let expanded: Vec<IpAddr> = if ip.is_unspecified() {
                here.iter()
                    .map(|(_, a)| *a)
                    .filter(|a| a.is_ipv4() == ip.is_ipv4())
                    .collect()
            } else {
                vec![*ip]
            };
            for a in expanded {
                if !out.contains(&a) {
                    out.push(a);
                }
            }
        }
        out
    }
}

pub fn port_of(name: &str) -> Option<&str> {
    let (host, port) = name.rsplit_once(':')?;
    (!host.contains(':') || host.ends_with(']')).then_some(port)
}

/// A host name or address as a browser puts it in `Host`.
pub fn host_name(raw: &str) -> Result<String> {
    let name = raw.trim().to_ascii_lowercase();
    if let Ok(IpAddr::V6(v6)) = name.parse::<IpAddr>() {
        return host_name(&format!("[{v6}]"));
    }
    let wrong = || anyhow!("{raw:?} is not a host name; write it as ranch or ranch.example.net");
    let host = match port_of(&name) {
        Some(port) => {
            if port.parse::<u16>().ok().filter(|p| *p > 0).is_none() {
                return Err(wrong());
            }
            &name[..name.len() - port.len() - 1]
        }
        None => name.as_str(),
    };
    let ip = match host.strip_prefix('[').and_then(|h| h.strip_suffix(']')) {
        Some(v6) => Some(IpAddr::V6(v6.parse().map_err(|_| wrong())?)),
        None => host.parse::<IpAddr>().ok(),
    };
    if host == "localhost"
        || host.ends_with(".localhost")
        || ip.is_some_and(|ip| ip.is_loopback() || ip.is_unspecified())
    {
        bail!("{raw:?} is this machine alone; name the host other machines open");
    }
    let labels = |h: &str| {
        h.len() <= 253
            && h.split('.').all(|l| {
                !l.is_empty()
                    && l.len() <= 63
                    && l.chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
            })
    };
    if ip.is_none() && !labels(host) {
        return Err(wrong());
    }
    Ok(match ip {
        Some(IpAddr::V6(v6)) => format!("[{v6}]{}", &name[host.len()..]),
        _ => name,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(names: &[&str]) -> Settings {
        Settings {
            enabled: true,
            names: names.iter().map(|n| (*n).to_owned()).collect(),
            ..Settings::default()
        }
        .checked()
        .unwrap()
    }

    #[test]
    fn only_the_names_given_are_answered_with_no_port_or_the_pages_own() {
        let s = names(&["Ranch", "ranch.tail1.ts.net", "fd7a::1", "edge.test:8443"]);
        for host in [
            "ranch:7429",
            "RANCH:7429",
            "ranch",
            "ranch.tail1.ts.net",
            "[fd7a::1]:7429",
            "edge.test:8443",
        ] {
            assert!(s.answers_to(host, 7429), "{host}");
        }
        for host in [
            "ranch:80",
            "evil.test:7429",
            "ranch.evil.test",
            "xranch:7429",
            "edge.test",
            "edge.test:7429",
            "127.0.0.1:7429",
            "",
        ] {
            assert!(!s.answers_to(host, 7429), "{host}");
        }
    }

    #[test]
    fn a_name_that_means_any_host_or_only_this_one_is_refused() {
        for bad in [
            "",
            "*",
            "*.ts.net",
            "http://ranch",
            "ranch/",
            "ranch:0",
            "ranch:port",
            "a..b",
            "localhost",
            "app.localhost",
            "127.0.0.1",
            "127.0.0.1:7429",
            "::1",
            "0.0.0.0",
            "[nope]",
            "a b",
        ] {
            assert!(host_name(bad).is_err(), "{bad:?}");
        }
        assert_eq!(host_name(" Ranch ").unwrap(), "ranch");
        assert_eq!(host_name("FD7A::1").unwrap(), "[fd7a::1]");
        assert_eq!(host_name("192.168.1.9").unwrap(), "192.168.1.9");
    }

    #[test]
    fn a_session_left_by_an_interrupted_turning_off_does_not_come_back() {
        let dir = tempfile::tempdir().unwrap();
        let store = dir.path();
        let auth = auth::File::at(store);
        auth.set_password("correct horse battery").unwrap();
        let turn = |enabled, names: Option<&str>| {
            change(
                store,
                Change {
                    enabled,
                    names: names.map(|n| vec![n.to_owned()]),
                    ..Change::default()
                },
            )
            .unwrap()
        };
        let on = turn(Some(true), Some("ranch"));
        let verified = auth.verify("correct horse battery").unwrap().unwrap();
        auth.open_session(&verified, || true).unwrap();

        turn(None, Some("ranch.tail1.ts.net"));
        turn(Some(true), None);
        assert_eq!(auth.sessions(), 1);

        File::at(store)
            .write(&Settings {
                enabled: false,
                ..on
            })
            .unwrap();
        assert_eq!(auth.sessions(), 1);
        turn(Some(true), None);
        assert_eq!(auth.sessions(), 0);
    }

    #[test]
    fn loopback_and_link_local_addresses_are_not_listened_on() {
        for bad in ["127.0.0.1", "::1", "fe80::1", "224.0.0.1"] {
            let s = Settings {
                listen: vec![bad.parse().unwrap()],
                ..Settings::default()
            };
            assert!(s.checked().is_err(), "{bad}");
        }
    }

    #[test]
    fn every_address_is_the_machines_own_and_never_loopback_itself() {
        let here = [
            ("eth0".to_owned(), "192.168.1.9".parse().unwrap()),
            ("tailscale0".to_owned(), "100.64.0.9".parse().unwrap()),
            ("tailscale0".to_owned(), "fd7a::9".parse().unwrap()),
        ];
        let on = |ip: &str| {
            Settings {
                listen: vec![ip.parse().unwrap()],
                ..Settings::default()
            }
            .addresses(&here)
        };
        let v4: Vec<IpAddr> = vec![
            "192.168.1.9".parse().unwrap(),
            "100.64.0.9".parse().unwrap(),
        ];
        assert_eq!(on("0.0.0.0"), v4);
        assert_eq!(on("::"), ["fd7a::9".parse::<IpAddr>().unwrap()]);
        assert_eq!(on("100.64.0.7"), ["100.64.0.7".parse::<IpAddr>().unwrap()]);
    }

    #[test]
    fn the_settings_come_back_as_saved_and_a_broken_file_says_which() {
        let tmp = tempfile::tempdir().unwrap();
        let file = File::at(tmp.path());
        assert_eq!(file.read().unwrap(), Settings::default());
        let s = names(&["ranch"]);
        file.write(&s).unwrap();
        assert_eq!(file.read().unwrap(), s);
        std::fs::write(tmp.path().join(".remote.json"), r#"{"names":["*"]}"#).unwrap();
        assert!(file.read().is_err());
        std::fs::write(tmp.path().join(".remote.json"), r#"{"listen":"all"}"#).unwrap();
        let e = file.read().unwrap_err().to_string();
        assert!(e.contains(".remote.json"), "{e}");
    }

    #[test]
    fn turning_on_needs_a_password_and_a_name() {
        assert!(
            names(&["ranch"])
                .refused(false)
                .unwrap()
                .contains("password")
        );
        assert!(names(&[]).refused(true).unwrap().contains("host name"));
        assert_eq!(names(&["ranch"]).refused(true), None);
    }

    #[test]
    fn an_ipv6_name_is_kept_as_a_browser_writes_it() {
        for (given, kept) in [
            ("[FD7A:0:0:0:0:0:0:1]", "[fd7a::1]"),
            ("[fd7a:0:0::1]:8443", "[fd7a::1]:8443"),
            ("fd7a:0::1", "[fd7a::1]"),
        ] {
            assert_eq!(host_name(given).unwrap(), kept);
        }
    }
}
