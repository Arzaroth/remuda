//! A blocking inference proxy. Hosts supply client authentication, live logins
//! and endpoints. Dropping the controller stops accepting new connections.
#![forbid(unsafe_code)]

#[cfg(feature = "claude")]
pub mod claude;
mod forward;
pub mod http;
mod journal;
mod listen;
pub mod mesh;
mod ping;
mod provider;
pub mod route;
pub mod tls;
mod translate;

pub use ping::ping;
pub use provider::{Format, Provider, Upstream};
use std::net::SocketAddr;
use std::sync::{Mutex, Weak};
use std::time::Duration;

pub use forward::Refusal;

/// A journal-safe key ID. A scope restricts both listing and generation.
/// Only unrestricted requests can use a provider's live login.
#[derive(Clone)]
pub struct Access {
    pub id: String,
    pub scope: Option<Scope>,
}

/// The aliases a scoped key may request, and the one that answers a
/// request naming any other model.
#[derive(Clone)]
pub struct Scope {
    pub aliases: Vec<String>,
    pub fallback: Option<String>,
}

/// The original input to host selection on each scoped attempt.
pub struct RouteRequest<'a> {
    pub key_id: &'a str,
    pub alias: &'a str,
    pub count_tokens: bool,
    pub head: &'a http::Head,
    /// Previously tried provider/model pairs, in order.
    pub attempted: &'a [String],
}

impl RouteRequest<'_> {
    /// For hosts which revalidate revocation before each attempt. Never log this.
    pub fn presented(&self) -> Option<&str> {
        listen::presented(self.head)
    }
}

/// Temporary refusal before output, or acceptance after successful delivery.
pub enum Feedback {
    Accepted,
    Temporary { retry_after_secs: Option<u64> },
}

/// A host-selected target for one attempt. The host can keep cooldown
/// and affinity state in the response callback without holding a lock
/// across inference. Transport and authentication failures stop the call.
pub struct Selection<'a, P: Provider + ?Sized> {
    pub provider: &'a P,
    pub model: String,
    pub login: P::Login,
    pub account_id: String,
    pub name: String,
    pub feedback: Box<dyn FnOnce(Feedback) + 'a>,
}

/// Where one forwarding attempt stands in the client request it belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Attempt {
    /// Shared by the attempts of one client request, and by no other request
    /// in this process.
    pub call: u64,
    /// The attempt was refused and the host picked another target after it.
    pub moved_on: bool,
    /// This attempt alone. The record's own duration runs from the arrival of
    /// the client request.
    pub took: Duration,
}

/// The host supplies a stable set of providers. Authentication runs on
/// every request and returns a key identifier suitable for the journal.
pub trait Backend: Send + Sync {
    fn mesh(&self) -> Option<&dyn mesh::Mesh> {
        None
    }

    type Provider: Provider + ?Sized;
    fn tls(&self, _peer: std::net::IpAddr) -> anyhow::Result<Option<tls::Files>> {
        Ok(None)
    }
    /// Hosts with unrestricted keys can implement this alone.
    fn authenticate(&self, _presented: &str) -> Option<String> {
        None
    }
    /// Override for scoped access. A missing grant always refuses the call.
    fn authorize(&self, presented: &str) -> Option<Access> {
        self.authenticate(presented)
            .map(|id| Access { id, scope: None })
    }
    /// Resolve a scoped alias on every attempt. Never fall back to live credentials.
    fn select(&self, _request: RouteRequest<'_>) -> Result<Selection<'_, Self::Provider>, Refusal> {
        Err(Refusal {
            status: 403,
            message: "scoped routing unavailable".into(),
            retry_after_secs: None,
        })
    }
    fn relogin(
        &self,
        _presented: &str,
        _body: serde_json::Value,
    ) -> Result<serde_json::Value, Refusal> {
        Err(Refusal {
            status: 404,
            message: "the proxy has no such endpoint".into(),
            retry_after_secs: None,
        })
    }
    fn login_status(&self, _presented: &str) -> Result<serde_json::Value, Refusal> {
        Err(Refusal {
            status: 404,
            message: "the proxy has no such endpoint".into(),
            retry_after_secs: None,
        })
    }
    fn authentication_hint(&self) -> &'static str {
        "send a valid proxy key as a bearer token or x-api-key"
    }
    fn providers(&self) -> Vec<&Self::Provider>;
    fn renew_expired(&self, p: &Self::Provider) -> Result<(), Refusal> {
        Err(Refusal {
            status: 401,
            message: p.expired_message(),
            retry_after_secs: None,
        })
    }
    /// Told on each request whether the provider's active login could be
    /// spent, and why not.
    fn spent(&self, _provider: &str, _refused: Option<&str>) {}
    /// The stored login whose tokens `creds` are, as its account id and name.
    fn whose(
        &self,
        _p: &Self::Provider,
        _creds: &<Self::Provider as Provider>::Login,
    ) -> Option<(String, String)> {
        None
    }
    /// Called after an inference request selects a supported provider, even
    /// if the login is refused. Token counts, model listings and requests
    /// rejected before provider selection do not produce records.
    fn record(&self, _request: inferfolio::usage::requests::Request) {}
    /// `record`, for hosts which tie the attempts of one client request
    /// together. Called instead of it, once the host has answered whether
    /// another target follows.
    fn attempted(&self, _attempt: Attempt, request: inferfolio::usage::requests::Request) {
        self.record(request);
    }
    fn journal(&self, attempt: Attempt, entry: inferfolio::usage::requests::Entry) {
        self.attempted(attempt, entry.request);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Bind {
    /// Zero asks the OS for an unused port.
    pub port: u16,
    /// False binds only to IPv4 loopback.
    pub lan: bool,
}

/// Whether the listener runs, and on which port; started, moved and stopped
/// to follow the settings.
#[derive(Default)]
pub struct Control {
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    running: Option<listen::Running>,
    /// The port asked for, which differs from the one bound when it is 0,
    /// and whether other machines may reach it.
    asked: Option<Bind>,
    error: Option<String>,
}

impl Control {
    /// Pass None to stop accepting. Keep the backend alive while serving.
    pub fn apply<B: Backend + 'static>(&self, backend: Weak<B>, want: Option<Bind>) {
        let Ok(mut state) = self.state.lock() else {
            return;
        };
        let owner: Weak<dyn Send + Sync> = backend.clone();
        if state.asked == want
            && (want.is_none()
                || state
                    .running
                    .as_ref()
                    .is_some_and(|r| r.backend.ptr_eq(&owner)))
        {
            return;
        }
        state.running = None;
        state.asked = want;
        state.error = None;
        if let Some(Bind { port, lan }) = want {
            match listen::start(backend, port, lan) {
                Ok(running) => state.running = Some(running),
                Err(e) => state.error = Some(format!("{e:#}")),
            }
        }
    }

    /// The bound address, or why there is none while enabled. Only a
    /// disabled listener returns `(None, None)`.
    pub fn status(&self) -> (Option<SocketAddr>, Option<String>) {
        match self.state.lock() {
            Ok(s) => match &s.running {
                Some(r) if r.backend.strong_count() == 0 => {
                    (None, Some("the proxy backend is unavailable".to_owned()))
                }
                Some(r) => (Some(r.addr), None),
                None => (None, s.error.clone()),
            },
            Err(_) => (None, Some("the proxy's state is poisoned".to_owned())),
        }
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}
