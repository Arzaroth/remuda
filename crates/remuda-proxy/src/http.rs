//! HTTP/1 primitives shared by the proxy and the host's control page.
use serde_json::Value;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
use std::time::{Duration, Instant};

const MAX_HEAD: usize = 16 * 1024;
const MAX_DRAIN: usize = 64 * 1024;

#[derive(Debug)]
pub struct Response {
    pub status: u16,
    pub content_type: &'static str,
    pub body: String,
    pub headers: Vec<(&'static str, String)>,
}

impl Response {
    pub fn new(status: u16, content_type: &'static str, body: String) -> Self {
        Response {
            status,
            content_type,
            body,
            headers: Vec::new(),
        }
    }

    pub fn json(status: u16, body: Value) -> Self {
        Self::new(status, "application/json", body.to_string())
    }

    pub fn with(mut self, name: &'static str, value: String) -> Self {
        self.headers.push((name, value));
        self
    }
}

pub struct Slot(Arc<AtomicUsize>);

impl Slot {
    pub fn take(taken: &Arc<AtomicUsize>, limit: usize) -> Option<Slot> {
        if taken.fetch_add(1, Ordering::SeqCst) >= limit {
            taken.fetch_sub(1, Ordering::SeqCst);
            return None;
        }
        Some(Slot(Arc::clone(taken)))
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

pub trait Connection: Read + Write {
    fn socket(&self) -> &TcpStream;
    fn set_read_deadline(&mut self, deadline: Instant) -> std::io::Result<()> {
        self.socket().set_read_timeout(Some(remaining(deadline)?))
    }
    fn encrypted(&self) -> bool {
        false
    }
    fn finish(&mut self) {
        let _ = self.flush();
    }
}

pub(crate) fn remaining(deadline: Instant) -> std::io::Result<Duration> {
    deadline
        .checked_duration_since(Instant::now())
        .filter(|left| !left.is_zero())
        .ok_or_else(|| std::io::ErrorKind::TimedOut.into())
}

impl Connection for TcpStream {
    fn socket(&self) -> &TcpStream {
        self
    }
}

/// How long an answered connection is drained, all reads together.
pub const LINGER: Duration = Duration::from_millis(300);

/// Answers without reading the rest of the request. Closing with that still
/// unread resets the connection and the client never sees the answer, so
/// whatever arrives in the next moment is read and dropped.
pub fn close_with(mut stream: impl Connection, response: &Response, linger: Duration) {
    let _ = stream
        .socket()
        .set_write_timeout(Some(Duration::from_secs(1)));
    let _ = write_response(&mut stream, response);
    stream.finish();
    let _ = stream.socket().shutdown(std::net::Shutdown::Write);
    let until = Instant::now() + linger;
    let mut sink = [0u8; 4096];
    let mut drained = 0;
    if linger.is_zero() {
        let _ = stream.socket().set_nonblocking(true);
    }
    while drained < MAX_DRAIN {
        if !linger.is_zero() && stream.set_read_deadline(until).is_err() {
            break;
        }
        match stream.read(&mut sink) {
            Ok(0) | Err(_) => break,
            Ok(n) => drained += n,
        }
    }
}

pub struct Head {
    pub method: String,
    pub path: String,
    pub headers: Vec<(String, String)>,
    /// Bytes past the blank line: the start of the body.
    pub rest: Vec<u8>,
}

impl Head {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

pub(crate) fn model_path(path: &str) -> Option<&str> {
    let path = path
        .strip_prefix("/v1beta/models")
        .or_else(|| path.strip_prefix("/v1/models"))?;
    if path.is_empty() {
        Some("")
    } else {
        path.strip_prefix('/')
    }
}

pub fn read_head(stream: &mut impl Connection, deadline: Instant) -> Option<Head> {
    read_proxy_head(stream, deadline).map(|(head, _)| head)
}

pub(crate) fn read_proxy_head(
    stream: &mut impl Connection,
    deadline: Instant,
) -> Option<(Head, bool)> {
    let mut buf = Vec::with_capacity(1024);
    let mut chunk = [0u8; 1024];
    let end = loop {
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i;
        }
        if buf.len() > MAX_HEAD {
            return None;
        }
        stream.set_read_deadline(deadline).ok()?;
        match stream.read(&mut chunk) {
            Ok(0) | Err(_) => return None,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
        }
    };
    let text = std::str::from_utf8(&buf[..end]).ok()?;
    let mut lines = text.split("\r\n");
    let mut request = lines.next()?.split(' ');
    let method = request.next()?.to_owned();
    let target = request.next()?;
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let mut headers: Vec<_> = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_owned(), v.trim().to_owned()))
        .collect();
    if model_path(path).is_some()
        && let Some(key) = query.split('&').find_map(|s| s.strip_prefix("key="))
        && let Ok(key) = urlencoding::decode(key)
        && !key.contains(char::is_control)
    {
        headers.push(("x-goog-api-key".to_owned(), key.into_owned()));
    }
    let sse = query
        .split('&')
        .find_map(|s| s.strip_prefix("alt="))
        .and_then(|alt| urlencoding::decode(alt).ok())
        .is_some_and(|alt| alt == "sse");
    Some((
        Head {
            method,
            path: path.to_owned(),
            headers,
            rest: buf[end + 4..].to_vec(),
        },
        sse,
    ))
}

fn reason(status: u16) -> &'static str {
    reqwest::StatusCode::from_u16(status)
        .ok()
        .and_then(|s| s.canonical_reason())
        .unwrap_or("")
}

/// Without a length, the body runs until the connection closes.
pub fn write_head(
    stream: &mut impl Write,
    status: u16,
    content_type: &str,
    length: Option<usize>,
    extra: &[(&str, String)],
) -> std::io::Result<()> {
    write!(
        stream,
        "HTTP/1.1 {status} {}\r\nContent-Type: {content_type}\r\n",
        reason(status)
    )?;
    if let Some(length) = length {
        write!(stream, "Content-Length: {length}\r\n")?;
    }
    for (name, value) in extra {
        write!(stream, "{name}: {value}\r\n")?;
    }
    write!(
        stream,
        "Cache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\n\
         Referrer-Policy: no-referrer\r\nConnection: close\r\n\r\n"
    )
}

fn write_response(stream: &mut impl Write, r: &Response) -> std::io::Result<()> {
    write_head(
        stream,
        r.status,
        r.content_type,
        Some(r.body.len()),
        &r.headers,
    )?;
    stream.write_all(r.body.as_bytes())?;
    stream.flush()
}
