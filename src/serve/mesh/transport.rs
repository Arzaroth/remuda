use super::{Capabilities, Fallback, Peer, Sample};
use crate::watch;
use anyhow::{Result, ensure};
use remuda_proxy::{http::write_head, mesh::Request};
use reqwest::{blocking::Client, redirect::Policy};
use std::io::{Read, Write};
use std::time::{Duration, Instant};

pub(super) const OFFLINE: &str = "Connection failed";
const PEER_IDLE: Duration = Duration::from_secs(if cfg!(test) { 2 } else { 120 });
pub(super) enum Failure {
    Skip(&'static str),
    Stop(&'static str),
}

fn network(error: &reqwest::Error) -> bool {
    use std::error::Error;
    use std::io::ErrorKind;
    if error.is_dns() {
        return true;
    }
    if !error.is_connect() {
        return false;
    }
    let mut cause = error.source();
    while let Some(e) = cause {
        if let Some(io) = e.downcast_ref::<std::io::Error>()
            && matches!(
                io.kind(),
                ErrorKind::ConnectionRefused
                    | ErrorKind::NetworkUnreachable
                    | ErrorKind::HostUnreachable
                    | ErrorKind::TimedOut
            )
        {
            return true;
        }
        cause = e.source();
    }
    error.is_timeout()
}

impl Peer {
    fn client(&self) -> Result<Client> {
        let mut builder = Client::builder()
            .no_proxy()
            .http1_only()
            .redirect(Policy::none())
            .retry(reqwest::retry::never())
            .timeout(PEER_IDLE)
            .connect_timeout(Duration::from_secs(3));
        if let Some(pin) = &self.pin {
            ensure!(self.origin.starts_with("https://"), "pin requires HTTPS");
            builder = builder.tls_backend_preconfigured(watch::pin::config(pin)?);
        }
        Ok(builder.build()?)
    }

    fn discover(&self) -> Result<Capabilities, &'static str> {
        let response = self
            .client()
            .map_err(|_| "Invalid certificate settings")?
            .get(format!("{}/mesh/v1/capabilities", self.origin))
            .bearer_auth(&self.key)
            .timeout(Duration::from_secs(5))
            .send()
            .map_err(|e| {
                if network(&e) {
                    OFFLINE
                } else {
                    "Cannot reach peer or verify its certificate"
                }
            })?;
        match response.status().as_u16() {
            200 => {}
            401 | 403 => return Err("Peer key denied. Enable incoming mesh access on the peer."),
            _ => return Err("Peer does not support mesh discovery"),
        }
        let mut body = Vec::new();
        response
            .take(65537)
            .read_to_end(&mut body)
            .map_err(|_| "Incomplete capability report")?;
        if body.len() > 65536 {
            return Err("Capability report too large");
        }
        let c: Capabilities =
            serde_json::from_slice(&body).map_err(|_| "Invalid capability report")?;
        if c.protocol != 1
            || !c.streaming
            || !["messages", "responses", "chat", "gemini"]
                .iter()
                .all(|format| c.formats.iter().any(|f| f == format))
        {
            return Err("Incompatible peer");
        }
        Ok(c)
    }

    pub(super) fn probe(&self) -> Sample {
        let start = Instant::now();
        let result = self.discover();
        Sample {
            at: Instant::now(),
            latency: start.elapsed().as_millis() as u64,
            result,
        }
    }

    pub(super) fn send(
        &self,
        call: &Request<'_>,
        mut out: &mut dyn Write,
        f: Fallback,
        more: bool,
    ) -> Result<&'static str, Failure> {
        use Failure::*;
        let client = self
            .client()
            .map_err(|_| Stop("Invalid certificate settings"))?;
        let mut req = client
            .post(format!("{}/mesh/v1{}", self.origin, call.path))
            .bearer_auth(&self.key)
            .json(call.body);
        for (k, v) in call.headers() {
            req = req.header(k, v);
        }
        if more && f.quota {
            req = req.header("x-remuda-check-quota", "1")
        }
        let mut response = req.send().map_err(|e| {
            if network(&e) && f.connection && more {
                Skip(OFFLINE)
            } else {
                Stop("Peer request failed. No replay.")
            }
        })?;
        let status = response.status().as_u16();
        let header = |name: &str| response.headers().get(name).and_then(|v| v.to_str().ok());
        if more {
            match (status, header("x-remuda-declined")) {
                (429, Some("quota")) if f.quota => return Err(Skip("Quota exhausted")),
                (503, Some("unavailable")) if f.unavailable => {
                    return Err(Skip("Provider unavailable"));
                }
                _ => {}
            }
        }
        let content = header("content-type").unwrap_or("application/json");
        let streaming = content.starts_with("text/event-stream");
        let extra = ["retry-after", "request-id", "x-request-id"]
            .into_iter()
            .filter_map(|k| header(k).map(|v| (k, v.to_owned())))
            .collect::<Vec<_>>();
        let mut body = [0; 16384];
        if write_head(
            &mut out,
            status,
            content,
            response.content_length().and_then(|l| l.try_into().ok()),
            &extra,
        )
        .and_then(|_| out.flush())
        .is_err()
        {
            return Ok("Client disconnected");
        }
        loop {
            match response.read(&mut body) {
                Ok(0) => {
                    return Ok(if streaming {
                        "Stream closed"
                    } else if (200..300).contains(&status) {
                        "Delivered"
                    } else {
                        "Peer refused"
                    });
                }
                Ok(n) => {
                    if out.write_all(&body[..n]).and_then(|_| out.flush()).is_err() {
                        return Ok("Client disconnected");
                    }
                }
                Err(_) => return Ok("Interrupted. No replay."),
            }
        }
    }
}
