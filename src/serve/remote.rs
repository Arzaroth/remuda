//! Who may use the page: this machine with today's token, and other machines
//! through the names, password and sessions of remote access.

use std::net::IpAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Value, json};

use super::{App, Door, Request, Response};
use crate::remote::auth::{self, SESSION_FOR, SHORTEST, Source, Verified};
use crate::remote::{Change, File, Settings, change, port_of};
use crate::{interfaces, pkce};

/// How often a listener that is not up is tried again, and a change made by
/// `remuda remote` is picked up.
const RETRY: Duration = Duration::from_secs(5);

pub(super) struct Caller {
    /// Opened through one of the configured names, so the browser is taken to
    /// be on another machine.
    pub(super) remote: bool,
    pub(super) who: Who,
}

pub(super) enum Who {
    Nobody,
    Token,
    Session(Signed),
}

pub(super) struct Signed {
    hash: String,
    secret: String,
    secure: bool,
}

fn refusal(status: u16, message: &str) -> Response {
    Response::json(status, json!({ "error": message }))
}

fn text<'a>(body: &'a Value, key: &str) -> &'a str {
    body.get(key).and_then(Value::as_str).unwrap_or_default()
}

/// Whether the browser reached the page over TLS, which only a front end on
/// this machine can add: its header counts from loopback alone.
fn over_tls(req: &Request) -> bool {
    let origin = req.origin.is_some_and(|o| o.starts_with("https://"));
    origin || (req.door == Door::Loopback && req.forwarded_proto == Some("https"))
}

impl App {
    fn remote_file(&self) -> File {
        File::at(self.store.root())
    }

    fn auth_file(&self) -> auth::File {
        auth::File::at(self.store.root())
    }

    /// The settings in force: none while remote access is off, or on in a
    /// file someone edited without a password being set.
    fn remote_on(&self) -> Option<Settings> {
        let settings = self.remote_file().read().ok().filter(|s| s.enabled)?;
        let password = self.auth_file().has_password().unwrap_or(false);
        settings.refused(password).is_none().then_some(settings)
    }

    fn is_local(&self, host: &str) -> bool {
        host == format!("127.0.0.1:{}", self.port) || host == format!("localhost:{}", self.port)
    }

    /// The refusal for a request that may not be served, decided from its head
    /// alone so no body is read first.
    pub fn check(&self, req: &Request) -> Option<Response> {
        self.admit(req).err()
    }

    /// A page on another site can reach 127.0.0.1 through the user's browser,
    /// and a rebound DNS name can reach it with its own Host. Only a request
    /// that names this listener or a configured name, comes from no other
    /// site, and carries the token or a session is let through to the API.
    pub(super) fn admit(&self, req: &Request) -> Result<Caller, Response> {
        let host = req.host.unwrap_or_default();
        let local = req.door == Door::Loopback && self.is_local(host);
        let on = (!local).then(|| self.remote_on()).flatten();
        if !local && !on.as_ref().is_some_and(|s| s.answers_to(host, self.port)) {
            return Err(refusal(
                403,
                if on.is_some() {
                    "remuda does not answer to this host name; add it under Remote access"
                } else {
                    "not a local request"
                },
            ));
        }
        let ours = |origin: &str| {
            if local {
                return origin
                    .strip_prefix("http://")
                    .is_some_and(|h| self.is_local(h));
            }
            ["http://", "https://"].iter().any(|scheme| {
                origin
                    .strip_prefix(scheme)
                    .is_some_and(|h| h.eq_ignore_ascii_case(host))
            })
        };
        let foreign = || refusal(403, "cross-origin request refused");
        if req.origin.is_some_and(|o| !ours(o)) {
            return Err(foreign());
        }
        let token = req
            .token
            .is_some_and(|t| pkce::challenge(t) == pkce::challenge(&self.token));
        let who = if token {
            Who::Token
        } else if !local && let Some(signed) = self.sessions_sent(req).into_iter().next() {
            Who::Session(signed)
        } else {
            Who::Nobody
        };
        if req.path.starts_with("/api/") {
            match who {
                Who::Nobody if !local => {
                    return Err(Response::json(
                        401,
                        json!({"error": "sign in to use this page", "signIn": true}),
                    ));
                }
                Who::Nobody => return Err(refusal(401, "missing or wrong token")),
                // A browser sends the cookie by itself, for a page on another
                // port of this host too, but names the page it is for.
                Who::Session(_) if req.method != "GET" && req.origin.is_none() => {
                    return Err(foreign());
                }
                _ => {}
            }
        }
        Ok(Caller {
            remote: !local,
            who,
        })
    }

    /// Whether an admitted caller would still be admitted: a request can wait
    /// long after its check, while its session is ended.
    pub(super) fn recheck(&self, caller: &Caller) -> Result<()> {
        match &caller.who {
            Who::Session(s) if self.remote_on().is_none() || !self.auth_file().is_open(&s.hash) => {
                bail!("this browser was signed out before that could be done")
            }
            _ => Ok(()),
        }
    }

    /// Whether an admitted request comes from another machine.
    pub fn comes_from_afar(&self, req: &Request) -> bool {
        self.admit(req).is_ok_and(|caller| caller.remote)
    }

    /// A browser refuses to replace a `Secure` cookie over http, so each
    /// scheme has its own. Cookies are shared by every port of a host.
    fn cookie_name(&self, secure: bool) -> String {
        let prefix = if secure { "__Host-" } else { "" };
        format!("{prefix}remuda-{}", self.port)
    }

    fn cookie(&self, secret: &str, secure: bool, lasts: Duration) -> String {
        format!(
            "{}={secret}; Path=/; Max-Age={}; HttpOnly; SameSite=Strict{}",
            self.cookie_name(secure),
            lasts.as_secs(),
            if secure { "; Secure" } else { "" }
        )
    }

    /// Every session the request carries. A browser that signed in over http
    /// and over https sends both cookies to the https page.
    fn sessions_sent(&self, req: &Request) -> Vec<Signed> {
        let auth = self.auth_file();
        let sent = req.cookie.unwrap_or_default().split(';');
        sent.filter_map(|c| c.trim().split_once('='))
            .filter_map(|(name, secret)| {
                let secure = name == self.cookie_name(true);
                if !secure && name != self.cookie_name(false) {
                    return None;
                }
                Some(Signed {
                    hash: auth.session(secret)?,
                    secret: secret.to_owned(),
                    secure,
                })
            })
            .collect()
    }

    /// The machine a password comes from. A front end on this machine says
    /// which one in its header; nobody else is believed.
    fn source(&self, req: &Request, caller: &Caller) -> Source {
        if matches!(caller.who, Who::Token) {
            return Source::Owner;
        }
        let forwarded = req
            .forwarded_for
            .filter(|_| req.door == Door::Loopback)
            .and_then(|v| v.rsplit(',').next()?.trim().parse().ok());
        Source::From(forwarded.or(req.peer))
    }

    /// One password is checked at a time, so a burst of guesses neither gets
    /// ahead of its own count nor fills the memory with slow hashes.
    fn try_password(&self, source: Source, password: &str) -> Result<Verified, Response> {
        let broken = |e: anyhow::Error| refusal(500, &format!("{e:#}"));
        let mut throttle = self
            .throttle
            .lock()
            .map_err(|_| broken(anyhow!("poisoned")))?;
        let now = Instant::now();
        if let Some(wait) = throttle.wait(source, now) {
            let secs = wait.as_secs() + 1;
            let message = format!("too many wrong passwords; try again in {secs} s");
            return Err(
                Response::json(429, json!({"error": message, "retryAfter": secs}))
                    .with("Retry-After", secs.to_string()),
            );
        }
        if let Some(verified) = self.auth_file().verify(password).map_err(broken)? {
            throttle.right(source);
            return Ok(verified);
        }
        throttle.wrong(source, now);
        if let (Some(wait), Source::From(Some(ip))) = (throttle.wait(source, now), source) {
            eprintln!(
                "remote access: wrong passwords from {ip}; its next try waits {} s",
                wait.as_secs()
            );
        }
        Err(refusal(401, "wrong password"))
    }

    /// The routes that read or change who is signed in, answered apart from
    /// the rest of the API: they take no store lock and can set the cookie.
    pub(super) fn session_route(&self, req: &Request, caller: &Caller) -> Option<Response> {
        let body = || serde_json::from_str::<Value>(req.body).unwrap_or(Value::Null);
        let answer = match (req.method, req.path, &caller.who) {
            ("POST", "/sign-in", _) if caller.remote => {
                self.sign_in(req, caller, text(&body(), "password"))
            }
            ("GET", "/api/token", Who::Session(s)) => self.auth_file().renew(&s.hash).map(|due| {
                let answer = Response::json(200, json!({}));
                match due {
                    true => {
                        answer.with("Set-Cookie", self.cookie(&s.secret, s.secure, SESSION_FOR))
                    }
                    false => answer,
                }
            }),
            ("POST", "/api/session/end", Who::Session(_)) => self
                .sessions_sent(req)
                .iter()
                .try_fold(Response::json(200, json!({})), |answer, s| {
                    self.auth_file().end_session(&s.hash)?;
                    Ok(answer.with("Set-Cookie", self.cookie("", s.secure, Duration::ZERO)))
                }),
            ("POST", "/api/remote/password", _) => self.change_password(req, caller, &body()),
            _ => return None,
        };
        Some(answer.unwrap_or_else(|e| refusal(400, &format!("{e:#}"))))
    }

    fn sign_in(&self, req: &Request, caller: &Caller, password: &str) -> Result<Response> {
        let verified = match self.try_password(self.source(req, caller), password) {
            Ok(verified) => verified,
            Err(refused) => return Ok(refused),
        };
        let secret = self
            .auth_file()
            .open_session(&verified, || self.remote_on().is_some())?;
        Ok(Response::json(200, json!({})).with(
            "Set-Cookie",
            self.cookie(&secret, over_tls(req), SESSION_FOR),
        ))
    }

    fn change_password(&self, req: &Request, caller: &Caller, body: &Value) -> Result<Response> {
        let auth = self.auth_file();
        let verified = if auth.has_password()? {
            match self.try_password(self.source(req, caller), text(body, "current")) {
                Ok(verified) => Some(verified),
                Err(refused) if refused.status == 401 => {
                    return Ok(refusal(403, "the current password is wrong"));
                }
                Err(refused) => return Ok(refused),
            }
        } else if caller.remote || !matches!(caller.who, Who::Token) {
            return Ok(refusal(
                403,
                "only this machine can set the first password: `remuda remote password`",
            ));
        } else {
            None
        };
        let keep = match &caller.who {
            Who::Session(s) => Some(s.hash.as_str()),
            _ => None,
        };
        let next = text(body, "password");
        match &verified {
            Some(verified) => {
                auth.change_password(next, verified, keep, || self.recheck(caller))?;
            }
            None => auth.set_first_password(next)?,
        }
        eprintln!("remote access: the password was changed from the page");
        Ok(Response::json(
            200,
            json!({"message": "password saved; every other browser is signed out"}),
        ))
    }

    /// Listens where the settings in force say, now and whenever they or the
    /// machine's addresses change.
    pub(super) fn keep_remote(&self) {
        let Some(me) = self.me.get().cloned() else {
            return;
        };
        self.apply_remote();
        std::thread::spawn(move || {
            loop {
                std::thread::sleep(RETRY);
                let Some(app) = me.upgrade() else { return };
                app.apply_remote();
            }
        });
    }

    pub(super) fn apply_remote(&self) {
        let Some(me) = self.me.get() else {
            return;
        };
        let wanted = self
            .remote_on()
            .map(|s| s.addresses(&(self.places.interfaces)()))
            .unwrap_or_default();
        self.doors
            .apply(&wanted, self.port, &self.places.bind, &|listener, stop| {
                let limits = crate::http::Limits::default();
                crate::http::serve_remote(me.clone(), listener, limits, Arc::clone(&stop))
            });
    }

    pub(super) fn set_remote(&self, body: &Value) -> Result<Value> {
        let list = |key: &str| -> Result<Option<Vec<String>>> {
            match body.get(key) {
                None | Some(Value::Null) => Ok(None),
                Some(v) => serde_json::from_value(v.clone())
                    .map(Some)
                    .map_err(|_| anyhow!("{key} must be a list")),
            }
        };
        let listen = list("listen")?
            .map(|listen| {
                let parsed = listen.iter().map(|ip| {
                    ip.trim()
                        .parse()
                        .with_context(|| format!("{ip:?} is not an IP address"))
                });
                parsed.collect::<Result<_>>()
            })
            .transpose()?;
        let settings = change(
            self.store.root(),
            Change {
                enabled: body.get("enabled").and_then(Value::as_bool),
                listen,
                names: list("names")?,
            },
        )?;
        self.apply_remote();
        let down: Vec<String> = self
            .doors
            .status()
            .into_iter()
            .filter_map(|(ip, why)| Some(format!("{ip}: {}", why?)))
            .collect();
        let message = if !settings.enabled {
            "remote access is off".to_owned()
        } else if down.is_empty() {
            "remote access is on".to_owned()
        } else {
            format!("saved; still trying to listen on {}", down.join(", "))
        };
        Ok(json!({ "message": message }))
    }

    /// What the page shows. Never the password's hash or a session: only
    /// whether there is one, and how many.
    pub(super) fn remote_state(&self, caller: &Caller) -> Value {
        let (settings, unreadable) = match self.remote_file().read() {
            Ok(s) => (s, None),
            Err(e) => (Settings::default(), Some(format!("{e:#}"))),
        };
        let password = self.auth_file().has_password();
        let error = unreadable
            .or_else(|| password.as_ref().err().map(|e| format!("{e:#}")))
            .or_else(|| {
                let refused = settings.refused(*password.as_ref().unwrap_or(&false));
                settings.enabled.then_some(refused?.to_owned())
            });
        let here = (self.places.interfaces)();
        let doors: Vec<Value> = self
            .doors
            .status()
            .into_iter()
            .map(|(ip, why)| {
                let interface = interfaces::of(&here, ip);
                let why = why.or(match interface {
                    None => Some("this machine does not have the address".to_owned()),
                    Some(_) => None,
                });
                json!({
                    "address": ip,
                    "interface": interface,
                    "error": why,
                    "firewall": self.remote_firewall(ip, interface),
                })
            })
            .collect();
        json!({
            "enabled": settings.enabled,
            "on": settings.enabled && error.is_none(),
            "error": error,
            "password": *password.as_ref().unwrap_or(&false),
            "shortest": SHORTEST,
            "port": self.port,
            "listen": settings.listen,
            "names": settings.names,
            "urls": urls(&settings, self.port),
            "addresses": here
                .iter()
                .map(|(interface, ip)| json!({"interface": interface, "address": ip}))
                .collect::<Vec<_>>(),
            "doors": doors,
            "sessions": self.auth_file().sessions(),
            "here": caller.remote,
            "session": matches!(caller.who, Who::Session(_)),
        })
    }

    /// Tailscale's own rules can let its interface in ahead of ufw's, so
    /// there ufw's files alone do not say the port is closed.
    fn remote_firewall(
        &self,
        ip: IpAddr,
        interface: Option<&str>,
    ) -> Option<crate::proxy::firewall::Verdict> {
        let mut verdict = self.firewall((self.port, Some(ip)))?;
        if verdict.name == "ufw" && interface.is_some_and(|i| i.starts_with("tailscale")) {
            verdict.open = verdict.open.filter(|open| *open);
        }
        Some(verdict)
    }
}

/// What people open: http straight to a listener, https where a front end
/// answers for the name.
fn urls(s: &Settings, port: u16) -> Vec<Value> {
    let mut out = Vec::new();
    for name in &s.names {
        let given = port_of(name);
        let ours = given.is_some_and(|p| p.parse() == Ok(port));
        if !s.listen.is_empty() && (given.is_none() || ours) {
            let port = if ours {
                String::new()
            } else {
                format!(":{port}")
            };
            out.push(json!({"url": format!("http://{name}{port}"), "front": false}));
        }
        if s.listen.is_empty() || (given.is_some() && !ours) || name.ends_with(".ts.net") {
            out.push(json!({"url": format!("https://{name}"), "front": true}));
        }
    }
    out
}

#[cfg(test)]
mod tests;
