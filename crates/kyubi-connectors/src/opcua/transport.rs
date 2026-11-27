//! The TCP connection to an OPC UA server: every address the host resolves
//! to is tried in turn (ADR 0008, finding 13).
//!
//! The library connects only to the first address. `localhost` resolves to
//! `::1` first on macOS, so a server listening on 127.0.0.1 only would be
//! refused. The endpoint URL is left as configured, so the server
//! certificate is still checked against the configured host name.
//!
//! The session's connector also adds the reconnect jitter: the library
//! sleeps its exponential backoff between attempts, and each attempt then
//! waits a further random share of that delay (`backoff.rs`) before
//! connecting.
//!
//! Each attempt (the TCP connect and the `Hello`/`Acknowledge` exchange) is
//! bounded by `timeouts.connect`. The library bounds neither, so on a
//! network that drops packets silently an attempt would wait forever.

use std::future::Future;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use opcua::client::transport::{
    Connector, RequestRecv, SecureChannelState, StreamConnection, StreamConnector,
    TransportConfiguration,
};
use opcua::client::{ConnectionSource, DirectConnectionSource};
use opcua::core::comms::tcp_codec::TcpCodec;
use opcua::core::comms::url::hostname_port_from_url;
use opcua::types::{DecodingOptions, EndpointDescription, Error, StatusCode};
use tokio::io::{ReadHalf, WriteHalf};
use tokio::net::TcpStream;
use tokio_util::codec::FramedRead;

use kyubi_retry::Backoff;

/// The default OPC UA port, for a URL without one.
const DEFAULT_PORT: u16 = 4840;

type Connection = StreamConnection<ReadHalf<TcpStream>, WriteHalf<TcpStream>>;
type Connecting = Pin<Box<dyn Future<Output = Result<Connection, Error>> + Send + Sync>>;

/// The library's connector, with [`connect`] in place of its own TCP
/// connect.
pub(super) type EachAddressConnector = StreamConnector<
    ReadHalf<TcpStream>,
    WriteHalf<TcpStream>,
    fn(String, DecodingOptions) -> Connecting,
    Connecting,
>;

/// A connector to `url` that tries each address its host resolves to.
fn each_address(url: &str) -> EachAddressConnector {
    StreamConnector::new(
        connect as fn(String, DecodingOptions) -> Connecting,
        url.to_owned(),
    )
}

/// A connector to `url` that tries each address its host resolves to,
/// without jitter: for asking for endpoints, which is one attempt.
///
/// Always a [`JitteredConnector`]: its `connect` states that its future is
/// `Send`, which the compiler proves there; through the library's generic
/// code it cannot, and the session could not be set up on a spawned task.
pub(super) fn connector(url: &str, timeout: Duration) -> JitteredConnector {
    JitteredConnector {
        inner: each_address(url),
        backoff: Arc::new(Mutex::new(Backoff::without_jitter())),
        timeout,
    }
}

/// [`connector`], waiting a random share of the current backoff before
/// each attempt. The attempts start over after a successful connect.
pub(super) struct JitteredConnector {
    inner: EachAddressConnector,
    backoff: Arc<Mutex<Backoff>>,
    /// How long one attempt may take, after its jitter.
    timeout: Duration,
}

impl Connector for JitteredConnector {
    type Transport = <EachAddressConnector as Connector>::Transport;

    fn connect(
        &self,
        channel: Arc<SecureChannelState>,
        outgoing: RequestRecv,
        config: TransportConfiguration,
    ) -> impl Future<Output = Result<Self::Transport, Error>> + Send + Sync {
        let jitter = lock(&self.backoff).next_jitter();
        let backoff = self.backoff.clone();
        let limit = self.timeout;
        let connecting = self.inner.connect(channel, outgoing, config);
        async move {
            tokio::time::sleep(jitter).await;
            let transport = tokio::time::timeout(limit, connecting)
                .await
                .unwrap_or_else(|_| {
                    Err(Error::new(
                        StatusCode::BadTimeout,
                        format!("no connection within {limit:?} (timeouts.connect_ms)"),
                    ))
                });
            if transport.is_ok() {
                lock(&backoff).reset();
            }
            transport
        }
    }

    fn default_endpoint(&self) -> EndpointDescription {
        self.inner.default_endpoint()
    }
}

/// Where the session's connections come from: a [`JitteredConnector`] for
/// the endpoint's URL.
pub(super) struct EachAddress {
    /// Counts the attempts of the current series; shared by every connector
    /// this source builds.
    pub(super) backoff: Arc<Mutex<Backoff>>,
    /// How long one attempt may take: `timeouts.connect`.
    pub(super) timeout: Duration,
}

impl ConnectionSource for EachAddress {
    type Builder = JitteredConnector;

    fn get_connector(&self, endpoint: &EndpointDescription) -> Result<Self::Builder, Error> {
        // Checked like the library's own source does.
        DirectConnectionSource.get_connector(endpoint)?;
        Ok(JitteredConnector {
            inner: each_address(endpoint.endpoint_url.as_ref()),
            backoff: self.backoff.clone(),
            timeout: self.timeout,
        })
    }
}

fn connect(url: String, decoding: DecodingOptions) -> Connecting {
    Box::pin(async move {
        let (host, port) = hostname_port_from_url(&url, DEFAULT_PORT)
            .map_err(|status| Error::new(status, format!("{url} has no host and port")))?;
        let addresses: Vec<SocketAddr> = tokio::net::lookup_host((host.as_str(), port))
            .await
            .map_err(|e| {
                Error::new(
                    StatusCode::BadTcpEndpointUrlInvalid,
                    format!("cannot resolve {host}: {e}"),
                )
            })?
            .collect();
        let stream = connect_any(&addresses).await.map_err(|tried| {
            Error::new(
                StatusCode::BadCommunicationError,
                format!("cannot connect to {url}: {tried}"),
            )
        })?;
        let (reader, writer) = tokio::io::split(stream);
        Ok(StreamConnection::new(
            FramedRead::new(reader, TcpCodec::new(decoding)),
            writer,
            url,
        ))
    })
}

/// The backoff, even if a panic poisoned its lock: it only holds counters.
fn lock(backoff: &Mutex<Backoff>) -> std::sync::MutexGuard<'_, Backoff> {
    backoff
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Connects to the first of `addresses` that accepts, in order. The error
/// names every address tried and why it failed.
pub(super) async fn connect_any(addresses: &[SocketAddr]) -> Result<TcpStream, String> {
    let mut failures = Vec::new();
    for &address in addresses {
        match TcpStream::connect(address).await {
            Ok(stream) => {
                if !failures.is_empty() {
                    tracing::debug!(%address, earlier = %failures.join("; "), "connected after other addresses failed");
                }
                return Ok(stream);
            }
            Err(e) => failures.push(format!("{address}: {e}")),
        }
    }
    Err(if failures.is_empty() {
        "the host resolves to no address".to_owned()
    } else {
        failures.join("; ")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Hold the port without listening so a parallel fixture cannot reuse it.
    fn closed_port() -> tokio::net::TcpSocket {
        let socket = tokio::net::TcpSocket::new_v4().unwrap();
        socket.bind(([127, 0, 0, 1], 0).into()).unwrap();
        socket
    }

    #[tokio::test]
    async fn the_next_address_is_tried_when_one_refuses() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let open = listener.local_addr().unwrap();
        let closed = closed_port();
        let stream = connect_any(&[closed.local_addr().unwrap(), open])
            .await
            .unwrap();
        assert_eq!(stream.peer_addr().unwrap(), open);
    }

    #[tokio::test]
    async fn every_failure_is_named() {
        let guards = [closed_port(), closed_port()];
        let [a, b] = guards.each_ref().map(|socket| socket.local_addr().unwrap());
        let error = connect_any(&[a, b]).await.unwrap_err();
        assert!(error.contains(&a.to_string()), "{error}");
        assert!(error.contains(&b.to_string()), "{error}");
        assert_eq!(
            connect_any(&[]).await.unwrap_err(),
            "the host resolves to no address"
        );
    }

    #[tokio::test]
    async fn localhost_reaches_a_server_on_127_0_0_1_only() {
        // Whatever order `localhost` resolves in (`::1` first on macOS),
        // a listener on 127.0.0.1 only is reached.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let addresses: Vec<SocketAddr> = tokio::net::lookup_host(("localhost", port))
            .await
            .unwrap()
            .collect();
        let stream = connect_any(&addresses).await.unwrap();
        assert_eq!(stream.peer_addr().unwrap().ip().to_string(), "127.0.0.1");
    }
}
