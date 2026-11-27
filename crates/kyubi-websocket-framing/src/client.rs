//! WebSocket upgrade through the shared fixed-origin HTTP/TLS/authentication client.
use crate::{Error, Limits, Result};

use std::{
    future::Future,
    io::{self, Read, Write},
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    runtime::Handle,
};
use tungstenite::{
    WebSocket,
    handshake::client::generate_key,
    handshake::derive_accept_key,
    http::{HeaderMap, HeaderValue, header},
    protocol::Role,
};

/// Upgraded connection for the blocking framing worker. Each read can wake the heartbeat.
pub struct Stream {
    io: reqwest::Upgraded,
    runtime: Handle,
    timeout: Duration,
}
fn wait<T>(
    runtime: &Handle,
    timeout: Duration,
    future: impl Future<Output = io::Result<T>>,
) -> io::Result<T> {
    runtime.block_on(async {
        tokio::time::timeout(timeout, future)
            .await
            .map_err(|_| io::Error::from(io::ErrorKind::TimedOut))?
    })
}
impl Read for Stream {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        wait(&self.runtime, self.timeout, self.io.read(b))
    }
}
impl Write for Stream {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        wait(&self.runtime, self.timeout, self.io.write(b))
    }
    fn flush(&mut self) -> io::Result<()> {
        wait(&self.runtime, self.timeout, self.io.flush())
    }
}
/// Authenticate, negotiate the optional subprotocol and transfer the stream to a blocking worker.
pub async fn connect<F: Future<Output = Result<reqwest::Response>>>(
    upgrade: impl FnOnce(HeaderMap) -> F,
    protocol: Option<&str>,
    limits: &Limits,
    io_timeout: Duration,
) -> Result<WebSocket<Stream>> {
    let config = limits.config()?;
    if io_timeout.is_zero() {
        return Err(Error::Invalid("zero socket deadline"));
    }
    let key = generate_key();
    let mut headers = HeaderMap::new();
    headers.insert(header::CONNECTION, HeaderValue::from_static("Upgrade"));
    headers.insert(header::UPGRADE, HeaderValue::from_static("websocket"));
    headers.insert(
        header::SEC_WEBSOCKET_VERSION,
        HeaderValue::from_static("13"),
    );
    headers.insert(
        header::SEC_WEBSOCKET_KEY,
        HeaderValue::from_str(&key).map_err(|_| Error::Invalid("invalid handshake key"))?,
    );
    if let Some(protocol) = protocol {
        headers.insert(
            header::SEC_WEBSOCKET_PROTOCOL,
            HeaderValue::from_str(protocol).map_err(|_| Error::Invalid("invalid subprotocol"))?,
        );
    }
    let reply = upgrade(headers).await?;
    if reply.status() != 101 {
        return Err(Error::Upgrade(reply.status().as_u16()));
    }
    let headers = reply.headers();
    let text = |name| headers.get(name).and_then(|v| v.to_str().ok());
    if !text(header::UPGRADE).is_some_and(|v| v.eq_ignore_ascii_case("websocket"))
        || !text(header::CONNECTION).is_some_and(|v| {
            v.split(',')
                .any(|token| token.trim().eq_ignore_ascii_case("upgrade"))
        })
        || text(header::SEC_WEBSOCKET_ACCEPT) != Some(derive_accept_key(key.as_bytes()).as_str())
        || text(header::SEC_WEBSOCKET_PROTOCOL) != protocol
        || headers.contains_key(header::SEC_WEBSOCKET_EXTENSIONS)
    {
        return Err(Error::Invalid("invalid WebSocket upgrade response"));
    }
    let io = reply
        .upgrade()
        .await
        .map_err(|_| Error::Invalid("failed to upgrade connection"))?;
    let stream = Stream {
        io,
        runtime: Handle::current(),
        timeout: io_timeout,
    };
    Ok(WebSocket::from_raw_socket(
        stream,
        Role::Client,
        Some(config),
    ))
}
