//! The listeners remote access opens beside the one on 127.0.0.1.

use std::collections::BTreeMap;
use std::io;
use std::net::{IpAddr, TcpListener};
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;

pub type Bind = fn(IpAddr, u16) -> io::Result<TcpListener>;

pub fn bind(ip: IpAddr, port: u16) -> io::Result<TcpListener> {
    TcpListener::bind((ip, port))
}

/// Told to stop, and waited for, when dropped, so its address is free again.
struct Listening {
    stop: Arc<AtomicBool>,
    accepting: Option<JoinHandle<()>>,
}

impl Drop for Listening {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.accepting.take()
            && t.thread().id() != std::thread::current().id()
        {
            let _ = t.join();
        }
    }
}

#[derive(Default)]
pub struct Doors(Mutex<Inner>);

#[derive(Default)]
struct Inner {
    port: u16,
    by: BTreeMap<IpAddr, Result<Listening, String>>,
    /// Moves when a listener does, so the page hears of it.
    changes: u64,
}

impl Doors {
    /// Listens on exactly `wanted`, trying again each one that is not up: at
    /// boot the service can start before its interface has an address.
    pub fn apply(
        &self,
        wanted: &[IpAddr],
        port: u16,
        bind: &dyn Fn(IpAddr, u16) -> io::Result<TcpListener>,
        accept: &dyn Fn(TcpListener, Arc<AtomicBool>) -> io::Result<JoinHandle<()>>,
    ) {
        let Ok(mut inner) = self.0.lock() else {
            return;
        };
        let moved = std::mem::replace(&mut inner.port, port) != port;
        let gone: Vec<IpAddr> = inner
            .by
            .keys()
            .filter(|ip| moved || !wanted.contains(ip))
            .copied()
            .collect();
        for ip in gone {
            if inner.by.remove(&ip).is_some_and(|d| d.is_ok()) {
                eprintln!("remote access: no longer listening on {ip}");
            }
            inner.changes += 1;
        }
        for ip in wanted {
            if inner.by.get(ip).is_some_and(Result::is_ok) {
                continue;
            }
            let opened = bind(*ip, port).and_then(|listener| {
                let stop = Arc::new(AtomicBool::new(false));
                let accepting = accept(listener, Arc::clone(&stop))?;
                Ok(Listening {
                    stop,
                    accepting: Some(accepting),
                })
            });
            let opened = opened.map_err(|e| match e.kind() {
                io::ErrorKind::AddrNotAvailable => "this machine does not have the address".into(),
                io::ErrorKind::AddrInUse => format!("another program listens on port {port}"),
                _ => e.to_string(),
            });
            let before = inner.by.get(ip).and_then(|d| d.as_ref().err());
            match &opened {
                Ok(_) => eprintln!("remote access: listening on {ip} port {port}"),
                Err(e) if before == Some(e) => continue,
                Err(e) => eprintln!("remote access: cannot listen on {ip} yet: {e}; trying again"),
            }
            inner.by.insert(*ip, opened);
            inner.changes += 1;
        }
    }

    /// Why each address is not listened on, or nothing for one that is.
    pub fn status(&self) -> Vec<(IpAddr, Option<String>)> {
        self.0.lock().map_or_else(
            |_| Vec::new(),
            |inner| {
                inner
                    .by
                    .iter()
                    .map(|(ip, d)| (*ip, d.as_ref().err().cloned()))
                    .collect()
            },
        )
    }

    pub fn changes(&self) -> u64 {
        self.0.lock().map_or(0, |inner| inner.changes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpStream;

    #[test]
    fn an_address_missing_at_startup_is_listened_on_once_it_appears() {
        let doors = Doors::default();
        let (up, bound) = (AtomicBool::new(false), Mutex::new(None));
        let tailscale: IpAddr = "100.64.0.9".parse().unwrap();
        let bind = |ip: IpAddr, _: u16| {
            assert_eq!(ip, tailscale);
            if !up.load(Ordering::SeqCst) {
                return Err(io::ErrorKind::AddrNotAvailable.into());
            }
            let l = TcpListener::bind(("127.0.0.1", 0))?;
            *bound.lock().unwrap() = Some(l.local_addr()?);
            Ok(l)
        };
        let closed = Arc::new(AtomicBool::new(false));
        let accept = |listener: TcpListener, stop: Arc<AtomicBool>| {
            let closed = Arc::clone(&closed);
            std::thread::Builder::new().spawn(move || {
                while !stop.load(Ordering::SeqCst) {
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                drop(listener);
                closed.store(true, Ordering::SeqCst);
            })
        };
        let apply = |wanted: &[IpAddr]| doors.apply(wanted, 7429, &bind, &accept);

        apply(&[tailscale]);
        let (_, why) = doors.status().remove(0);
        assert!(why.unwrap().contains("does not have the address"));
        let changes = doors.changes();
        apply(&[tailscale]);
        assert_eq!(doors.changes(), changes, "a retry that changed nothing");

        up.store(true, Ordering::SeqCst);
        apply(&[tailscale]);
        assert_eq!(doors.status(), [(tailscale, None)]);
        assert!(doors.changes() > changes);
        let addr = bound.lock().unwrap().unwrap();
        assert!(TcpStream::connect(addr).is_ok());
        apply(&[tailscale]);
        assert_eq!(bound.lock().unwrap().unwrap(), addr, "it was bound twice");

        apply(&[]);
        assert!(doors.status().is_empty());
        assert!(closed.load(Ordering::SeqCst));
    }

    #[test]
    fn an_address_another_program_holds_says_so() {
        let held = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let addr = held.local_addr().unwrap();
        let doors = Doors::default();
        doors.apply(&[addr.ip()], addr.port(), &bind, &|_, _| unreachable!());
        let (_, why) = doors.status().remove(0);
        assert!(why.unwrap().contains("another program"));
    }
}
