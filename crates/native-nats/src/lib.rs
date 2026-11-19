//! NATS JetStream destination: each sealed envelope is one JetStream publish, and a
//! batch counts as sent only after the stream's own acknowledgement for every message.
//! The NATS client protocol subset (INFO, CONNECT, PING/PONG, SUB, HPUB, MSG/HMSG) is
//! written here; the loopback simulator speaks the same subset.
use async_trait::async_trait;
use kyubi_core::{
    Envelope, LogId, Record, SeqId, adapter::*, adapter_sink::*, adapter_versions::*,
    connection_setup::*, credentials::CredentialValues,
};
use kyubi_sink_process::{Error, server::Backend};
use std::{collections::BTreeMap, path::PathBuf, sync::Arc, sync::atomic::AtomicBool};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader, BufWriter},
    net::{
        TcpListener, TcpStream,
        tcp::{OwnedReadHalf, OwnedWriteHalf},
    },
    time::{Duration, Instant, timeout, timeout_at},
};

mod simulator;
pub mod wire;
pub use simulator::simulate;

/// Package-owned protocol bounds and simulator fixture values.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    /// Package-owned protocol namespace.
    pub namespace: String,
    /// Package/simulator worker threads.
    pub runtime_threads: std::num::NonZeroUsize,
    /// Longest accepted protocol control line.
    pub line_bytes: std::num::NonZeroUsize,
    /// Header budget per publish.
    pub header_bytes: std::num::NonZeroUsize,
    /// Largest accepted reply payload.
    pub reply_bytes: std::num::NonZeroUsize,
    /// Connect, INFO and first PONG deadline in milliseconds.
    pub timeout_ms: std::num::NonZeroU64,
    /// Version the simulator announces.
    pub fixture_version: String,
    /// Version the negative fixture announces; it must be refused.
    pub unsupported_version: String,
    /// Subject the simulated stream captures.
    pub simulator_subject: String,
    /// Name of the simulated stream.
    pub simulator_stream: String,
    /// Largest publish the simulator accepts (announced as max_payload).
    pub simulator_max_payload: std::num::NonZeroUsize,
}
/// Captured protocol bounds.
pub fn policy() -> Result<Policy, String> {
    toml::from_str(include_str!("../../../connectors/native-nats/policy.toml"))
        .map_err(|e| e.to_string())
}
/// Package-owned destination budgets.
pub fn delivery() -> Result<DeliveryPolicy, String> {
    toml::from_str(include_str!(
        "../../../connectors/native-nats/delivery.toml"
    ))
    .map_err(|e| e.to_string())
}
/// Far-side declarations and served representations.
pub fn compatibility() -> Result<Compatibility, String> {
    toml::from_str(include_str!(
        "../../../connectors/native-nats/versions.toml"
    ))
    .map_err(|e| e.to_string())
}
/// Setup descriptor; representation choices come from the compatibility data.
pub fn declaration() -> Result<SetupAdapter, String> {
    Ok(compatibility()?.setup(
        toml::from_str(include_str!("../../../connectors/native-nats/setup.toml"))
            .map_err(|e| format!("{e}"))?,
    ))
}
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct CredentialMetadata {
    credentials: Vec<kyubi_core::credentials::CredentialDeclaration>,
}
fn credentials() -> Result<Vec<kyubi_core::credentials::CredentialDeclaration>, String> {
    toml::from_str::<CredentialMetadata>(include_str!(
        "../../../connectors/native-nats/credentials.toml"
    ))
    .map(|metadata| metadata.credentials)
    .map_err(|_| "Invalid credential declaration".into())
}
/// The standard inventory/manifest builder.
pub fn manifest(path: String, sha256: String, bytes: u64) -> Result<AdapterManifest, String> {
    kyubi_sink_process::package::manifest(
        kyubi_sink_process::package::NativeArtifact {
            file: PackageFile {
                path,
                sha256,
                bytes,
            },
            version: env!("CARGO_PKG_VERSION").into(),
        },
        declaration()?,
        delivery()?,
        toml::from_str(include_str!("../../../connectors/native-nats/rating.toml"))
            .map_err(|e| format!("{e}"))?,
        credentials()?,
        vec![policy()?.namespace],
        compatibility()?,
    )
}

fn value<'a>(settings: &'a SetupDraft, name: &str) -> &'a str {
    settings.values.get(name).map(String::as_str).unwrap_or("")
}
fn valid_endpoint(endpoint: &str) -> bool {
    let Some((host, port)) = endpoint.rsplit_once(':') else {
        return false;
    };
    !host.is_empty()
        && port.parse::<u16>().is_ok_and(|port| port > 0)
        && !endpoint
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '@' | '/' | '\\'))
}
fn valid_stream(stream: &str) -> bool {
    !stream
        .chars()
        .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '.' | '*' | '>' | '/' | '\\'))
}
/// Package-owned field rules on top of the declared setup form.
fn validate_settings(settings: &SetupDraft) -> Result<(), Error> {
    declaration()
        .map_err(Error::Detail)?
        .validate_draft_details(settings)
        .map_err(|e| Error::Detail(e.to_string()))?;
    compatibility()
        .map_err(Error::Detail)?
        .check_selection(settings)
        .map_err(|e| Error::Detail(e.to_string()))?;
    if !valid_endpoint(value(settings, "endpoint")) {
        return Err(Error::Detail(
            "Server must be host:port without credentials or a scheme".into(),
        ));
    }
    if !wire::valid_subject(value(settings, "subject")) {
        return Err(Error::Detail(
            "Subject must be dot-separated tokens without wildcards or spaces".into(),
        ));
    }
    if !valid_stream(value(settings, "stream")) {
        return Err(Error::Detail(
            "Expected stream must be a stream name without dots, wildcards or spaces".into(),
        ));
    }
    let set = |name: &str| !value(settings, name).is_empty();
    let consistent = match value(settings, "authentication") {
        "none" => !set("username") && !set("password") && !set("token"),
        "password" => set("username") && set("password") && !set("token"),
        "token" => set("token") && !set("username") && !set("password"),
        _ => false,
    };
    if !consistent {
        return Err(Error::Detail(
            "Authentication needs exactly its own references: password uses username and password, token uses token, none uses neither".into(),
        ));
    }
    Ok(())
}

/// Fields of the server's INFO announcement this client relies on.
#[derive(serde::Deserialize)]
struct Info {
    version: String,
    #[serde(default)]
    max_payload: u64,
    #[serde(default)]
    headers: bool,
    #[serde(default)]
    jetstream: bool,
    #[serde(default)]
    tls_required: bool,
}
/// JetStream publish acknowledgement (or API error) carried on the reply subject.
#[derive(serde::Deserialize)]
struct PubAck {
    #[serde(default)]
    stream: String,
    #[serde(default)]
    seq: u64,
    error: Option<ApiError>,
}
#[derive(serde::Deserialize)]
struct ApiError {
    #[serde(default)]
    code: u64,
    #[serde(default)]
    err_code: u64,
    #[serde(default)]
    description: String,
}
/// One frame received from the server.
enum Incoming {
    Ping,
    Pong,
    Fault(String),
    Message {
        subject: String,
        headers: Option<Vec<u8>>,
        payload: Vec<u8>,
    },
    Other,
}
/// Why a delivery stopped: a broken connection is dropped, a refusal keeps it.
enum Failure {
    Broken(String),
    Refused(String),
}

/// One NATS connection with its reply inbox.
struct Session {
    reader: BufReader<OwnedReadHalf>,
    writer: BufWriter<OwnedWriteHalf>,
    log: LogId,
    subject: String,
    stream: Option<String>,
    inbox: String,
    next_reply: u64,
    max_payload: usize,
    line_bytes: usize,
    header_bytes: usize,
    reply_bytes: usize,
}
impl Session {
    async fn incoming(&mut self) -> Result<Incoming, String> {
        let line = wire::read_line(&mut self.reader, self.line_bytes).await?;
        let mut words = line.split_ascii_whitespace();
        let operation = words.next().unwrap_or("").to_ascii_uppercase();
        let fields: Vec<&str> = words.collect();
        Ok(match operation.as_str() {
            "PING" => Incoming::Ping,
            "PONG" => Incoming::Pong,
            "+OK" | "INFO" => Incoming::Other,
            "-ERR" => Incoming::Fault(
                line.get(4..)
                    .unwrap_or("")
                    .trim()
                    .trim_matches('\'')
                    .to_owned(),
            ),
            "MSG" if matches!(fields.len(), 3 | 4) => {
                let bytes = wire::size(fields.last().copied(), self.reply_bytes)?;
                Incoming::Message {
                    subject: fields[0].to_owned(),
                    headers: None,
                    payload: wire::read_body(&mut self.reader, bytes).await?,
                }
            }
            "HMSG" if matches!(fields.len(), 4 | 5) => {
                let total = wire::size(
                    fields.last().copied(),
                    self.reply_bytes.saturating_add(self.header_bytes),
                )?;
                let split = wire::size(fields.get(fields.len() - 2).copied(), total)?;
                let mut body = wire::read_body(&mut self.reader, total).await?;
                let payload = body.split_off(split);
                Incoming::Message {
                    subject: fields[0].to_owned(),
                    headers: Some(body),
                    payload,
                }
            }
            _ => return Err("NATS server sent an unexpected protocol operation".into()),
        })
    }
    async fn pong(&mut self) -> Result<(), String> {
        self.writer
            .write_all(b"PONG\r\n")
            .await
            .map_err(|e| format!("NATS connection failed: {e}"))
    }
    fn reply_index(&self, subject: &str) -> Option<u64> {
        subject
            .strip_prefix(self.inbox.as_str())?
            .strip_prefix('.')?
            .parse()
            .ok()
    }
    /// Header block and payload for one envelope; Nats-Msg-Id makes replays idempotent.
    fn frame(&self, envelope: &Envelope) -> Result<(String, Vec<u8>), String> {
        let key = match envelope.record() {
            Record::RawPayload(value) => value.channel.id().to_string(),
            Record::DataGap(gap) => gap.channel.to_string(),
            _ => self.log.to_string(),
        };
        if key.chars().any(char::is_control) {
            return Err(format!(
                "Channel key of envelope {} cannot be a NATS header",
                envelope.id().get()
            ));
        }
        let mut headers = format!(
            "NATS/1.0\r\nNats-Msg-Id: {log}:{seq}\r\n",
            log = self.log,
            seq = envelope.id().get()
        );
        if let Some(stream) = &self.stream {
            headers.push_str(&format!("Nats-Expected-Stream: {stream}\r\n"));
        }
        headers.push_str(&format!(
            "Kyubi-Log: {}\r\nKyubi-Key: {key}\r\n\r\n",
            self.log
        ));
        let payload = envelope.to_bytes();
        if headers.len() > self.header_bytes {
            return Err(format!(
                "Headers of envelope {} exceed {} bytes",
                envelope.id().get(),
                self.header_bytes
            ));
        }
        let total = headers.len() + payload.len();
        if total > self.max_payload {
            return Err(format!(
                "Envelope {} needs {total} bytes; the NATS server accepts at most {} per message",
                envelope.id().get(),
                self.max_payload
            ));
        }
        Ok((headers, payload))
    }
    /// Decide whether one reply is a stored confirmation.
    fn confirm(&self, seq: u64, headers: Option<&[u8]>, payload: &[u8]) -> Result<(), String> {
        if let Some((code, description)) = headers.and_then(wire::status) {
            return Err(if code == 503 {
                format!(
                    "No responders: no JetStream stream is bound to subject {}",
                    self.subject
                )
            } else {
                format!(
                    "NATS status {code} {description} for message {}:{seq}",
                    self.log
                )
            });
        }
        let ack: PubAck = serde_json::from_slice(payload).map_err(|_| {
            format!(
                "Invalid JetStream acknowledgement for message {}:{seq}",
                self.log
            )
        })?;
        if let Some(error) = ack.error {
            return Err(format!(
                "JetStream refused message {}:{seq}: {} (code {}, error {})",
                self.log,
                error.description.replace(char::is_control, " "),
                error.code,
                error.err_code
            ));
        }
        if ack.stream.is_empty() || ack.seq == 0 {
            return Err(format!(
                "JetStream acknowledgement for message {}:{seq} has no stream sequence",
                self.log
            ));
        }
        if self
            .stream
            .as_ref()
            .is_some_and(|stream| *stream != ack.stream)
        {
            return Err(format!(
                "Message {}:{seq} was stored in another stream",
                self.log
            ));
        }
        Ok(())
    }
    /// Publish in envelope order with at most `window` unconfirmed messages.
    async fn publish(&mut self, envelopes: &[Envelope], window: usize) -> Result<(), Failure> {
        // Check every size first, so a refusal never leaves half a batch buffered.
        let frames = envelopes
            .iter()
            .map(|envelope| self.frame(envelope))
            .collect::<Result<Vec<_>, _>>()
            .map_err(Failure::Refused)?;
        let mut frames = envelopes.iter().zip(frames).peekable();
        let mut pending = BTreeMap::new();
        loop {
            while pending.len() < window {
                let Some((envelope, (headers, payload))) = frames.next() else {
                    break;
                };
                self.next_reply += 1;
                let reply = self.next_reply;
                let line = format!(
                    "HPUB {} {}.{reply} {} {}\r\n",
                    self.subject,
                    self.inbox,
                    headers.len(),
                    headers.len() + payload.len()
                );
                let written = async {
                    self.writer.write_all(line.as_bytes()).await?;
                    self.writer.write_all(headers.as_bytes()).await?;
                    self.writer.write_all(&payload).await?;
                    self.writer.write_all(b"\r\n").await
                }
                .await;
                written.map_err(|e| Failure::Broken(format!("NATS connection failed: {e}")))?;
                pending.insert(reply, envelope.id().get());
            }
            self.writer
                .flush()
                .await
                .map_err(|e| Failure::Broken(format!("NATS connection failed: {e}")))?;
            if pending.is_empty() && frames.peek().is_none() {
                return Ok(());
            }
            match self.incoming().await.map_err(Failure::Broken)? {
                Incoming::Ping => self.pong().await.map_err(Failure::Broken)?,
                Incoming::Fault(text) => {
                    return Err(Failure::Broken(format!("NATS server reported: {text}")));
                }
                Incoming::Message {
                    subject,
                    headers,
                    payload,
                } => {
                    // Replies from an earlier, abandoned batch are not in `pending`.
                    if let Some(seq) = self
                        .reply_index(&subject)
                        .and_then(|index| pending.remove(&index))
                    {
                        self.confirm(seq, headers.as_deref(), &payload)
                            .map_err(Failure::Refused)?;
                    }
                }
                Incoming::Pong | Incoming::Other => {}
            }
        }
    }
}

fn inbox_token() -> String {
    use std::hash::{BuildHasher, Hasher};
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or_default();
    (0..2_u8)
        .map(|part| {
            let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
            hasher.write_u8(part);
            hasher.write_u128(now);
            hasher.write_u32(std::process::id());
            format!("{:016x}", hasher.finish())
        })
        .collect()
}

/// One NATS session per destination; nothing is shared between destinations.
#[derive(Default)]
pub struct Native {
    session: Option<Session>,
    peers: Vec<PeerVersion>,
}
impl Native {
    async fn connect(
        &mut self,
        log: LogId,
        settings: &SetupDraft,
        credentials: &CredentialValues,
    ) -> Result<(), Error> {
        let policy = policy().map_err(Error::Detail)?;
        let compatibility = compatibility().map_err(Error::Detail)?;
        let wait = Duration::from_millis(policy.timeout_ms.get());
        let endpoint = value(settings, "endpoint");
        let socket = timeout(wait, TcpStream::connect(endpoint))
            .await
            .map_err(|_| Error::Timeout)?
            .map_err(|e| Error::Detail(format!("Cannot reach NATS server {endpoint}: {e}")))?;
        socket
            .set_nodelay(true)
            .map_err(|e| Error::Detail(e.to_string()))?;
        let (reader, writer) = socket.into_split();
        let mut reader = BufReader::new(reader);
        let line = timeout(wait, wire::read_line(&mut reader, policy.line_bytes.get()))
            .await
            .map_err(|_| Error::Timeout)?
            .map_err(Error::Detail)?;
        let info: Info = line
            .strip_prefix("INFO ")
            .and_then(|json| serde_json::from_str(json).ok())
            .ok_or_else(|| Error::Detail(format!("{endpoint} did not announce a NATS server")))?;
        let label = compatibility
            .speaks
            .first()
            .ok_or(Error::Protocol)?
            .label
            .clone();
        self.peers = vec![PeerVersion {
            label,
            version: Some(info.version.clone()),
        }];
        if compatibility.check_peer(&self.peers).is_err() {
            // The host refuses this announcement with both versions; send nothing to it.
            return Ok(());
        }
        let version = &info.version;
        if info.tls_required {
            return Err(Error::Detail(format!(
                "NATS server {version} requires TLS; this package speaks plaintext NATS only"
            )));
        }
        if !info.headers {
            return Err(Error::Detail(format!(
                "NATS server {version} does not accept message headers"
            )));
        }
        if !info.jetstream {
            return Err(Error::Detail(format!(
                "JetStream is not enabled on NATS server {version}"
            )));
        }
        let mut connect = serde_json::json!({
            "verbose": false,
            "pedantic": false,
            "tls_required": false,
            "headers": true,
            "no_responders": true,
            "protocol": 1,
            "name": "kyubi",
            "lang": "rust",
            "version": env!("CARGO_PKG_VERSION"),
        });
        let secret = |field: &str| {
            credentials
                .get(field)
                .map(|value| value.expose().to_owned())
                .ok_or_else(|| Error::Detail(format!("The {field} reference did not resolve")))
        };
        match value(settings, "authentication") {
            "password" => {
                connect["user"] = secret("username")?.into();
                connect["pass"] = secret("password")?.into();
            }
            "token" => connect["auth_token"] = secret("token")?.into(),
            _ if !credentials.is_empty() => return Err(Error::Protocol),
            _ => {}
        }
        let inbox = format!("_INBOX.{}", inbox_token());
        let opening =
            zeroize::Zeroizing::new(format!("CONNECT {connect}\r\nSUB {inbox}.* 1\r\nPING\r\n"));
        if let Some(object) = connect.as_object_mut() {
            for field in ["user", "pass", "auth_token"] {
                if let Some(serde_json::Value::String(text)) = object.get_mut(field) {
                    zeroize::Zeroize::zeroize(text);
                }
            }
        }
        let mut session = Session {
            reader,
            writer: BufWriter::new(writer),
            log,
            subject: value(settings, "subject").to_owned(),
            stream: Some(value(settings, "stream"))
                .filter(|stream| !stream.is_empty())
                .map(str::to_owned),
            inbox,
            next_reply: 0,
            max_payload: usize::try_from(info.max_payload).unwrap_or(usize::MAX),
            line_bytes: policy.line_bytes.get(),
            header_bytes: policy.header_bytes.get(),
            reply_bytes: policy.reply_bytes.get(),
        };
        timeout(wait, async {
            session
                .writer
                .write_all(opening.as_bytes())
                .await
                .map_err(|e| format!("NATS connection failed: {e}"))?;
            session
                .writer
                .flush()
                .await
                .map_err(|e| format!("NATS connection failed: {e}"))?;
            loop {
                match session.incoming().await? {
                    Incoming::Pong => return Ok(()),
                    Incoming::Ping => session.pong().await?,
                    Incoming::Fault(text) => {
                        return Err(format!("NATS server refused the connection: {text}"));
                    }
                    Incoming::Message { .. } | Incoming::Other => {}
                }
            }
        })
        .await
        .map_err(|_| Error::Timeout)?
        .map_err(Error::Detail)?;
        self.session = Some(session);
        Ok(())
    }
}
#[async_trait]
impl Backend for Native {
    fn peer_versions(&self) -> Vec<PeerVersion> {
        self.peers.clone()
    }
    async fn validate(&mut self, settings: SetupDraft) -> Result<(), Error> {
        validate_settings(&settings)
    }
    async fn open(
        &mut self,
        log: LogId,
        settings: SetupDraft,
        _: Vec<MappingRow>,
        credentials: CredentialValues,
    ) -> Result<(), Error> {
        self.session = None;
        self.peers.clear();
        validate_settings(&settings)?;
        self.connect(log, &settings, &credentials).await
    }
    async fn deliver(&mut self, envelopes: Vec<Envelope>) -> Result<SeqId, Error> {
        let through = envelopes.last().ok_or(Error::Protocol)?.id();
        let policy = delivery().map_err(Error::Detail)?;
        let session = self.session.as_mut().ok_or(Error::Io)?;
        // Half the host's exchange deadline, so the cause reaches the host before it gives up.
        let deadline =
            Instant::now() + Duration::from_millis(policy.ack_timeout_ms.get().div_ceil(2));
        match timeout_at(
            deadline,
            session.publish(&envelopes, policy.in_flight.get()),
        )
        .await
        {
            Ok(Ok(())) => Ok(through),
            Ok(Err(Failure::Refused(cause))) => Err(Error::Detail(cause)),
            Ok(Err(Failure::Broken(cause))) => {
                self.session = None;
                Err(Error::Detail(cause))
            }
            Err(_) => {
                // A frame may be half read; the next open starts a clean connection.
                self.session = None;
                Err(Error::Timeout)
            }
        }
    }
    async fn maintain(&mut self) -> Result<(), Error> {
        let Some(session) = self.session.as_mut() else {
            return Ok(());
        };
        let wait = Duration::from_millis(policy().map_err(Error::Detail)?.timeout_ms.get());
        let outcome = async {
            loop {
                // Answer keep-alive PINGs while idle; never block when nothing arrived.
                match timeout(Duration::ZERO, session.reader.fill_buf()).await {
                    Err(_) => return session.writer.flush().await.map_err(|e| e.to_string()),
                    Ok(Ok([])) => return Err("NATS connection closed by the server".into()),
                    Ok(Err(e)) => return Err(format!("NATS connection failed: {e}")),
                    Ok(Ok(_)) => {}
                }
                match timeout(wait, session.incoming())
                    .await
                    .map_err(|_| "NATS frame incomplete".to_owned())??
                {
                    Incoming::Ping => session.pong().await?,
                    Incoming::Fault(text) => return Err(format!("NATS server reported: {text}")),
                    Incoming::Pong | Incoming::Message { .. } | Incoming::Other => {}
                }
            }
        }
        .await;
        outcome.map_err(|cause| {
            self.session = None;
            Error::Detail(cause)
        })
    }
    async fn close(&mut self) -> Result<(), Error> {
        if let Some(mut session) = self.session.take() {
            let _ = session.writer.shutdown().await;
        }
        Ok(())
    }
}

/// Standard private server, or this package's loopback simulator.
pub async fn run(args: &[String]) -> Result<(), String> {
    if args.first().is_some_and(|arg| arg == "--simulate") {
        let listener = TcpListener::bind(args.get(1).ok_or("Missing simulator endpoint")?)
            .await
            .map_err(|e| e.to_string())?;
        let receipts = PathBuf::from(args.get(2).ok_or("Missing receipts path")?);
        println!(
            "READY {}",
            listener.local_addr().map_err(|e| e.to_string())?
        );
        return simulate(
            listener,
            receipts,
            Arc::new(AtomicBool::new(true)),
            policy()?.fixture_version,
        )
        .await;
    }
    if !args.is_empty() {
        return Err("Unexpected package arguments".into());
    }
    kyubi_sink_process::server::serve(
        tokio::io::stdin(),
        tokio::io::stdout(),
        &mut Native::default(),
        delivery()?,
    )
    .await
    .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests;
