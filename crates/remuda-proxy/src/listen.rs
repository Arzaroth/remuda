use std::io::Read;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Weak};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use serde_json::{Value, json};

use super::Backend;
use super::forward;
use crate::http::Response;
use crate::http::{Connection, Head, LINGER, Slot, close_with, read_proxy_head, write_head};
use crate::provider::ClientFormat as Format;

/// Requests carry whole conversations, attachments included.
const MAX_BODY: usize = 32 * 1024 * 1024;
const CONNECTIONS: usize = 32;
const HEAD_WITHIN: Duration = Duration::from_secs(10);
/// How long a client may go quiet while it sends its body, and how long the
/// whole body may take.
const BODY_STALL: Duration = Duration::from_secs(30);
const BODY_WITHIN: Duration = Duration::from_secs(300);
/// A client that stops reading the answer is dropped after this long.
const WRITE_STALL: Duration = Duration::from_secs(60);
const MAX_TRAILERS: usize = 64;
const POLL: Duration = Duration::from_millis(50);

/// A listener that answers until it is told to stop.
pub struct Running {
    pub addr: SocketAddr,
    stop: Arc<AtomicBool>,
    accepting: Option<JoinHandle<()>>,
    pub backend: Weak<dyn Send + Sync>,
}

impl Drop for Running {
    // Release the listening socket before a replacement binds the same port.
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.accepting.take()
            && t.thread().id() != std::thread::current().id()
        {
            let _ = t.join();
        }
    }
}

pub fn start<B: Backend + 'static>(backend: Weak<B>, port: u16, lan: bool) -> Result<Running> {
    let host = if lan {
        Ipv4Addr::UNSPECIFIED
    } else {
        Ipv4Addr::LOCALHOST
    };
    let listener = TcpListener::bind((host, port))
        .with_context(|| format!("cannot listen on {host}:{port}"))?;
    let addr = listener.local_addr()?;
    listener.set_nonblocking(true)?;
    let stop = Arc::new(AtomicBool::new(false));
    let stopping = Arc::clone(&stop);
    let owner = backend.clone();
    let accepting = std::thread::Builder::new()
        .name("remuda-proxy".into())
        .spawn(move || accept(listener, backend, &stopping))?;
    Ok(Running {
        addr,
        stop,
        accepting: Some(accepting),
        backend: owner,
    })
}

fn accept<B: Backend + 'static>(listener: TcpListener, backend: Weak<B>, stop: &AtomicBool) {
    let busy = Arc::new(AtomicUsize::new(0));
    while !stop.load(Ordering::SeqCst) && backend.strong_count() > 0 {
        let (stream, peer) = match listener.accept() {
            Ok(socket) => socket,
            Err(_) => {
                std::thread::sleep(POLL);
                continue;
            }
        };
        if stream.set_nonblocking(false).is_err() {
            continue;
        }
        let Some(slot) = Slot::take(&busy, CONNECTIONS) else {
            linger_refuse(stream, 503, None, "the proxy is busy", Duration::ZERO);
            continue;
        };
        let Some(backend) = backend.upgrade() else {
            return;
        };
        let _ = std::thread::Builder::new().spawn(move || {
            let _slot = slot;
            let _ = connect(backend.as_ref(), stream, peer.ip());
        });
    }
}

/// The format a path speaks, for its errors as much as its requests.
fn format_of(path: &str) -> Option<Format> {
    match path {
        "/v1/chat/completions" | "/chat/completions" => Some(Format::Chat),
        "/v1/responses" | "/responses" => Some(Format::Responses),
        "/v1/messages" | "/v1/messages/count_tokens" => Some(Format::Messages),
        _ if path != "/v1/models" && crate::http::model_path(path).is_some() => {
            Some(Format::Gemini)
        }
        _ => None,
    }
}

fn gemini_method(path: &str, body: &mut Value) -> Option<bool> {
    let (model, method) = crate::http::model_path(path)?.rsplit_once(':')?;
    let model = urlencoding::decode(model).ok()?;
    if model.trim().is_empty() || model.contains(char::is_control) {
        return None;
    }
    match method {
        "generateContent" | "streamGenerateContent" => {}
        "countTokens" => {
            let fields = body.as_object_mut()?;
            if let Some(request) = fields
                .remove("generateContentRequest")
                .or_else(|| fields.remove("generate_content_request"))
            {
                if !request.is_object() {
                    return None;
                }
                *body = request;
            }
        }
        _ => return None,
    }
    body["model"] = json!(model);
    body["stream"] = json!(method == "streamGenerateContent");
    Some(method == "countTokens")
}

/// An error in the shape the client's SDK reads.
pub fn error_body(format: Option<Format>, status: u16, message: &str) -> Value {
    let kind = match status {
        400 | 413 => "invalid_request_error",
        401 => "authentication_error",
        403 => "permission_error",
        404 => "not_found_error",
        429 => "rate_limit_error",
        _ => "api_error",
    };
    match format {
        Some(Format::Gemini) => {
            let kind = match status {
                400 | 413 => "INVALID_ARGUMENT",
                401 => "UNAUTHENTICATED",
                403 => "PERMISSION_DENIED",
                404 => "NOT_FOUND",
                429 => "RESOURCE_EXHAUSTED",
                501 => "UNIMPLEMENTED",
                502 | 503 | 529 => "UNAVAILABLE",
                _ => "INTERNAL",
            };
            json!({"error":{"code":status,"message":message,"status":kind}})
        }
        Some(Format::Messages) => {
            json!({"type": "error", "error": {"type": kind, "message": message}})
        }
        _ => json!({"error": {"message": message, "type": kind, "code": status}}),
    }
}

/// On the accepting thread, drains only what has already arrived.
fn refuse(stream: impl Connection, status: u16, format: Option<Format>, message: &str) {
    linger_refuse(stream, status, format, message, LINGER);
}

fn linger_refuse(
    stream: impl Connection,
    status: u16,
    format: Option<Format>,
    message: &str,
    linger: Duration,
) {
    close_with(
        stream,
        &Response::json(status, error_body(format, status, message)),
        linger,
    );
}

/// The proxy key supplied by the client.
pub(super) fn presented(head: &Head) -> Option<&str> {
    head.header("Authorization")
        .and_then(|v| {
            v.strip_prefix("Bearer ")
                .or_else(|| v.strip_prefix("bearer "))
        })
        .or_else(|| head.header("x-api-key"))
        .or_else(|| {
            (crate::http::model_path(&head.path).is_some())
                .then(|| head.header("x-goog-api-key"))
                .flatten()
        })
        .map(str::trim)
}

fn connect(backend: &impl Backend, stream: TcpStream, peer: IpAddr) -> Result<()> {
    let deadline = Instant::now() + HEAD_WITHIN;
    let Some(files) = backend.tls(peer)? else {
        answer(backend, stream, peer, deadline);
        return Ok(());
    };
    stream.set_read_timeout(Some(HEAD_WITHIN))?;
    stream.set_write_timeout(Some(HEAD_WITHIN))?;
    let mut first = [0];
    if stream.peek(&mut first)? == 0 {
        return Ok(());
    }
    if first[0] == 0x16 {
        answer(backend, files.accept(stream, deadline)?, peer, deadline);
    } else if peer.is_loopback() {
        answer(backend, stream, peer, deadline);
    } else {
        refuse(stream, 400, None, "Use HTTPS on this proxy port");
    }
    Ok(())
}

fn answer(backend: &impl Backend, mut stream: impl Connection, peer: IpAddr, deadline: Instant) {
    let started = Instant::now();
    let at = crate::now_ms();
    let Some((head, sse)) = read_proxy_head(&mut stream, deadline) else {
        refuse(stream, 400, None, "bad request");
        return;
    };
    if !peer.is_loopback() && !stream.encrypted() && !matches!(backend.tls(peer), Ok(None)) {
        return refuse(stream, 400, None, "Use HTTPS on this proxy port");
    }
    let hop = head.path.strip_prefix("/mesh/v1");
    let format = if let Some(path) = hop {
        match path {
            "/gemini/count" | "/gemini/json" | "/gemini/content" => Some(Format::Gemini),
            "/v1/messages"
            | "/v1/messages/count_tokens"
            | "/v1/chat/completions"
            | "/v1/responses" => format_of(path),
            _ => None,
        }
    } else if head.path == "/v1/models"
        && head.header("anthropic-version").is_none()
        && (head.header("x-goog-api-key").is_some() || head.header("x-goog-api-client").is_some())
    {
        Some(Format::Gemini)
    } else {
        format_of(&head.path)
    };
    let Some((token, key)) =
        presented(&head).and_then(|k| backend.authorize(k).map(|key| (k, key)))
    else {
        refuse(stream, 401, format, backend.authentication_hint());
        return;
    };
    if stream
        .socket()
        .set_write_timeout(Some(WRITE_STALL))
        .is_err()
    {
        return;
    }
    if let Some(path) = hop {
        if !peer.is_loopback() && !stream.encrypted() {
            return refuse(stream, 403, format, "mesh requires HTTPS");
        }
        let Some(mesh) = backend.mesh().filter(|m| m.allowed(&key)) else {
            return refuse(stream, 403, format, "peer access denied");
        };
        if path == "/capabilities" && head.method == "GET" {
            let Some(info) = mesh.capabilities(&key) else {
                return refuse(stream, 403, format, "peer access denied");
            };
            return close_with(stream, &Response::json(200, info), LINGER);
        }
        if head.method != "POST" || format.is_none() {
            return refuse(stream, 404, format, "unknown mesh method");
        }
    }
    let gateway = peer.is_loopback() && hop.is_none() && key.scope.is_none();
    let models = || {
        let mut ids = forward::model_ids(backend, key.scope.as_ref());
        if gateway && let Some(mesh) = backend.mesh() {
            mesh.models(&mut ids);
        }
        ids
    };
    match (head.method.as_str(), head.path.as_str(), format) {
        ("POST", "/remuda/v1/login", _) => {
            if !peer.is_loopback() && !stream.encrypted() {
                return refuse(stream, 403, None, "remote sign-in requires HTTPS");
            }
            let length = head
                .header("Content-Length")
                .and_then(|v| v.trim().parse::<usize>().ok());
            if head.header("Transfer-Encoding").is_some() || !matches!(length, Some(1..=16384)) {
                return refuse(stream, 400, None, "invalid sign-in request length");
            }
            let body = match read_body(&mut stream, &head) {
                Ok(bytes) => serde_json::from_slice(&bytes),
                Err((status, msg)) => return refuse(stream, status, None, msg),
            };
            let Ok(body) = body else {
                return refuse(stream, 400, None, "invalid sign-in request");
            };
            let response = match backend.relogin(token, body) {
                Ok(reply) => Response::json(200, reply),
                Err(e) => Response::json(e.status, error_body(None, e.status, &e.message)),
            };
            return close_with(stream, &response, LINGER);
        }
        ("GET", "/remuda/v1/logins", _) => {
            let response = match backend.login_status(token) {
                Ok(status) => Response::json(200, status),
                Err(e) => Response::json(e.status, error_body(None, e.status, &e.message)),
            };
            return close_with(stream, &response, LINGER);
        }
        ("GET", path, Some(Format::Gemini)) => {
            let list = forward::gemini_models(models());
            let model = crate::http::model_path(path).unwrap_or_default();
            let body = if model.is_empty() {
                json!({"models":list})
            } else {
                let name = urlencoding::decode(model)
                    .ok()
                    .map(|id| format!("models/{id}"));
                let Some(model) = list
                    .into_iter()
                    .find(|m| m["name"].as_str() == name.as_deref())
                else {
                    return refuse(stream, 404, format, "model not found");
                };
                model
            };
            return close_with(stream, &Response::json(200, body), LINGER);
        }
        ("GET", "/v1/models" | "/models", _) => {
            let anthropic = head.header("anthropic-version").is_some();
            let body = forward::models(models(), anthropic).to_string();
            let _ = write_head(&mut stream, 200, "application/json", Some(body.len()), &[])
                .and_then(|()| stream.write_all(body.as_bytes()));
        }
        ("POST", path, Some(format)) => {
            if head
                .header("Expect")
                .is_some_and(|v| v.eq_ignore_ascii_case("100-continue"))
                && stream.write_all(b"HTTP/1.1 100 Continue\r\n\r\n").is_err()
            {
                return;
            }
            let body = match read_body(&mut stream, &head) {
                Ok(body) => body,
                Err((status, message)) => return refuse(stream, status, Some(format), message),
            };
            let mut body: Value = match serde_json::from_slice(&body) {
                Ok(v @ Value::Object(_)) => v,
                _ => {
                    return refuse(
                        stream,
                        400,
                        Some(format),
                        "the request body is not a JSON object",
                    );
                }
            };
            let count_tokens = if let Some(path) = hop {
                matches!(path, "/gemini/count" | "/v1/messages/count_tokens")
            } else if format == Format::Gemini {
                let Some(count) = gemini_method(path, &mut body) else {
                    return refuse(stream, 404, Some(format), "unknown Gemini method or model");
                };
                count
            } else {
                path.ends_with("/count_tokens")
            };
            let call = forward::Call {
                format,
                count_tokens,
                head: &head,
                json_stream: format == Format::Gemini
                    && body["stream"] == true
                    && hop.map_or(!sse, |p| p == "/gemini/json"),
                body,
                at,
                started,
                key,
            };
            if hop.is_some()
                && let Some(mesh) = backend.mesh()
                && let Some(model) = call.body["model"].as_str()
                && let Some(reason) = mesh.decline(
                    &call.key,
                    model,
                    head.header("x-remuda-check-quota") == Some("1"),
                )
            {
                let (status, code) = match reason {
                    crate::mesh::Decline::Quota => (429, "quota"),
                    crate::mesh::Decline::Unavailable => (503, "unavailable"),
                };
                return close_with(
                    stream,
                    &Response::json(status, error_body(Some(format), status, code))
                        .with("X-Remuda-Declined", code.into()),
                    LINGER,
                );
            }
            let routed = if gateway {
                backend
                    .mesh()
                    .and_then(|mesh| mesh.dispatch(crate::mesh::Request::new(&call), &mut stream))
            } else {
                None
            };
            if let Err(e) = routed.unwrap_or_else(|| forward::forward(backend, call, &mut stream)) {
                let body = error_body(Some(format), e.status, &e.message);
                let mut response = Response::json(e.status, body);
                if let Some(seconds) = e.retry_after_secs {
                    response = response.with("Retry-After", seconds.to_string());
                }
                return close_with(stream, &response, LINGER);
            }
        }
        _ => return refuse(stream, 404, format, "the proxy has no such endpoint"),
    }
    stream.finish();
}

/// Reads with a deadline for each read and one for them all.
struct Timed<'a, C> {
    stream: &'a mut C,
    until: Instant,
}

impl<C: Connection> Read for Timed<'_, C> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.stream
            .set_read_deadline(self.until.min(Instant::now() + BODY_STALL))?;
        self.stream.read(buf)
    }
}

fn read_body(stream: &mut impl Connection, head: &Head) -> Result<Vec<u8>, (u16, &'static str)> {
    let timed = Timed {
        stream,
        until: Instant::now() + BODY_WITHIN,
    };
    let mut reader = head.rest.as_slice().chain(timed);
    let chunked = head
        .header("Transfer-Encoding")
        .is_some_and(|v| v.to_ascii_lowercase().contains("chunked"));
    if chunked {
        return read_chunked(&mut reader);
    }
    let length: usize = match head.header("Content-Length") {
        Some(v) => v.trim().parse().map_err(|_| (400, "bad Content-Length"))?,
        None => 0,
    };
    if length > MAX_BODY {
        return Err((413, "the request body is too large"));
    }
    let mut body = vec![0u8; length];
    reader
        .read_exact(&mut body)
        .map_err(|_| (408, "the request body was cut short"))?;
    Ok(body)
}

fn read_chunked(reader: &mut impl Read) -> Result<Vec<u8>, (u16, &'static str)> {
    let cut = (408, "the request body was cut short");
    let mut body = Vec::new();
    loop {
        let line = read_line(reader).ok_or(cut)?;
        let size = line.split(';').next().unwrap_or_default().trim();
        let size = usize::from_str_radix(size, 16).map_err(|_| (400, "bad chunk size"))?;
        if size == 0 {
            for _ in 0..MAX_TRAILERS {
                if read_line(reader).ok_or(cut)?.is_empty() {
                    return Ok(body);
                }
            }
            return Err((400, "too many trailers"));
        }
        if size > MAX_BODY - body.len() {
            return Err((413, "the request body is too large"));
        }
        let start = body.len();
        body.resize(start + size, 0);
        reader.read_exact(&mut body[start..]).map_err(|_| cut)?;
        if !read_line(reader).ok_or(cut)?.is_empty() {
            return Err((400, "bad chunk"));
        }
    }
}

fn read_line(reader: &mut impl Read) -> Option<String> {
    let mut line = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        reader.read_exact(&mut byte).ok()?;
        if byte[0] == b'\n' {
            if line.last() == Some(&b'\r') {
                line.pop();
            }
            return String::from_utf8(line).ok();
        }
        line.push(byte[0]);
        if line.len() > 1024 {
            return None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proxy_https_rejects_plaintext_before_authentication_even_during_enablement() {
        use std::io::Write;
        struct Secure(AtomicBool);
        impl Backend for Secure {
            type Provider = dyn crate::Provider<Login = ()>;

            fn tls(&self, _: IpAddr) -> Result<Option<crate::tls::Files>> {
                Ok(self
                    .0
                    .swap(true, Ordering::SeqCst)
                    .then(|| crate::tls::Files {
                        certificate: "unused".into(),
                        key: "unused".into(),
                    }))
            }

            fn authenticate(&self, _: &str) -> Option<String> {
                panic!("plaintext reached authentication")
            }

            fn providers(&self) -> Vec<&Self::Provider> {
                vec![]
            }
        }

        for enabled in [true, false] {
            let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
            let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
            let (socket, _) = listener.accept().unwrap();
            client
                .write_all(b"GET /models HTTP/1.1\r\nx-api-key: synthetic\r\n\r\n")
                .unwrap();
            client.shutdown(std::net::Shutdown::Write).unwrap();
            let remote = IpAddr::from([192, 0, 2, 1]);
            connect(&Secure(AtomicBool::new(enabled)), socket, remote).unwrap();
            let mut reply = String::new();
            client.read_to_string(&mut reply).unwrap();
            assert!(reply.contains("Use HTTPS"), "{reply}");
        }
    }

    #[test]
    fn a_chunked_body_is_put_back_together() {
        let raw = b"5\r\nhello\r\n6;x=y\r\n world\r\n0\r\nTrailer: a\r\n\r\n";
        assert_eq!(read_chunked(&mut &raw[..]).unwrap(), b"hello world");
        assert_eq!(read_chunked(&mut &b"5\r\nhel"[..]).unwrap_err().0, 408);
        assert_eq!(read_chunked(&mut &b"zz\r\n"[..]).unwrap_err().0, 400);
        assert_eq!(read_chunked(&mut &b"2\r\nabX\r\n"[..]).unwrap_err().0, 400);
        assert_eq!(
            read_chunked(&mut &b"1\r\na\r\nffffffffffffffff\r\n"[..])
                .unwrap_err()
                .0,
            413
        );
        let trailers = format!("0\r\n{}\r\n", "T: x\r\n".repeat(MAX_TRAILERS + 1));
        assert_eq!(read_chunked(&mut trailers.as_bytes()).unwrap_err().0, 400);
    }

    #[test]
    fn paths_say_their_format() {
        assert_eq!(format_of("/v1/chat/completions"), Some(Format::Chat));
        assert_eq!(format_of("/v1/responses"), Some(Format::Responses));
        assert_eq!(format_of("/v1/messages"), Some(Format::Messages));
        assert_eq!(
            format_of("/v1/messages/count_tokens"),
            Some(Format::Messages)
        );
        assert_eq!(format_of("/v1/models"), None);
    }

    #[test]
    fn errors_take_the_clients_shape() {
        let anthropic = error_body(Some(Format::Messages), 401, "no");
        assert_eq!(anthropic["type"], "error");
        assert_eq!(anthropic["error"]["type"], "authentication_error");
        let openai = error_body(Some(Format::Chat), 404, "no");
        assert_eq!(openai["error"]["message"], "no");
        assert_eq!(openai["error"]["code"], 404);
    }
}
