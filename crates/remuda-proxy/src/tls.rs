use crate::http::{Connection, remaining};
use anyhow::Result;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, pem::PemObject};
use rustls::{ServerConfig, ServerConnection, StreamOwned};
use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

pub struct Files {
    pub certificate: PathBuf,
    pub key: PathBuf,
}

impl Files {
    pub fn load(&self) -> Result<(ServerConfig, CertificateDer<'static>)> {
        let chain =
            CertificateDer::pem_file_iter(&self.certificate)?.collect::<Result<Vec<_>, _>>()?;
        let leaf = chain
            .first()
            .ok_or_else(|| anyhow::anyhow!("empty proxy certificate chain"))?
            .clone();
        let key = PrivateKeyDer::from_pem_file(&self.key)?;
        let config = ServerConfig::builder_with_provider(Arc::new(
            rustls::crypto::aws_lc_rs::default_provider(),
        ))
        .with_safe_default_protocol_versions()?
        .with_no_client_auth()
        .with_single_cert(chain, key)?;
        Ok((config, leaf))
    }

    pub(crate) fn accept(&self, stream: TcpStream, deadline: Instant) -> Result<impl Connection> {
        let (config, _) = self.load()?;
        let mut connection = ServerConnection::new(Arc::new(config))?;
        let mut transport = Transport {
            stream,
            deadline,
            handshaking: true,
        };
        while connection.is_handshaking() {
            connection.complete_io(&mut transport)?;
        }
        transport.handshaking = false;
        Ok(StreamOwned::new(connection, transport))
    }
}

struct Transport {
    stream: TcpStream,
    deadline: Instant,
    handshaking: bool,
}

impl Read for Transport {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.stream
            .set_read_timeout(Some(remaining(self.deadline)?))?;
        self.stream.read(buf)
    }
}

impl Write for Transport {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if self.handshaking {
            self.stream
                .set_write_timeout(Some(remaining(self.deadline)?))?;
        }
        self.stream.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.stream.flush()
    }
}

impl Connection for StreamOwned<ServerConnection, Transport> {
    fn socket(&self) -> &TcpStream {
        &self.sock.stream
    }

    fn set_read_deadline(&mut self, deadline: Instant) -> io::Result<()> {
        remaining(deadline)?;
        self.sock.deadline = deadline;
        Ok(())
    }

    fn encrypted(&self) -> bool {
        true
    }
    fn finish(&mut self) {
        self.conn.send_close_notify();
        let _ = self.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::time::Duration;

    #[test]
    fn tls_transport_rechecks_the_deadline_between_reads() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let mut transport = Transport {
            stream: listener.accept().unwrap().0,
            deadline: Instant::now() + Duration::from_secs(2),
            handshaking: false,
        };
        client.write_all(b"abc").unwrap();
        let mut byte = [0];
        transport.read_exact(&mut byte).unwrap();
        transport.deadline = Instant::now();
        assert_eq!(
            transport.read(&mut byte).unwrap_err().kind(),
            io::ErrorKind::TimedOut
        );
        transport.deadline = Instant::now() + Duration::from_secs(2);
        transport.read_exact(&mut byte).unwrap();
        assert_eq!(&byte, b"b");
    }
}
