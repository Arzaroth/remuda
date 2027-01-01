use std::io::{BufReader, Read, Write};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use inferfolio::usage::requests::{Attribution, Entry, session_digest};
use serde_json::{Value, json};

use super::journal::Trace;
use super::listen::error_body;
use super::route;
use super::translate;
use super::{Access, Attempt, Backend, Feedback, RouteRequest, Scope, Selection};
use crate::http::Head;
use crate::http::write_head;
use crate::now_ms;
use crate::provider::{ClientFormat, Format, Provider};

/// A request the proxy has read and accepted, about to be sent on.
#[derive(Clone)]
pub struct Call<'a> {
    pub format: ClientFormat,
    pub count_tokens: bool,
    pub json_stream: bool,
    pub head: &'a Head,
    pub body: Value,
    /// When the request arrived, and the id of the key it came with.
    pub at: i64,
    pub started: Instant,
    pub key: Access,
}

/// Refused before anything was written back.
#[derive(Debug, Clone)]
pub struct Refusal {
    pub status: u16,
    pub message: String,
    pub retry_after_secs: Option<u64>,
}

fn refuse(status: u16, message: impl Into<String>) -> Refusal {
    Refusal {
        status,
        message: message.into(),
        retry_after_secs: None,
    }
}

/// A stream runs as long as the model writes, so only connecting is timed.
pub(super) fn client() -> Option<&'static reqwest::blocking::Client> {
    static CLIENT: OnceLock<Option<reqwest::blocking::Client>> = OnceLock::new();
    CLIENT
        .get_or_init(|| {
            reqwest::blocking::Client::builder()
                .connect_timeout(Duration::from_secs(15))
                .timeout(None)
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .ok()
        })
        .as_ref()
}

/// Client headers the upstream reads, sent on when the upstream does not set
/// its own.
pub(super) const PASSED: &[&str] = &[
    "anthropic-version",
    "openai-beta",
    "accept",
    "session_id",
    "session-id",
    "thread-id",
    "version",
    "x-client-request-id",
];

fn merged_betas(ours: Option<&str>, theirs: Option<&str>) -> Option<String> {
    let mut all: Vec<&str> = Vec::new();
    for beta in ours
        .into_iter()
        .chain(theirs)
        .flat_map(|v| v.split(','))
        .map(str::trim)
    {
        if !beta.is_empty() && !all.contains(&beta) {
            all.push(beta);
        }
    }
    (!all.is_empty()).then(|| all.join(","))
}

/// The active login of the provider `model` goes to, and the model name to
/// send it.
struct Target<'a, P: Provider + ?Sized> {
    provider: &'a P,
    model: String,
    creds: P::Login,
    format: Format,
}

fn pick<'b, B: Backend>(
    backend: &'b B,
    model: &str,
    requested: ClientFormat,
    trace: &mut Trace,
) -> Result<Target<'b, B::Provider>, Refusal> {
    let providers = backend.providers();
    let ids: Vec<&str> = providers.iter().map(|p| p.id()).collect();
    let (id, model) = route::route(model, &ids).ok_or_else(|| {
        refuse(
            404,
            format!(
                "no provider serves the model {model}; name one as provider/model, with provider one of {}",
                ids.join(", ")
            ),
        )
    })?;
    let p = *providers
        .iter()
        .find(|p| p.id() == id)
        .ok_or_else(|| refuse(404, format!("no provider {id}")))?;
    let formats = p.formats(model);
    let Some(format) = requested.target(&formats) else {
        return Err(refuse(
            400,
            format!("the proxy cannot spend {} logins", p.name()),
        ));
    };
    trace.provider = Some(p.id());
    trace.model = model.to_owned();
    let creds = active(backend, p);
    backend.spent(p.id(), creds.as_ref().err().map(|r| r.message.as_str()));
    let creds = creds?;
    trace.login = backend.whose(p, &creds);
    Ok(Target {
        provider: p,
        model: model.to_owned(),
        format,
        creds,
    })
}

fn active<B: Backend>(
    backend: &B,
    p: &B::Provider,
) -> Result<<B::Provider as Provider>::Login, Refusal> {
    let read = || {
        p.live()
            .map_err(|_| refuse(503, format!("{} login unreadable", p.name())))?
            .ok_or_else(|| refuse(503, p.signed_out_message()))
    };
    let mut creds = read()?;
    if p.expires_at(&creds).is_some_and(|at| at <= now_ms()) {
        backend.renew_expired(p)?;
        creds = read()?;
        if p.expires_at(&creds).is_some_and(|at| at <= now_ms()) {
            return Err(refuse(401, p.expired_message()));
        }
    }
    Ok(creds)
}

/// A scoped attempt always starts with the original body. Only a temporary
/// upstream refusal before write_head can advance to the next target.
pub fn forward(backend: &impl Backend, call: Call, out: &mut impl Write) -> Result<(), Refusal> {
    static CALLS: AtomicU64 = AtomicU64::new(1);
    let id = CALLS.fetch_add(1, Ordering::Relaxed);
    let Some(scope) = call.key.scope.as_ref() else {
        let done = attempt(backend, call, out, None);
        done.note.report(backend, id, false);
        return done.result;
    };
    let Some(alias) = call.body["model"]
        .as_str()
        .and_then(|m| scope.aliases.iter().find(|a| *a == m))
        .or(scope.fallback.as_ref())
    else {
        return Err(refuse(403, "model outside key scope"));
    };
    if ["models", "provider", "route", "fallbacks"]
        .iter()
        .any(|k| call.body.get(*k).is_some())
    {
        return Err(refuse(403, "model outside key scope"));
    }
    let mut attempted = Vec::new();
    let mut previous = None;
    let mut held = Note::default();
    loop {
        let request = RouteRequest {
            key_id: &call.key.id,
            alias,
            count_tokens: call.count_tokens,
            head: call.head,
            attempted: &attempted,
        };
        let next = match backend.select(request) {
            Ok(choice) => {
                let target = format!("{}/{}", choice.provider.id(), choice.model);
                if attempted.contains(&target) {
                    Err(previous
                        .take()
                        .unwrap_or_else(|| refuse(503, "duplicate route")))
                } else {
                    Ok((target, choice))
                }
            }
            Err(e) if e.status == 503 => Err(previous.take().unwrap_or(e)),
            Err(e) => Err(e),
        };
        std::mem::take(&mut held).report(backend, id, next.is_ok());
        let (target, choice) = next?;
        let done = attempt(backend, call.clone(), out, Some((choice, alias)));
        if !done.retry || attempted.len() >= 15 {
            done.note.report(backend, id, false);
            return done.result;
        }
        held = done.note;
        previous = done.result.err();
        attempted.push(target);
    }
}

/// The record of an attempt, held until it is known whether another follows.
#[derive(Default)]
struct Note(Option<(Entry, Duration)>);

impl Note {
    fn report(self, backend: &impl Backend, call: u64, moved_on: bool) {
        if let Some((request, took)) = self.0 {
            backend.journal(
                Attempt {
                    call,
                    moved_on,
                    took,
                },
                request,
            );
        }
    }
}

struct Done {
    result: Result<(), Refusal>,
    retry: bool,
    note: Note,
}

fn client_attribution(head: &Head, alias: Option<&str>) -> Option<Attribution> {
    let agent = head
        .header("user-agent")
        .unwrap_or_default()
        .to_ascii_lowercase();
    let application = [
        ("t3-code", "T3 Code"),
        ("t3code", "T3 Code"),
        ("claude-cli", "Claude Code"),
        ("claude-code", "Claude Code"),
        ("codex", "Codex"),
        ("kimi", "Kimi"),
        ("grok", "Grok"),
        ("opencode", "OpenCode"),
        ("open-code-review", "OCR"),
    ]
    .into_iter()
    .find_map(|(prefix, name)| agent.starts_with(prefix).then(|| name.to_owned()));
    let session_digest = ["session_id", "session-id", "thread-id"]
        .into_iter()
        .find_map(|key| head.header(key).map(str::trim).filter(|s| !s.is_empty()))
        .map(session_digest);
    (alias.is_some() || application.is_some() || session_digest.is_some()).then(|| Attribution {
        alias: alias.map(str::to_owned),
        application,
        session_digest,
    })
}

fn attempt<B: Backend>(
    backend: &B,
    call: Call,
    out: &mut impl Write,
    scoped: Option<(Selection<'_, B::Provider>, &str)>,
) -> Done {
    let attribution = client_attribution(call.head, scoped.as_ref().map(|(_, alias)| *alias));
    let choice = scoped.map(|(choice, _)| choice);
    let began = Instant::now();
    let mut trace = Trace::new(
        call.at,
        call.started,
        Some(call.key.id.clone()),
        call.format,
    );
    let counting = call.count_tokens;
    let result = send(backend, call, out, &mut trace, choice);
    let retry = result.is_err() && matches!(trace.status, 429 | 503);
    let note = (!counting)
        .then(|| trace.request(result.as_ref().err().map(|r| r.status)))
        .flatten()
        .map(|request| {
            (
                Entry {
                    request,
                    attribution,
                },
                began.elapsed(),
            )
        });
    Done {
        result,
        retry,
        note: Note(note),
    }
}

fn send<B: Backend>(
    backend: &B,
    call: Call,
    out: &mut impl Write,
    trace: &mut Trace,
    choice: Option<Selection<'_, B::Provider>>,
) -> Result<(), Refusal> {
    let model = call
        .body
        .get("model")
        .and_then(Value::as_str)
        .filter(|m| !m.is_empty())
        .ok_or_else(|| refuse(400, "the request names no model"))?;
    let requested = if call.count_tokens {
        ClientFormat::Messages
    } else {
        call.format
    };
    let (target, feedback) = if let Some(choice) = choice {
        let provider = choice.provider;
        let formats = provider.formats(&choice.model);
        let format = requested
            .target(&formats)
            .ok_or_else(|| refuse(503, "unsupported route"))?;
        trace.provider = Some(provider.id());
        trace.model = choice.model.clone();
        trace.login = Some((choice.account_id, choice.name));
        (
            Target {
                provider,
                model: choice.model,
                creds: choice.login,
                format,
            },
            Some(choice.feedback),
        )
    } else {
        (pick(backend, model, requested, trace)?, None)
    };
    let result = exchange(call, out, trace, target, feedback.is_some());
    if let Some(report) = feedback {
        match &result {
            Err(e) if matches!(trace.status, 429 | 503) => {
                report(Feedback::Temporary {
                    retry_after_secs: e.retry_after_secs,
                });
            }
            Ok(())
                if (200..300).contains(&trace.status) && !trace.canceled && !trace.seen.failed =>
            {
                report(Feedback::Accepted);
            }
            _ => {}
        }
    }
    result
}

fn exchange<P: Provider + ?Sized>(
    mut call: Call,
    out: &mut impl Write,
    trace: &mut Trace,
    target: Target<'_, P>,
    scoped: bool,
) -> Result<(), Refusal> {
    let Target {
        provider: p,
        model,
        creds,
        format: target,
    } = target;
    let asked_stream = call.body.get("stream").and_then(Value::as_bool) == Some(true);
    trace.stream = asked_stream;
    let translated = ClientFormat::from(target) != call.format;
    let translation = if !translated {
        None
    } else {
        if call.count_tokens && target != Format::Messages {
            return Err(refuse(501, format!("{} cannot count tokens", p.name())));
        }
        let (body, names, mut conversation) = translate::request(call.format, target, &call.body)
            .map_err(|e| refuse(400, format!("{e:#}")))?;
        conversation.json_stream = call.json_stream;
        call.body = body;
        Some((names, conversation))
    };
    call.body["model"] = json!(model);
    let user_agent = call.head.header("User-Agent");
    p.shape(target, &mut call.body, user_agent)
        .map_err(|e| refuse(400, format!("{e:#}")))?;
    if call.count_tokens
        && translated
        && let Some(body) = call.body.as_object_mut()
    {
        body.retain(|name, _| {
            matches!(
                name.as_str(),
                "model" | "messages" | "system" | "tools" | "tool_choice" | "thinking"
            )
        });
    }
    let streamed = call.body.get("stream").and_then(Value::as_bool) == Some(true);
    let collect = !translated && streamed && !asked_stream && target == Format::Responses;
    let mut upstream = p
        .upstream(&creds, target, &model)
        .ok_or_else(|| refuse(503, format!("the active {} login holds no token", p.name())))?;
    if !call.count_tokens
        && let Some((_, conversation)) = &translation
    {
        p.cache_prompt(
            &mut call.body,
            conversation.session_id.as_deref(),
            &mut upstream,
        );
    }
    let mut url = upstream.url;
    if call.count_tokens {
        let (path, query) = url
            .split_once('?')
            .map_or((url.as_str(), ""), |(a, b)| (a, b));
        if !path.ends_with("/messages") {
            return Err(refuse(501, format!("{} cannot count tokens", p.name())));
        }
        url = if query.is_empty() {
            format!("{path}/count_tokens")
        } else {
            format!("{path}/count_tokens?{query}")
        };
    }

    let client = client().ok_or_else(|| refuse(500, "no HTTP client"))?;
    let mut request = client.post(&url).header("content-type", "application/json");
    let set = |name: &str| {
        upstream
            .headers
            .iter()
            .any(|(n, _)| n.eq_ignore_ascii_case(name))
    };
    for (name, value) in &upstream.headers {
        if name.eq_ignore_ascii_case("anthropic-beta") {
            continue;
        }
        request = request.header(*name, value);
    }
    let client_header = |name: &str| (!translated).then(|| call.head.header(name)).flatten();
    for name in PASSED {
        if !set(name)
            && let Some(value) = client_header(name)
        {
            request = request.header(*name, value);
        }
    }
    if target == Format::Messages {
        if !set("anthropic-version") && client_header("anthropic-version").is_none() {
            request = request.header("anthropic-version", "2023-06-01");
        }
        let ours = upstream
            .headers
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case("anthropic-beta"))
            .map(|(_, v)| v.as_str());
        if let Some(betas) = merged_betas(ours, client_header("anthropic-beta")) {
            request = request.header("anthropic-beta", betas);
        }
    }
    let body = serde_json::to_vec(&call.body).map_err(|e| refuse(500, e.to_string()))?;
    let mut resp = request
        .body(body)
        .send()
        .map_err(|e| refuse(502, format!("{} could not be reached: {e}", p.name())))?;

    let status = resp.status().as_u16();
    trace.status = status;
    trace.first_byte = Some(trace.started.elapsed());
    let header = |name: &str| {
        resp.headers()
            .get(name)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned)
    };
    if scoped {
        if matches!(status, 429 | 503) {
            let mut error = refuse(status, "upstream temporarily unavailable");
            error.retry_after_secs = header("retry-after")
                .filter(|s| s.bytes().all(|c| c.is_ascii_digit()))
                .and_then(|s| s.parse().ok());
            return Err(error);
        }
        if !(200..300).contains(&status) {
            return Err(refuse(
                status,
                if matches!(status, 401 | 403) {
                    "upstream authentication failed"
                } else {
                    "upstream rejected the request"
                },
            ));
        }
    }
    let content_type = header("content-type").unwrap_or_else(|| "application/json".to_owned());
    let mut extra = Vec::new();
    for name in ["retry-after", "request-id", "x-request-id"] {
        if let Some(v) = header(name) {
            extra.push((name, v));
        }
    }
    trace.request_id = header("request-id").or_else(|| header("x-request-id"));
    if collect && (200..300).contains(&status) {
        let (status, body) = match translate::collect(BufReader::new(resp)) {
            Ok(body) => {
                trace.seen = translate::Seen::whole(target, &body);
                (200, body)
            }
            Err((kind, message)) => {
                let status = translate::status_of(&kind);
                (status, error_body(Some(call.format), status, &message))
            }
        };
        trace.status = status;
        let body = body.to_string();
        trace.canceled = write_head(out, status, "application/json", Some(body.len()), &extra)
            .and_then(|()| out.write_all(body.as_bytes()))
            .is_err();
        return Ok(());
    }
    if let Some((names, conversation)) = translation {
        if !(200..300).contains(&status) {
            let mut text = String::new();
            let _ = (&mut resp).take(1024 * 1024).read_to_string(&mut text);
            let message = format!(
                "{} answered {status}: {}",
                p.name(),
                translate::error_message(&text)
            );
            let body = error_body(Some(call.format), status, &message).to_string();
            trace.canceled = write_head(out, status, "application/json", Some(body.len()), &extra)
                .and_then(|()| out.write_all(body.as_bytes()))
                .is_err();
            return Ok(());
        }
        if call.count_tokens {
            let count = serde_json::from_reader::<_, Value>((&mut resp).take(1 << 20))
                .ok()
                .and_then(|v| v["input_tokens"].as_u64())
                .ok_or_else(|| refuse(502, "missing upstream token count"))?;
            let body = json!({"totalTokens":count}).to_string();
            trace.canceled = write_head(out, 200, "application/json", Some(body.len()), &extra)
                .and_then(|()| out.write_all(body.as_bytes()))
                .is_err();
            return Ok(());
        }
        let told = std::cell::Cell::new(status);
        trace.canceled = translate::respond(
            target,
            call.format,
            &conversation,
            &names,
            BufReader::new(resp),
            out,
            |out, status, content_type, length| {
                told.set(status);
                write_head(out, status, content_type, length, &extra)
            },
            &mut trace.seen,
        )
        .is_err();
        trace.status = told.get();
        return Ok(());
    }
    let length = resp.content_length().map(|n| n as usize);
    if write_head(out, status, &content_type, length, &extra).is_err() {
        trace.canceled = true;
        return Ok(());
    }
    if content_type.starts_with("text/event-stream") {
        trace.canceled = !translate::relay(target, resp, out, &mut trace.seen);
        return Ok(());
    }
    let mut body = Vec::new();
    let mut chunk = vec![0u8; 16 * 1024];
    loop {
        match resp.read(&mut chunk) {
            Ok(0) => break,
            Err(_) => {
                trace.seen.failed = true;
                return Ok(());
            }
            Ok(n) => {
                if body.len() + n <= KEPT_BODY {
                    body.extend_from_slice(&chunk[..n]);
                }
                if out
                    .write_all(&chunk[..n])
                    .and_then(|()| out.flush())
                    .is_err()
                {
                    trace.canceled = true;
                    return Ok(());
                }
            }
        }
    }
    if let Ok(body) = serde_json::from_slice::<Value>(&body) {
        trace.seen = translate::Seen::whole(target, &body);
    }
    Ok(())
}

/// A whole answer is read for its usage only up to this size.
const KEPT_BODY: usize = 8 << 20;

/// The models of every provider with an active login, in the shape the
/// client asked for.
pub(super) fn model_ids(backend: &impl Backend, scope: Option<&Scope>) -> Vec<(String, String)> {
    let mut ids = Vec::new();
    if let Some(scope) = scope {
        ids.extend(scope.aliases.iter().map(|a| ("remuda".into(), a.clone())));
    } else {
        for p in backend.providers() {
            let live = matches!(p.live(), Ok(Some(_)));
            if !live {
                continue;
            }
            for m in route::models(p.id()) {
                if !p.formats(route::bare(m)).is_empty() {
                    ids.push((p.id().into(), (*m).into()));
                }
            }
        }
    }
    ids
}

pub fn gemini_models(ids: Vec<(String, String)>) -> Vec<Value> {
    ids.into_iter()
        .map(|(_, id)| {
            json!({
                "name":format!("models/{id}"),"displayName":id,
                "supportedGenerationMethods":["generateContent","streamGenerateContent"]
            })
        })
        .collect()
}

pub fn models(ids: Vec<(String, String)>, anthropic: bool) -> Value {
    if anthropic {
        let data: Vec<Value> = ids
            .iter()
            .map(|(_, id)| {
                json!({"type": "model", "id": id, "display_name": id, "created_at": "1970-01-01T00:00:00Z"})
            })
            .collect();
        json!({
            "data": data,
            "has_more": false,
            "first_id": ids.first().map(|(_, id)| id),
            "last_id": ids.last().map(|(_, id)| id),
        })
    } else {
        let data: Vec<Value> = ids
            .iter()
            .map(
                |(owner, id)| json!({"id": id, "object": "model", "created": 0, "owned_by": owner}),
            )
            .collect();
        json!({"object": "list", "data": data})
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn client_labels_and_session_digests_exclude_header_values() {
        let mut head = Head {
            method: "POST".into(),
            path: "/".into(),
            rest: vec![],
            headers: vec![("user-agent".into(), "custom/private".into())],
        };
        assert_eq!(client_attribution(&head, None), None);
        head.headers[0].1 = "Codex_cli_rs/private".into();
        head.headers
            .push(("Thread-Id".into(), "private-session".into()));
        let attr = client_attribution(&head, Some("review")).unwrap();
        assert_eq!(attr.application.as_deref(), Some("Codex"));
        assert_eq!(attr.alias.as_deref(), Some("review"));
        assert_eq!(attr.session_digest, Some(session_digest("private-session")));
        assert!(!serde_json::to_string(&attr).unwrap().contains("private"));
    }

    #[test]
    fn betas_are_joined_once_each() {
        assert_eq!(
            merged_betas(Some("a,b"), Some("b, c")).as_deref(),
            Some("a,b,c")
        );
        assert_eq!(merged_betas(None, Some("x")).as_deref(), Some("x"));
        assert_eq!(merged_betas(None, None), None);
    }
}
