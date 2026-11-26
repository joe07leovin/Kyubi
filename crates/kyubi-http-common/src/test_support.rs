//! A scriptable HTTP/1.1 server on loopback for the tests of every HTTP-family package (one
//! copy, rules.md 11). One request per connection; the handler sees each request and picks
//! a reply, which may be well-formed, raw bytes, silence or a dropped connection.
#![allow(clippy::unwrap_used, clippy::expect_used, missing_docs)]
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering},
};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// One received request.
#[derive(Debug, Clone)]
pub struct Seen {
    pub method: String,
    /// Path and query exactly as sent.
    pub target: String,
    /// Lower-case names, exact values.
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}
impl Seen {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }
    pub fn path(&self) -> &str {
        self.target.split('?').next().unwrap_or_default()
    }
    pub fn query(&self) -> Vec<(String, String)> {
        let q = self.target.split_once('?').map(|(_, q)| q).unwrap_or("");
        url::form_urlencoded::parse(q.as_bytes())
            .map(|(a, b)| (a.into_owned(), b.into_owned()))
            .collect()
    }
    pub fn query_value(&self, name: &str) -> Option<String> {
        self.query()
            .into_iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v)
    }
}

/// What the server answers.
pub enum Reply {
    /// Status, extra headers, body (Content-Length is added).
    Http(u16, Vec<(String, String)>, Vec<u8>),
    /// Exactly these bytes, then close.
    Raw(Vec<u8>),
    /// Say nothing for this long, then close.
    Silent(Duration),
    /// Close at once.
    Close,
}
impl Reply {
    pub fn ok(content_type: &str, body: impl Into<Vec<u8>>) -> Self {
        Self::Http(
            200,
            vec![("content-type".into(), content_type.into())],
            body.into(),
        )
    }
    pub fn status(status: u16) -> Self {
        Self::Http(status, vec![], vec![])
    }
}

pub type Handler = Arc<dyn Fn(&Seen) -> Reply + Send + Sync>;

/// A running server.
pub struct TestServer {
    pub port: u16,
    seen: Arc<Mutex<Vec<Seen>>>,
    pub busy: Arc<AtomicUsize>,
    pub peak: Arc<AtomicUsize>,
    /// Connections accepted (TLS handshakes included, whether or not they succeed).
    pub accepted: Arc<AtomicUsize>,
}
impl TestServer {
    /// Plain HTTP.
    pub async fn start(handler: impl Fn(&Seen) -> Reply + Send + Sync + 'static) -> Self {
        Self::launch(Arc::new(handler), None).await
    }
    /// TLS with this acceptor.
    pub async fn start_tls(
        handler: impl Fn(&Seen) -> Reply + Send + Sync + 'static,
        acceptor: tokio_rustls::TlsAcceptor,
    ) -> Self {
        Self::launch(Arc::new(handler), Some(acceptor)).await
    }
    async fn launch(handler: Handler, tls: Option<tokio_rustls::TlsAcceptor>) -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let seen: Arc<Mutex<Vec<Seen>>> = Arc::default();
        let busy: Arc<AtomicUsize> = Arc::default();
        let peak: Arc<AtomicUsize> = Arc::default();
        let accepted: Arc<AtomicUsize> = Arc::default();
        let (s, b, p, a) = (seen.clone(), busy.clone(), peak.clone(), accepted.clone());
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                a.fetch_add(1, Ordering::SeqCst);
                let (handler, s, b, p, tls) = (
                    handler.clone(),
                    s.clone(),
                    b.clone(),
                    p.clone(),
                    tls.clone(),
                );
                tokio::spawn(async move {
                    match tls {
                        None => serve(stream, handler, s, b, p).await,
                        Some(acceptor) => {
                            if let Ok(stream) = acceptor.accept(stream).await {
                                serve(stream, handler, s, b, p).await;
                            }
                        }
                    }
                });
            }
        });
        Self {
            port,
            seen,
            busy,
            peak,
            accepted,
        }
    }
    pub fn url(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{path}", self.port)
    }
    pub fn seen(&self) -> Vec<Seen> {
        self.seen.lock().unwrap().clone()
    }
    pub fn count(&self) -> usize {
        self.seen.lock().unwrap().len()
    }
}

async fn serve<S: AsyncRead + AsyncWrite + Unpin>(
    mut stream: S,
    handler: Handler,
    seen: Arc<Mutex<Vec<Seen>>>,
    busy: Arc<AtomicUsize>,
    peak: Arc<AtomicUsize>,
) {
    let mut bytes = Vec::new();
    let mut buffer = [0_u8; 8192];
    let (head, length) = loop {
        let Ok(n) = stream.read(&mut buffer).await else {
            return;
        };
        if n == 0 {
            return;
        }
        bytes.extend_from_slice(&buffer[..n]);
        if let Some(end) = bytes.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&bytes[..end]).to_string();
            let length = head
                .lines()
                .find_map(|l| {
                    l.to_ascii_lowercase()
                        .strip_prefix("content-length:")
                        .map(|v| v.trim().parse::<usize>().unwrap_or(0))
                })
                .unwrap_or(0);
            bytes.drain(..end + 4);
            break (head, length);
        }
        if bytes.len() > 1 << 20 {
            return;
        }
    };
    while bytes.len() < length {
        let Ok(n) = stream.read(&mut buffer).await else {
            return;
        };
        if n == 0 {
            return;
        }
        bytes.extend_from_slice(&buffer[..n]);
    }
    let mut lines = head.split("\r\n");
    let line = lines.next().unwrap_or_default();
    let mut parts = line.split(' ');
    let method = parts.next().unwrap_or_default().to_owned();
    let target = parts.next().unwrap_or_default().to_owned();
    let headers = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(n, v)| (n.trim().to_ascii_lowercase(), v.trim().to_owned()))
        .collect();
    let request = Seen {
        method,
        target,
        headers,
        body: bytes,
    };
    let now = busy.fetch_add(1, Ordering::SeqCst) + 1;
    peak.fetch_max(now, Ordering::SeqCst);
    seen.lock().unwrap().push(request.clone());
    let reply = handler(&request);
    match reply {
        Reply::Http(status, extra, body) => {
            let mut out = format!("HTTP/1.1 {status} X\r\nconnection: close\r\n");
            for (n, v) in extra {
                out.push_str(&format!("{n}: {v}\r\n"));
            }
            out.push_str(&format!("content-length: {}\r\n\r\n", body.len()));
            let mut wire = out.into_bytes();
            if request.method != "HEAD" {
                wire.extend_from_slice(&body);
            }
            let _ = stream.write_all(&wire).await;
        }
        Reply::Raw(raw) => {
            let _ = stream.write_all(&raw).await;
        }
        Reply::Silent(wait) => tokio::time::sleep(wait).await,
        Reply::Close => {}
    }
    let _ = stream.flush().await;
    let _ = stream.shutdown().await;
    busy.fetch_sub(1, Ordering::SeqCst);
}
