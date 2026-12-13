//! One blocking connection, plain or TLS, with a line reader: what IMAP, SMTP
//! and the OAuth token request all speak over.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use rustls::pki_types::{CertificateDer, ServerName, pem::PemObject};
use rustls::{ClientConfig, ClientConnection, RootCertStore, StreamOwned};

pub type Res<T> = Result<T, String>;

enum S {
    Plain(TcpStream),
    Tls(Box<StreamOwned<ClientConnection, TcpStream>>),
}

pub struct Wire {
    s: S,
    buf: Vec<u8>,
}

/// The system's CA bundle (ca-certificates), read once.
fn config() -> Res<Arc<ClientConfig>> {
    static C: OnceLock<Result<Arc<ClientConfig>, String>> = OnceLock::new();
    C.get_or_init(|| {
        let mut roots = RootCertStore::empty();
        for f in [
            "/etc/ssl/certs/ca-certificates.crt",
            "/etc/ssl/cert.pem",
            "/etc/pki/tls/certs/ca-bundle.crt",
        ] {
            if let Ok(it) = CertificateDer::pem_file_iter(f) {
                roots.add_parsable_certificates(it.flatten());
                break;
            }
        }
        if roots.is_empty() {
            return Err("no CA certificates (install ca-certificates)".into());
        }
        // ring: small and C-only to build; rustls now nudges towards aws-lc for
        // post-quantum key exchange, which costs cmake and ~2 MB more.
        #[allow(deprecated)]
        let p = Arc::new(rustls::crypto::ring::default_provider());
        Ok(Arc::new(
            ClientConfig::builder_with_provider(p)
                .with_safe_default_protocol_versions()
                .map_err(|e| e.to_string())?
                .with_root_certificates(roots)
                .with_no_client_auth(),
        ))
    })
    .clone()
}

impl Wire {
    pub fn plain(host: &str, port: u16) -> Res<Self> {
        let t = TcpStream::connect((host, port)).map_err(|e| format!("{host}:{port}: {e}"))?;
        let d = Some(Duration::from_secs(60));
        let _ = t.set_read_timeout(d);
        let _ = t.set_write_timeout(d);
        Ok(Wire {
            s: S::Plain(t),
            buf: Vec::new(),
        })
    }

    pub fn tls(host: &str, port: u16) -> Res<Self> {
        Self::plain(host, port)?.starttls(host)
    }

    /// Wrap the connection in TLS (after STARTTLS, or straight away).
    pub fn starttls(self, host: &str) -> Res<Self> {
        let S::Plain(t) = self.s else {
            return Ok(self);
        };
        let name = ServerName::try_from(host.to_owned()).map_err(|e| e.to_string())?;
        let c = ClientConnection::new(config()?, name).map_err(|e| e.to_string())?;
        let mut s = StreamOwned::new(c, t);
        // Handshake now, so a bad certificate fails here with its reason.
        while s.conn.is_handshaking() {
            s.conn
                .complete_io(&mut s.sock)
                .map_err(|e| format!("{host}: {e}"))?;
        }
        Ok(Wire {
            s: S::Tls(Box::new(s)),
            buf: Vec::new(),
        })
    }

    fn fill(&mut self) -> Res<()> {
        let mut b = [0; 16384];
        let n = match &mut self.s {
            S::Plain(t) => t.read(&mut b),
            S::Tls(t) => t.read(&mut b),
        }
        .map_err(|e| e.to_string())?;
        if n == 0 {
            return Err("the server closed the connection".into());
        }
        self.buf.extend_from_slice(&b[..n]);
        Ok(())
    }

    /// The next line, without its CRLF.
    pub fn line(&mut self) -> Res<Vec<u8>> {
        loop {
            if let Some(i) = self.buf.iter().position(|&c| c == b'\n') {
                let mut l: Vec<u8> = self.buf.drain(..=i).collect();
                l.pop();
                if l.last() == Some(&b'\r') {
                    l.pop();
                }
                return Ok(l);
            }
            self.fill()?;
        }
    }

    /// Exactly `n` bytes (an IMAP literal).
    pub fn take(&mut self, n: usize) -> Res<Vec<u8>> {
        while self.buf.len() < n {
            self.fill()?;
        }
        Ok(self.buf.drain(..n).collect())
    }

    /// Everything until the server closes (an HTTP/1.0 answer).
    pub fn rest(&mut self) -> Vec<u8> {
        while self.fill().is_ok() {}
        std::mem::take(&mut self.buf)
    }

    pub fn send(&mut self, b: &[u8]) -> Res<()> {
        match &mut self.s {
            S::Plain(t) => t.write_all(b).and_then(|()| t.flush()),
            S::Tls(t) => t.write_all(b).and_then(|()| t.flush()),
        }
        .map_err(|e| e.to_string())
    }
}

/// An HTTPS POST of a form, for OAuth tokens: the answer's body.
pub fn post(host: &str, path: &str, form: &str) -> Res<Vec<u8>> {
    let mut w = Wire::tls(host, 443)?;
    w.send(
        format!(
            "POST {path} HTTP/1.0\r\nHost: {host}\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{form}",
            form.len()
        )
        .as_bytes(),
    )?;
    let r = w.rest();
    let i = r
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or("no HTTP answer")?;
    Ok(r[i + 4..].to_vec())
}
