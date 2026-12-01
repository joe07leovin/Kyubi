//! A TCP proxy that records every OPC UA request on the wire (ADR 0008,
//! "Testing").
//!
//! It forwards bytes unchanged both ways. On the way to the server it also
//! splits the stream into OPC UA Binary chunks and records, for each
//! message, the service its body starts with: the binary encoding id of
//! `ReadRequest`, `WriteRequest`, `CallRequest`, ... Bodies are plain with
//! security mode `None` (and `Sign`). With encryption they are not: a
//! proxy started with [`RecordingProxy::start`] records such chunks as
//! [`Request::Undecodable`] or an unknown type, and one started with
//! [`RecordingProxy::start_decrypting`] decrypts them first (see
//! [`ChannelKeys`]).
//!
//! Chunk layout (OPC UA Part 6, 6.7): an 8-byte header (`HEL`/`OPN`/`MSG`/
//! `CLO`, chunk type `F`/`C`/`A`, size u32 LE), the secure channel id, then
//! for `OPN` the asymmetric security header (policy URI, sender certificate,
//! receiver thumbprint) and for `MSG`/`CLO` the token id; then the sequence
//! number and request id; then, in the first chunk of a message, the body,
//! which starts with the type's encoding NodeId.

use std::fmt;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use opcua::core::comms::secure_channel::{Role, SecureChannel};
use opcua::crypto::{CertificateStore, PrivateKey, SecurityPolicy, X509};
use opcua::sync::RwLock;
use opcua::types::{
    BinaryDecodable, ContextOwned, MessageSecurityMode, ObjectId, OpenSecureChannelRequest,
    OpenSecureChannelResponse,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;

/// One request a client sent, as seen on the wire.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    /// `HEL`: the transport handshake, before any service.
    Hello,
    /// A service request, by its type name without `_Encoding_DefaultBinary`,
    /// such as `ReadRequest`.
    Service(String),
    /// A body that starts with a type id this proxy does not know.
    UnknownType(u32),
    /// A chunk that could not be decoded: encrypted, or malformed.
    Undecodable(String),
}

/// One value the server sent in a `PublishResponse`, as seen on the wire
/// (plain channels only).
#[derive(Debug, Clone)]
pub struct WireValue {
    /// When the proxy forwarded it to the client, Unix milliseconds.
    pub received_ms: i64,
    /// The monitored item's client handle.
    pub client_handle: u32,
    /// The value, if the server sent one.
    pub value: Option<opcua::types::Variant>,
    /// The server's source timestamp, Unix milliseconds.
    pub source_ms: Option<i64>,
    /// The value's status.
    pub status: opcua::types::StatusCode,
}

impl WireValue {
    /// The value as a `u32`, for counters such as `StepUp`.
    pub fn as_u32(&self) -> Option<u32> {
        match self.value {
            Some(opcua::types::Variant::UInt32(v)) => Some(v),
            _ => None,
        }
    }
}

/// A value whose status the proxy rewrote on its way to the client.
#[derive(Debug, Clone)]
pub struct Rewritten {
    /// The monitored item's client handle.
    pub client_handle: u32,
    /// The value as the server sent it, as a `u32` if it was one.
    pub original: Option<u32>,
    /// The server's source timestamp, Unix milliseconds.
    pub source_ms: Option<i64>,
    /// The status the client got instead.
    pub status: u32,
    /// The value was removed too: the client got none.
    pub nulled: bool,
}

/// The statuses the rewriter picks from, and whether it removes the value:
/// Bad, Bad with no value, Uncertain, and Good with the overflow bit under
/// each InfoType (01 DataValue, 00, and the reserved 10 and 11).
pub fn status_rewrites() -> [(u32, bool); 7] {
    use opcua::types::StatusCode;
    [
        (StatusCode::BadCommunicationError.bits(), false),
        (StatusCode::BadSensorFailure.bits(), true),
        (StatusCode::UncertainLastUsableValue.bits(), false),
        (0x0000_0480, false),
        (0x0000_0080, false),
        (0x0000_0880, false),
        (0x0000_0C80, false),
    ]
}

/// Rewrites statuses in plain `PublishResponse`s, at random.
struct Rewriter {
    rng: rand::rngs::StdRng,
    probability: f64,
}

impl fmt::Display for Request {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Hello => f.write_str("Hello"),
            Self::Service(name) => f.write_str(name),
            Self::UnknownType(id) => write!(f, "unknown type id {id}"),
            Self::Undecodable(why) => write!(f, "undecodable chunk: {why}"),
        }
    }
}

/// What lets a proxy read a secured channel. The server's key pair
/// decrypts what the client sends; the client's decrypts the server's
/// `OpenSecureChannel` responses, whose nonces, with the client's, give the
/// channel's symmetric keys (Part 6, 6.7.5).
#[derive(Clone)]
pub struct ChannelKeys {
    /// The server's certificate.
    pub server_cert: X509,
    /// The server's private key.
    pub server_key: PrivateKey,
    /// The client's certificate store, holding its own certificate and key.
    pub client_pki: PathBuf,
}

/// One recorded request.
#[derive(Debug, Clone)]
struct Recorded {
    request: Request,
    /// What follows the type id in its first chunk.
    body: Vec<u8>,
    /// The security mode of the channel it was read from, known only to a
    /// decrypting proxy.
    mode: Option<MessageSecurityMode>,
    /// When the proxy read it, Unix milliseconds.
    at_ms: i64,
}

type Log = Arc<Mutex<Vec<Recorded>>>;

/// A running proxy. Stops accepting when dropped; open connections end with
/// either side.
pub struct RecordingProxy {
    addr: SocketAddr,
    log: Log,
    links: Arc<Links>,
    accept: JoinHandle<()>,
}

/// The open connections, each with its switch to go dark; whether new ones
/// are refused (a network cut) or swallowed (a black hole).
#[derive(Default)]
struct Links {
    relays: Mutex<Vec<(JoinHandle<()>, Arc<AtomicBool>)>>,
    refusing: AtomicBool,
    black_hole: AtomicBool,
    /// Requests a dark connection read and dropped (plain channels only).
    swallowed: Mutex<Vec<Request>>,
    /// Values in the server's `PublishResponse`s that were forwarded
    /// (plain channels only).
    wire_values: Mutex<Vec<WireValue>>,
    /// Server messages in more than one chunk, whose values are not read.
    multi_chunk_responses: std::sync::atomic::AtomicUsize,
    /// How long what the server sends is held before the client gets it,
    /// in milliseconds.
    response_delay_ms: std::sync::atomic::AtomicU64,
    /// When anything was written to a client, Unix milliseconds.
    client_writes: Mutex<Vec<i64>>,
    /// Rewrites statuses in what the server publishes, when set.
    rewriter: Mutex<Option<Rewriter>>,
    /// Every value rewritten so far, in order.
    rewritten: Mutex<Vec<Rewritten>>,
}

impl Links {
    fn response_delay(&self) -> std::time::Duration {
        std::time::Duration::from_millis(self.response_delay_ms.load(Ordering::SeqCst))
    }
}

impl RecordingProxy {
    /// Listens on a free loopback port and forwards to `upstream`.
    pub async fn start(upstream: SocketAddr) -> std::io::Result<Self> {
        Self::listen(upstream, None).await
    }

    /// Like [`start`](Self::start), and decrypts secured channels with
    /// `keys` before recording their requests. Requests it cannot decrypt
    /// are recorded as [`Request::Undecodable`].
    pub async fn start_decrypting(
        upstream: SocketAddr,
        keys: ChannelKeys,
    ) -> std::io::Result<Self> {
        Self::listen(upstream, Some(keys)).await
    }

    async fn listen(upstream: SocketAddr, keys: Option<ChannelKeys>) -> std::io::Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;
        let log = Arc::new(Mutex::new(Vec::new()));
        let links = Arc::new(Links::default());
        let accept = tokio::spawn(accept_loop(
            listener,
            upstream,
            log.clone(),
            links.clone(),
            keys,
        ));
        Ok(Self {
            addr,
            log,
            links,
            accept,
        })
    }

    /// Cuts the network: closes every open connection, both ways, and
    /// closes new ones as soon as they are accepted, until
    /// [`restore`](Self::restore).
    pub fn cut(&self) {
        self.links.refusing.store(true, Ordering::SeqCst);
        if let Ok(mut relays) = self.links.relays.lock() {
            for (relay, _) in relays.drain(..) {
                relay.abort();
            }
        }
    }

    /// Drops packets silently, as a network that fails without a reset
    /// does: open connections stay open and forward nothing from now on,
    /// either way, and new ones are accepted and forward nothing, ever.
    /// After [`restore`](Self::restore) only new connections go through:
    /// the client must notice the dead ones itself.
    pub fn black_hole(&self) {
        self.links.black_hole.store(true, Ordering::SeqCst);
        if let Ok(relays) = self.links.relays.lock() {
            for (_, dark) in relays.iter() {
                dark.store(true, Ordering::SeqCst);
            }
        }
    }

    /// Ends a [`cut`](Self::cut) or a [`black_hole`](Self::black_hole): new
    /// connections go through again.
    pub fn restore(&self) {
        self.links.refusing.store(false, Ordering::SeqCst);
        self.links.black_hole.store(false, Ordering::SeqCst);
    }

    /// The endpoint URL to configure: the proxy, not the server.
    pub fn url(&self) -> String {
        format!("opc.tcp://{}", self.addr)
    }

    /// The same endpoint, named `localhost`: the proxy listens on
    /// 127.0.0.1 only, so this reaches it only if every address `localhost`
    /// resolves to is tried (`::1` comes first on macOS).
    pub fn localhost_url(&self) -> String {
        format!("opc.tcp://localhost:{}", self.addr.port())
    }

    /// Requests that open connections sent while dark, which never reached
    /// the server. Plain channels only; a connection accepted into a black
    /// hole is not read.
    pub fn swallowed(&self) -> Vec<Request> {
        self.links
            .swallowed
            .lock()
            .map(|s| s.clone())
            .unwrap_or_default()
    }

    /// Holds everything the server sends for `delay` before the client gets
    /// it, on every connection, open or new: a slow server or network.
    /// Bytes already read keep the delay they were read with; zero ends it.
    pub fn set_response_delay(&self, delay: std::time::Duration) {
        let ms = u64::try_from(delay.as_millis()).unwrap_or(u64::MAX);
        self.links.response_delay_ms.store(ms, Ordering::SeqCst);
    }

    /// From now on, rewrites the status of each value the server publishes
    /// with `probability`, to one of [`status_rewrites`], drawn from `seed`
    /// (plain channels, single-chunk responses). A bad server, or a PLC
    /// behind it with failing sensors.
    pub fn rewrite_statuses(&self, seed: u64, probability: f64) {
        use rand::SeedableRng;
        if let Ok(mut rewriter) = self.links.rewriter.lock() {
            *rewriter = Some(Rewriter {
                rng: rand::rngs::StdRng::seed_from_u64(seed),
                probability,
            });
        }
    }

    /// Every value whose status was rewritten so far, in order.
    pub fn rewritten(&self) -> Vec<Rewritten> {
        self.links
            .rewritten
            .lock()
            .map(|r| r.clone())
            .unwrap_or_default()
    }

    /// When a service response (`MSG` chunk: a publish, a keep-alive) was
    /// written to a client, on any connection, Unix milliseconds, in
    /// order: the longest pause between two is the longest the client
    /// heard nothing it counts as a sign of life. Hello acknowledgements
    /// and secure channel renewals are not counted: the client does not
    /// count them either.
    pub fn client_writes(&self) -> Vec<i64> {
        let mut writes = self
            .links
            .client_writes
            .lock()
            .map(|w| w.clone())
            .unwrap_or_default();
        writes.sort_unstable();
        writes
    }

    /// Every request recorded so far with when the proxy read it, Unix
    /// milliseconds.
    pub fn requests_timed(&self) -> Vec<(i64, Request)> {
        self.recorded()
            .into_iter()
            .map(|r| (r.at_ms, r.request))
            .collect()
    }

    /// Every value the server published that the proxy forwarded to the
    /// client, in order (plain channels only).
    pub fn wire_values(&self) -> Vec<WireValue> {
        self.links
            .wire_values
            .lock()
            .map(|v| v.clone())
            .unwrap_or_default()
    }

    /// Server messages in more than one chunk: their values are not in
    /// [`wire_values`](Self::wire_values).
    pub fn multi_chunk_responses(&self) -> usize {
        self.links.multi_chunk_responses.load(Ordering::SeqCst)
    }

    /// Every request recorded so far, in the order each connection sent
    /// them.
    pub fn requests(&self) -> Vec<Request> {
        self.recorded().into_iter().map(|r| r.request).collect()
    }

    /// Every request recorded so far with its body: the bytes after the
    /// type id in its first chunk, to decode with the library's types.
    /// Complete for requests that fit one chunk.
    pub fn bodies(&self) -> Vec<(Request, Vec<u8>)> {
        self.recorded()
            .into_iter()
            .map(|r| (r.request, r.body))
            .collect()
    }

    /// Every request recorded so far with the security mode of the channel
    /// it came on: an `OpenSecureChannel` with the mode it asks for. Known
    /// only to a decrypting proxy; `None` otherwise, and for `Hello`.
    pub fn modes(&self) -> Vec<(Request, Option<MessageSecurityMode>)> {
        self.recorded()
            .into_iter()
            .map(|r| (r.request, r.mode))
            .collect()
    }

    fn recorded(&self) -> Vec<Recorded> {
        self.log.lock().map(|log| log.clone()).unwrap_or_default()
    }
}

impl Drop for RecordingProxy {
    fn drop(&mut self) {
        self.accept.abort();
    }
}

async fn accept_loop(
    listener: TcpListener,
    upstream: SocketAddr,
    log: Log,
    links: Arc<Links>,
    keys: Option<ChannelKeys>,
) {
    while let Ok((client, _)) = listener.accept().await {
        if links.refusing.load(Ordering::SeqCst) {
            drop(client);
            continue;
        }
        let dark = Arc::new(AtomicBool::new(links.black_hole.load(Ordering::SeqCst)));
        let relay = tokio::spawn(relay(
            client,
            upstream,
            log.clone(),
            links.clone(),
            keys.clone(),
            dark.clone(),
        ));
        if let Ok(mut relays) = links.relays.lock() {
            relays.retain(|(r, _)| !r.is_finished());
            relays.push((relay, dark));
        }
    }
}

/// Forwards one connection both ways, recording the client's requests.
/// Once `dark`, it forwards nothing more, records what the client sends
/// only as swallowed, and keeps both ends open until one of them closes.
async fn relay(
    client: TcpStream,
    upstream: SocketAddr,
    log: Log,
    links: Arc<Links>,
    keys: Option<ChannelKeys>,
    dark: Arc<AtomicBool>,
) {
    if dark.load(Ordering::SeqCst) {
        // Accepted into a black hole: the server is never reached.
        swallow(client).await;
        return;
    }
    let Ok(server) = TcpStream::connect(upstream).await else {
        return;
    };
    // The proxy forwards each read as it comes. With Nagle's algorithm on,
    // a short write waits for the ACK of the previous one, which the peer
    // delays, so every request and response through the proxy would stall.
    let _ = client.set_nodelay(true);
    let _ = server.set_nodelay(true);
    let (mut client_read, mut client_write) = client.into_split();
    let (mut server_read, mut server_write) = server.into_split();
    // One channel per connection, read from both directions.
    let decryptor = match keys.map(Decryptor::new).transpose() {
        Ok(decryptor) => decryptor.map(|d| Arc::new(Mutex::new(d))),
        Err(why) => {
            record(&log, Request::Undecodable(why), Vec::new(), None);
            return;
        }
    };
    let to_server = {
        let decryptor = decryptor.clone();
        let log = log.clone();
        let dark = dark.clone();
        let links = links.clone();
        async move {
            let mut chunks = Chunks::default();
            let mut decoder = Decoder::default();
            let mut buf = vec![0u8; 64 * 1024];
            loop {
                let n = match client_read.read(&mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => n,
                };
                if dark.load(Ordering::SeqCst) {
                    if decryptor.is_none() {
                        for chunk in chunks.push(&buf[..n]).into_iter().flatten() {
                            if let Some((request, _)) = decoder.decode(&chunk)
                                && let Ok(mut swallowed) = links.swallowed.lock()
                            {
                                swallowed.push(request);
                            }
                        }
                    }
                    continue;
                }
                // Plain: forward first, so recording never delays the
                // client. Decrypting: read first, so the client's nonce is
                // known before the server can answer it.
                let forward_first = decryptor.is_none();
                if forward_first && server_write.write_all(&buf[..n]).await.is_err() {
                    break;
                }
                for chunk in chunks.push(&buf[..n]) {
                    let seen = chunk.and_then(|chunk| match &decryptor {
                        Some(d) => lock(d).client_chunk(&chunk).map(|(c, m)| (c, Some(m))),
                        None => Ok((chunk, None)),
                    });
                    match seen {
                        Ok((chunk, mode)) => {
                            if let Some((request, body)) = decoder.decode(&chunk) {
                                record(&log, request, body, mode);
                            }
                        }
                        Err(why) => record(&log, Request::Undecodable(why), Vec::new(), None),
                    }
                }
                if !forward_first && server_write.write_all(&buf[..n]).await.is_err() {
                    break;
                }
            }
            hand_on_close(server_write, &dark).await
        }
    };
    // What the server sends goes to the client after the response delay
    // set when it was read: a constant latency, not a throttle.
    let (forward, mut forwarding) =
        tokio::sync::mpsc::channel::<(tokio::time::Instant, Vec<u8>, Vec<WireValue>, bool)>(1024);
    let read_server = {
        let dark = dark.clone();
        let links = links.clone();
        async move {
            // The server's OpenSecureChannel responses are read before they
            // are forwarded: the client's next chunks need the keys they give.
            let mut chunks = Chunks::default();
            // A plain stream that could not be cut into chunks is passed
            // on as it comes from then on.
            let mut raw = false;
            let mut buf = vec![0u8; 64 * 1024];
            loop {
                let n = match server_read.read(&mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => n,
                };
                if dark.load(Ordering::SeqCst) {
                    continue;
                }
                let mut values = Vec::new();
                let mut bytes = Vec::new();
                if let Some(decryptor) = &decryptor {
                    for chunk in chunks.push(&buf[..n]) {
                        if let Err(why) = chunk.and_then(|c| lock(decryptor).server_chunk(&c)) {
                            let why = format!("the server's response: {why}");
                            record(&log, Request::Undecodable(why), Vec::new(), None);
                        }
                    }
                    bytes.extend_from_slice(&buf[..n]);
                } else if raw {
                    bytes.extend_from_slice(&buf[..n]);
                } else {
                    // Plain: whole chunks, each perhaps rewritten, with the
                    // values in each publish.
                    for chunk in chunks.push(&buf[..n]) {
                        match chunk {
                            Ok(chunk) => {
                                let chunk = rewrite_chunk(&links, chunk);
                                values.extend(published_values(&links, &chunk));
                                bytes.extend(chunk);
                            }
                            Err(_) => {
                                raw = true;
                                bytes.extend_from_slice(&buf[..n]);
                                break;
                            }
                        }
                    }
                    if bytes.is_empty() {
                        // Only part of a chunk so far.
                        continue;
                    }
                }
                let n = bytes.len();
                // What the client counts as the session being alive is a
                // service response (a publish, a keep-alive). A Hello
                // acknowledgement or a secure channel renewal is not one.
                let life = bytes.starts_with(b"MSG");
                let delay = links.response_delay();
                let due = tokio::time::Instant::now() + delay;
                tracing::debug!(target: "kyubi_test_proxy", bytes = n, ?delay, "read from the server");
                if forward.send((due, bytes, values, life)).await.is_err() {
                    break;
                }
            }
        }
    };
    let write_client = async move {
        while let Some((due, bytes, values, life)) = forwarding.recv().await {
            tokio::time::sleep_until(due).await;
            if dark.load(Ordering::SeqCst) {
                continue;
            }
            if client_write.write_all(&bytes).await.is_err() {
                tracing::debug!(target: "kyubi_test_proxy", "the client is gone");
                break;
            }
            tracing::debug!(target: "kyubi_test_proxy", bytes = bytes.len(), late = ?due.elapsed(), "written to the client");
            if life && let Ok(mut writes) = links.client_writes.lock() {
                writes.push(now_ms());
            }
            // Forwarded: these values reached the client's socket.
            if !values.is_empty()
                && let Ok(mut wire) = links.wire_values.lock()
            {
                let now = now_ms();
                wire.extend(values.into_iter().map(|v| WireValue {
                    received_ms: now,
                    ..v
                }));
            }
        }
        hand_on_close(client_write, &dark).await
    };
    // Both write halves live until both directions have ended: dropping
    // one would close it.
    let _halves = tokio::join!(to_server, read_server, write_client);
}

/// The wall clock in Unix milliseconds.
fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or_default()
}

/// Passes a close on to the other side, unless the connection is dark:
/// then the other side hears nothing, and the half is kept open (dropping
/// it would close it) until the caller drops it.
async fn hand_on_close(
    mut half: tokio::net::tcp::OwnedWriteHalf,
    dark: &AtomicBool,
) -> Option<tokio::net::tcp::OwnedWriteHalf> {
    if dark.load(Ordering::SeqCst) {
        return Some(half);
    }
    let _ = half.shutdown().await;
    None
}

/// Reads and drops everything `client` sends until it closes.
async fn swallow(mut client: TcpStream) {
    let mut buf = vec![0u8; 64 * 1024];
    while let Ok(n) = client.read(&mut buf).await {
        if n == 0 {
            break;
        }
    }
}

/// A plain server chunk with the statuses in it rewritten, if it is a
/// whole `PublishResponse` and a rewriter is set; otherwise as it came.
fn rewrite_chunk(links: &Links, chunk: Vec<u8>) -> Vec<u8> {
    use opcua::types::{
        BinaryEncodable, DataChangeNotification, ExtensionObject, PublishResponse, StatusCode,
    };
    use rand::RngExt;
    let Ok(mut rewriter) = links.rewriter.lock() else {
        return chunk;
    };
    let Some(rewriter) = rewriter.as_mut() else {
        return chunk;
    };
    if chunk.len() < HEADER_LEN || &chunk[..3] != b"MSG" || chunk[3] != b'F' {
        return chunk;
    }
    let Ok((id, body)) = first_chunk(&chunk) else {
        return chunk;
    };
    if id != ObjectId::PublishResponse_Encoding_DefaultBinary as u32 {
        return chunk;
    }
    let body_at = chunk.len() - body.len();
    let context = ContextOwned::default();
    let Ok(mut response) = PublishResponse::decode(&mut &body[..], &context.context()) else {
        return chunk;
    };
    let Some(data) = response.notification_message.notification_data.take() else {
        return chunk;
    };
    let choices = status_rewrites();
    let mut rewritten = Vec::new();
    let mut out = Vec::with_capacity(data.len());
    for object in data {
        if object.inner_as::<DataChangeNotification>().is_none() {
            out.push(object);
            continue;
        }
        let Some(mut change) = object.into_inner_as::<DataChangeNotification>() else {
            continue;
        };
        for item in change.monitored_items.iter_mut().flatten() {
            if !rewriter.rng.random_bool(rewriter.probability) {
                continue;
            }
            let (status, nulled) = choices[rewriter.rng.random_range(0..choices.len())];
            rewritten.push(Rewritten {
                client_handle: item.client_handle,
                original: match item.value.value {
                    Some(opcua::types::Variant::UInt32(v)) => Some(v),
                    _ => None,
                },
                source_ms: item
                    .value
                    .source_timestamp
                    .map(|t| t.as_chrono().timestamp_millis()),
                status,
                nulled,
            });
            item.value.status = Some(StatusCode::from(status));
            if nulled {
                item.value.value = None;
            }
        }
        out.push(ExtensionObject::from_message(*change));
    }
    response.notification_message.notification_data = Some(out);
    let mut new_body = Vec::new();
    if response.encode(&mut new_body, &context.context()).is_err() {
        return chunk;
    }
    let mut new_chunk = chunk[..body_at].to_vec();
    new_chunk.extend_from_slice(&new_body);
    let Ok(size) = u32::try_from(new_chunk.len()) else {
        return chunk;
    };
    new_chunk[4..8].copy_from_slice(&size.to_le_bytes());
    if let Ok(mut all) = links.rewritten.lock() {
        all.extend(rewritten);
    }
    new_chunk
}

/// The values in a plain server chunk that is a whole `PublishResponse`,
/// stamped when they are forwarded. A message in several chunks is only
/// counted.
fn published_values(links: &Links, chunk: &[u8]) -> Vec<WireValue> {
    use opcua::types::{DataChangeNotification, PublishResponse};
    let mut values = Vec::new();
    if &chunk[..3] != b"MSG" {
        return values;
    }
    if chunk[3] != b'F' {
        if chunk[3] == b'C' {
            links.multi_chunk_responses.fetch_add(1, Ordering::SeqCst);
        }
        return values;
    }
    let Ok((id, body)) = first_chunk(chunk) else {
        return values;
    };
    if id != ObjectId::PublishResponse_Encoding_DefaultBinary as u32 {
        return values;
    }
    let received_ms = 0;
    let context = ContextOwned::default();
    let Ok(response) = PublishResponse::decode(&mut &body[..], &context.context()) else {
        return values;
    };
    for data in response
        .notification_message
        .notification_data
        .iter()
        .flatten()
    {
        let Some(change) = data.inner_as::<DataChangeNotification>() else {
            continue;
        };
        for item in change.monitored_items.iter().flatten() {
            values.push(WireValue {
                received_ms,
                client_handle: item.client_handle,
                value: item.value.value.clone(),
                source_ms: item
                    .value
                    .source_timestamp
                    .map(|t| t.as_chrono().timestamp_millis()),
                status: item.value.status.unwrap_or_default(),
            });
        }
    }
    values
}

fn record(log: &Log, request: Request, body: Vec<u8>, mode: Option<MessageSecurityMode>) {
    if let Ok(mut log) = log.lock() {
        log.push(Recorded {
            request,
            body,
            mode,
            at_ms: now_ms(),
        });
    }
}

fn lock(decryptor: &Mutex<Decryptor>) -> std::sync::MutexGuard<'_, Decryptor> {
    decryptor
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Splits a byte stream into chunks.
#[derive(Default)]
struct Chunks {
    pending: Vec<u8>,
}

const HEADER_LEN: usize = 8;

impl Chunks {
    /// Adds bytes; returns each chunk now complete, or an error for a
    /// malformed one (after which the rest of the stream is not read).
    fn push(&mut self, bytes: &[u8]) -> Vec<Result<Vec<u8>, String>> {
        self.pending.extend_from_slice(bytes);
        let mut complete = Vec::new();
        while self.pending.len() >= HEADER_LEN {
            let size = u32::from_le_bytes([
                self.pending[4],
                self.pending[5],
                self.pending[6],
                self.pending[7],
            ]) as usize;
            if size < HEADER_LEN {
                complete.push(Err(format!("chunk size {size}")));
                self.pending.clear();
                break;
            }
            if self.pending.len() < size {
                break;
            }
            complete.push(Ok(self.pending.drain(..size).collect()));
        }
        complete
    }
}

/// Reads each message's type from a client's plain chunks.
#[derive(Default)]
struct Decoder {
    /// The previous chunk was an intermediate one (`C`): the next chunk
    /// continues its message and carries no type id.
    continuing: bool,
}

impl Decoder {
    /// A request, with its body, for a chunk that starts a message.
    fn decode(&mut self, chunk: &[u8]) -> Option<(Request, Vec<u8>)> {
        let kind = &chunk[..3];
        let chunk_type = chunk[3];
        if kind == b"HEL" {
            return Some((Request::Hello, Vec::new()));
        }
        let starts_message = !self.continuing;
        self.continuing = chunk_type == b'C';
        if chunk_type == b'A' || !starts_message {
            return None;
        }
        Some(match first_chunk(chunk) {
            Ok((id, body)) => (
                match ObjectId::try_from(id) {
                    Ok(object) => {
                        let name = format!("{object:?}");
                        match name.strip_suffix("_Encoding_DefaultBinary") {
                            Some(service) => Request::Service(service.to_owned()),
                            None => Request::UnknownType(id),
                        }
                    }
                    Err(_) => Request::UnknownType(id),
                },
                body.to_vec(),
            ),
            Err(why) => (Request::Undecodable(why), Vec::new()),
        })
    }
}

/// The type id of a plain chunk that starts a message, and its body after
/// that id.
fn first_chunk(chunk: &[u8]) -> Result<(u32, &[u8]), String> {
    let mut body = Reader {
        bytes: chunk,
        at: HEADER_LEN,
    };
    body.u32()?; // secure channel id
    match &chunk[..3] {
        b"OPN" => {
            body.byte_string()?; // security policy URI
            body.byte_string()?; // sender certificate
            body.byte_string()?; // receiver thumbprint
        }
        b"MSG" | b"CLO" => {
            body.u32()?; // token id
        }
        other => return Err(format!("message type {:?}", String::from_utf8_lossy(other))),
    }
    body.u32()?; // sequence number
    body.u32()?; // request id
    let id = body.type_id()?;
    Ok((id, &chunk[body.at..]))
}

/// One connection's secure channel, from both ends, to decrypt what each
/// side sends. Messages under policy `None` pass through unchanged.
struct Decryptor {
    /// The server's end: decrypts the client's chunks.
    server_end: SecureChannel,
    /// The client's end: decrypts the server's `OpenSecureChannel`
    /// responses.
    client_end: SecureChannel,
    /// The client's nonce and requested mode, from its latest
    /// `OpenSecureChannel` request, until the server answers it.
    opening: Option<(Vec<u8>, MessageSecurityMode)>,
    /// The channel's mode once it is open.
    mode: MessageSecurityMode,
    context: ContextOwned,
}

impl Decryptor {
    fn new(keys: ChannelKeys) -> Result<Self, String> {
        // The client's store gives the client's end its own certificate and
        // key; the server's end gets the server's.
        let store = CertificateStore::new(&keys.client_pki);
        store
            .read_own_cert()
            .and(store.read_own_pkey())
            .map_err(|e| format!("the client's key pair: {e}"))?;
        let store = Arc::new(RwLock::new(store));
        let channel = |role| SecureChannel::new(store.clone(), role, Default::default());
        let mut server_end = channel(Role::Server);
        server_end.set_cert(Some(keys.server_cert));
        server_end.set_private_key(Some(keys.server_key));
        Ok(Self {
            server_end,
            client_end: channel(Role::Client),
            opening: None,
            mode: MessageSecurityMode::None,
            context: ContextOwned::default(),
        })
    }

    /// Decrypts a chunk the client sent; returns it plain, with the mode
    /// of its channel (for an `OpenSecureChannel`, the mode it asks for).
    fn client_chunk(&mut self, chunk: &[u8]) -> Result<(Vec<u8>, MessageSecurityMode), String> {
        if &chunk[..3] == b"HEL" {
            return Ok((chunk.to_vec(), self.mode));
        }
        let plain = self
            .server_end
            .verify_and_remove_security_server(bytes::Bytes::copy_from_slice(chunk))
            .map_err(|e| format!("decrypting the client's chunk: {e}"))?
            .data
            .to_vec();
        if &plain[..3] != b"OPN" {
            return Ok((plain, self.mode));
        }
        let (_, body) = first_chunk(&plain)?;
        let open = OpenSecureChannelRequest::decode(&mut &body[..], &self.context.context())
            .map_err(|e| format!("an OpenSecureChannel request: {e}"))?;
        let nonce = open.client_nonce.value.clone().unwrap_or_default();
        self.opening = Some((nonce, open.security_mode));
        Ok((plain, open.security_mode))
    }

    /// Reads a chunk the server sent: from an `OpenSecureChannel` response,
    /// the token and nonce that, with the request's, give the keys for the
    /// client's next chunks. Other chunks are left alone.
    fn server_chunk(&mut self, chunk: &[u8]) -> Result<(), String> {
        if &chunk[..3] != b"OPN" {
            return Ok(());
        }
        let plain = self
            .client_end
            .verify_and_remove_security(bytes::Bytes::copy_from_slice(chunk))
            .map_err(|e| format!("decrypting an OpenSecureChannel response: {e}"))?
            .data;
        let (id, body) = first_chunk(&plain)?;
        if id != ObjectId::OpenSecureChannelResponse_Encoding_DefaultBinary as u32 {
            return Err(format!("an OpenSecureChannel response of type {id}"));
        }
        let response = OpenSecureChannelResponse::decode(&mut &body[..], &self.context.context())
            .map_err(|e| format!("an OpenSecureChannel response: {e}"))?;
        let (client_nonce, mode) = self
            .opening
            .take()
            .ok_or("an OpenSecureChannel response without a request")?;
        self.mode = mode;
        let channel = &mut self.server_end;
        channel.set_security_mode(mode);
        channel.set_security_token(response.security_token);
        if channel.security_policy() != SecurityPolicy::None {
            channel.set_remote_nonce(&client_nonce);
            channel.set_local_nonce(response.server_nonce.as_ref());
            channel.derive_keys();
        }
        Ok(())
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn take(&mut self, n: usize) -> Result<&[u8], String> {
        let end = self.at.checked_add(n).filter(|&e| e <= self.bytes.len());
        let end = end.ok_or_else(|| format!("{n} bytes needed at offset {}", self.at))?;
        let taken = &self.bytes[self.at..end];
        self.at = end;
        Ok(taken)
    }

    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }

    fn u16(&mut self) -> Result<u16, String> {
        let b = self.take(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    fn u32(&mut self) -> Result<u32, String> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    /// A String or ByteString: i32 length, -1 for null.
    fn byte_string(&mut self) -> Result<(), String> {
        let len = self.u32()? as i32;
        if len > 0 {
            self.take(len as usize)?;
        }
        Ok(())
    }

    /// The body's type: a NodeId in namespace 0, in the two-byte,
    /// four-byte or numeric form.
    fn type_id(&mut self) -> Result<u32, String> {
        let (namespace, id) = match self.u8()? {
            0x00 => (0, u32::from(self.u8()?)),
            0x01 => (u16::from(self.u8()?), u32::from(self.u16()?)),
            0x02 => (self.u16()?, self.u32()?),
            other => return Err(format!("type id encoding byte {other:#04x}")),
        };
        if namespace != 0 {
            return Err(format!("type id in namespace {namespace}"));
        }
        Ok(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A `MSG` chunk with a four-byte NodeId type id and `body_len` bytes of
    /// body after it.
    fn msg(chunk_type: u8, type_id: Option<u16>, body_len: usize) -> Vec<u8> {
        let mut rest = Vec::new();
        rest.extend_from_slice(&7u32.to_le_bytes()); // channel
        rest.extend_from_slice(&1u32.to_le_bytes()); // token
        rest.extend_from_slice(&42u32.to_le_bytes()); // sequence
        rest.extend_from_slice(&3u32.to_le_bytes()); // request
        if let Some(id) = type_id {
            rest.extend_from_slice(&[0x01, 0x00]);
            rest.extend_from_slice(&id.to_le_bytes());
        }
        rest.resize(rest.len() + body_len, 0xAB);
        let mut chunk = b"MSG".to_vec();
        chunk.push(chunk_type);
        chunk.extend_from_slice(&((HEADER_LEN + rest.len()) as u32).to_le_bytes());
        chunk.extend_from_slice(&rest);
        chunk
    }

    fn decode_all(
        chunks: &mut Chunks,
        decoder: &mut Decoder,
        bytes: &[u8],
    ) -> Vec<(Request, Vec<u8>)> {
        chunks
            .push(bytes)
            .into_iter()
            .filter_map(|chunk| match chunk {
                Ok(chunk) => decoder.decode(&chunk),
                Err(why) => Some((Request::Undecodable(why), Vec::new())),
            })
            .collect()
    }

    #[test]
    fn decodes_requests_split_anywhere_and_skips_continuation_chunks() {
        let mut stream = msg(b'F', Some(631), 10); // ReadRequest
        stream.extend(msg(b'C', Some(673), 5)); // WriteRequest, first chunk
        stream.extend(msg(b'C', None, 20)); // its continuation
        stream.extend(msg(b'F', None, 3)); // its final chunk
        stream.extend(msg(b'F', Some(527), 0)); // BrowseRequest
        let (mut chunks, mut decoder) = (Chunks::default(), Decoder::default());
        let mut seen = Vec::new();
        for piece in stream.chunks(5) {
            seen.extend(decode_all(&mut chunks, &mut decoder, piece));
        }
        let names: Vec<String> = seen.iter().map(|(r, _)| r.to_string()).collect();
        assert_eq!(names, ["ReadRequest", "WriteRequest", "BrowseRequest"]);
        assert_eq!(seen[0].1, [0xAB; 10]);
    }

    #[test]
    fn an_unknown_type_id_is_recorded_not_dropped() {
        let (mut chunks, mut decoder) = (Chunks::default(), Decoder::default());
        assert_eq!(
            decode_all(&mut chunks, &mut decoder, &msg(b'F', Some(65_000), 0)),
            [(Request::UnknownType(65_000), Vec::new())]
        );
    }
}
