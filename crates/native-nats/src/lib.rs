//! NATS JetStream destination: each sealed envelope is one JetStream publish, and a
//! batch counts as sent only after the stream's own acknowledgement for every message.
//! The NATS client protocol subset (INFO, CONNECT, PING/PONG, SUB, HPUB, MSG/HMSG) is
//! the shared NATS client; the loopback simulator speaks the same subset. With a
//! JetStream domain set (a stream behind a leaf node) only an acknowledgement from a
//! stream in that domain counts; the publish itself is an ordinary one at the leaf.
use async_trait::async_trait;
use kyubi_core::{
    Envelope, LogId, SeqId, adapter::*, adapter_sink::*, adapter_versions::*, connection_setup::*,
    credentials::CredentialValues,
};
use kyubi_nats_common::{
    client::{self, Auth, AuthError, ConnectError, Connection, Incoming},
    domain::Domain,
};
use kyubi_sink_layout::{Field, Layout, Rules};
use kyubi_sink_process::{Error, server::Backend};
use std::{collections::BTreeMap, path::PathBuf, sync::Arc, sync::atomic::AtomicBool};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt},
    net::TcpListener,
    time::{Duration, Instant, timeout, timeout_at},
};

mod simulator;
pub use kyubi_nats_common::wire;
pub use simulator::{simulate, simulate_in};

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
    kyubi_sink_process::data::toml(
        "policy.toml",
        include_str!("../../../connectors/native-nats/policy.toml"),
    )
    .map_err(|e| e.to_string())
}
/// Package-owned destination budgets.
pub fn delivery() -> Result<DeliveryPolicy, String> {
    kyubi_sink_process::data::toml(
        "delivery.toml",
        include_str!("../../../connectors/native-nats/delivery.toml"),
    )
    .map_err(|e| e.to_string())
}
/// Far-side declarations and served representations.
pub fn compatibility() -> Result<Compatibility, String> {
    kyubi_sink_process::data::toml(
        "versions.toml",
        include_str!("../../../connectors/native-nats/versions.toml"),
    )
    .map_err(|e| e.to_string())
}
/// Setup descriptor; representation choices come from the compatibility data.
pub fn declaration() -> Result<SetupAdapter, String> {
    Ok(compatibility()?.setup(
        kyubi_sink_process::data::toml(
            "setup.toml",
            include_str!("../../../connectors/native-nats/setup.toml"),
        )
        .map_err(|e| e.to_string())?,
    ))
}
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct CredentialMetadata {
    credentials: Vec<kyubi_core::credentials::CredentialDeclaration>,
}
fn credentials() -> Result<Vec<kyubi_core::credentials::CredentialDeclaration>, String> {
    kyubi_sink_process::data::toml::<CredentialMetadata>(
        "credentials.toml",
        include_str!("../../../connectors/native-nats/credentials.toml"),
    )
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
        kyubi_sink_process::data::toml(
            "rating.toml",
            include_str!("../../../connectors/native-nats/rating.toml"),
        )
        .map_err(|e| e.to_string())?,
        credentials()?,
        vec![policy()?.namespace],
        compatibility()?,
    )
}

fn value<'a>(settings: &'a SetupDraft, name: &str) -> &'a str {
    settings.values.get(name).map(String::as_str).unwrap_or("")
}

/// A NATS header name this package may add: a token without `:` or spaces, and not
/// one of NATS's own `Nats-` headers.
fn header_name(name: &str) -> Result<(), String> {
    if !name.bytes().all(|b| b.is_ascii_graphic() && b != b':') {
        return Err("a NATS header name is printable ASCII without ':' or spaces".into());
    }
    if name.len() >= 5 && name[..5].eq_ignore_ascii_case("nats-") {
        return Err("Nats- headers belong to the NATS server".into());
    }
    Ok(())
}
const LAYOUT_RULES: Rules = Rules {
    allowed: &[
        Field::Log,
        Field::Key,
        Field::Sequence,
        Field::Kind,
        Field::SourceTime,
        Field::ObservedTime,
    ],
    required: &[],
    name: header_name,
};
/// The header layout: the package data document `key` (empty: the shipped `layout.toml`).
pub fn layout(key: &str) -> Result<Layout, String> {
    Layout::load(
        key,
        include_str!("../../../connectors/native-nats/layout.toml"),
        &LAYOUT_RULES,
    )
}
/// The layout's headers for one envelope, in layout order; a time the record does not
/// have is left out.
pub fn headers(layout: &Layout, log: &LogId, envelope: &Envelope) -> Vec<(String, String)> {
    layout
        .outputs()
        .iter()
        .filter_map(|output| {
            let value = match output.field {
                Field::Log => log.to_string(),
                Field::Key => kyubi_sink_layout::key(log, envelope),
                Field::Sequence => envelope.id().get().to_string(),
                Field::Kind => kyubi_sink_layout::kind(envelope),
                Field::SourceTime | Field::ObservedTime | Field::Evidence => {
                    kyubi_sink_layout::time(output.field, envelope)?.to_string()
                }
            };
            Some((output.name.clone(), value))
        })
        .collect()
}
/// Package-owned field rules on top of the declared setup form.
fn validate_settings(settings: &SetupDraft) -> Result<(), Error> {
    declaration()
        .map_err(Error::Detail)?
        .validate_draft_details(settings)
        .map_err(Error::Detail)?;
    compatibility()
        .map_err(Error::Detail)?
        .check_selection(settings)
        .map_err(Error::Detail)?;
    if !client::valid_endpoint(value(settings, "endpoint")) {
        return Err(Error::Detail(
            "Server must be host:port without credentials or a scheme".into(),
        ));
    }
    if !wire::valid_subject(value(settings, "subject")) {
        return Err(Error::Detail(
            "Subject must be dot-separated tokens without wildcards or spaces".into(),
        ));
    }
    if !client::valid_stream(value(settings, "stream")) {
        return Err(Error::Detail(
            "Expected stream must be a stream name without dots, wildcards or spaces".into(),
        ));
    }
    if Domain::parse(value(settings, "domain")).is_none() {
        return Err(Error::Detail(
            "JetStream domain must be empty or one name without dots, wildcards or spaces".into(),
        ));
    }
    if !Auth::consistent(value(settings, "authentication"), |name| {
        !value(settings, name).is_empty()
    }) {
        return Err(Error::Detail(
            "Authentication needs exactly its own references: password uses username and password, token uses token, none uses neither".into(),
        ));
    }
    if !client::valid_client_name(value(settings, "client_name")) {
        return Err(Error::Detail(
            "Client name must be 1 to 128 bytes without control characters".into(),
        ));
    }
    layout(value(settings, kyubi_sink_layout::SETTING)).map_err(Error::Detail)?;
    Ok(())
}

/// JetStream publish acknowledgement (or API error) carried on the reply subject.
#[derive(serde::Deserialize)]
struct PubAck {
    #[serde(default)]
    stream: String,
    #[serde(default)]
    seq: u64,
    /// JetStream domain of the storing server; empty when it has none.
    #[serde(default)]
    domain: String,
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
/// Why a delivery stopped: a broken connection is dropped, a refusal keeps it.
enum Failure {
    Broken(String),
    Refused(String),
}

/// One NATS connection with its reply inbox.
struct Session {
    connection: Connection,
    log: LogId,
    subject: String,
    stream: Option<String>,
    domain: Domain,
    next_reply: u64,
    max_payload: usize,
    header_bytes: usize,
    layout: Layout,
}
impl Session {
    /// Header block and payload for one envelope; Nats-Msg-Id makes replays idempotent.
    fn frame(&self, envelope: &Envelope) -> Result<(String, Vec<u8>), String> {
        let mut headers = format!(
            "NATS/1.0\r\nNats-Msg-Id: {log}:{seq}\r\n",
            log = self.log,
            seq = envelope.id().get()
        );
        if let Some(stream) = &self.stream {
            headers.push_str(&format!("Nats-Expected-Stream: {stream}\r\n"));
        }
        for (name, value) in self::headers(&self.layout, &self.log, envelope) {
            if value.chars().any(char::is_control) {
                return Err(format!(
                    "Header {name} of envelope {} cannot be a NATS header value",
                    envelope.id().get()
                ));
            }
            headers.push_str(&format!("{name}: {value}\r\n"));
        }
        headers.push_str("\r\n");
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
        if !self.domain.confirms(&ack.domain) {
            return Err(format!(
                "Message {}:{seq} was stored outside JetStream domain {}",
                self.log,
                self.domain.name().unwrap_or_default()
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
                    self.connection.inbox,
                    headers.len(),
                    headers.len() + payload.len()
                );
                let writer = &mut self.connection.writer;
                let written = async {
                    writer.write_all(line.as_bytes()).await?;
                    writer.write_all(headers.as_bytes()).await?;
                    writer.write_all(&payload).await?;
                    writer.write_all(b"\r\n").await
                }
                .await;
                written.map_err(|e| Failure::Broken(format!("NATS connection failed: {e}")))?;
                pending.insert(reply, envelope.id().get());
            }
            self.connection
                .writer
                .flush()
                .await
                .map_err(|e| Failure::Broken(format!("NATS connection failed: {e}")))?;
            if pending.is_empty() && frames.peek().is_none() {
                return Ok(());
            }
            match self.connection.incoming().await.map_err(Failure::Broken)? {
                Incoming::Ping => self.connection.pong().await.map_err(Failure::Broken)?,
                Incoming::Fault(text) => {
                    return Err(Failure::Broken(format!("NATS server reported: {text}")));
                }
                Incoming::Message {
                    subject,
                    headers,
                    payload,
                    ..
                } => {
                    // Replies from an earlier, abandoned batch are not in `pending`.
                    if let Some(seq) = self
                        .connection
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
        let refused = |error: ConnectError| match error {
            ConnectError::Timeout => Error::Timeout,
            other => Error::Detail(other.to_string()),
        };
        let greeting = client::greet(value(settings, "endpoint"), policy.line_bytes.get(), wait)
            .await
            .map_err(refused)?;
        let label = compatibility
            .speaks
            .first()
            .ok_or(Error::Protocol)?
            .label
            .clone();
        self.peers = vec![PeerVersion {
            label,
            version: Some(greeting.info.version.clone()),
        }];
        if compatibility.check_peer(&self.peers).is_err() {
            // The host refuses this announcement with both versions; send nothing to it.
            return Ok(());
        }
        let auth =
            Auth::resolve(value(settings, "authentication"), credentials).map_err(|error| {
                match error {
                    AuthError::Unresolved(field) => {
                        Error::Detail(format!("The {field} reference did not resolve"))
                    }
                    AuthError::Unexpected => Error::Protocol,
                }
            })?;
        let connection = greeting
            .login(
                &auth,
                value(settings, "client_name"),
                client::Limits {
                    line_bytes: policy.line_bytes.get(),
                    reply_bytes: policy.reply_bytes.get(),
                    header_bytes: policy.header_bytes.get(),
                    timeout: wait,
                },
            )
            .await
            .map_err(refused)?;
        let session = Session {
            max_payload: usize::try_from(connection.info.max_payload).unwrap_or(usize::MAX),
            connection,
            log,
            subject: value(settings, "subject").to_owned(),
            stream: Some(value(settings, "stream"))
                .filter(|stream| !stream.is_empty())
                .map(str::to_owned),
            domain: Domain::parse(value(settings, "domain")).ok_or(Error::Protocol)?,
            next_reply: 0,
            header_bytes: policy.header_bytes.get(),
            layout: layout(value(settings, kyubi_sink_layout::SETTING)).map_err(Error::Detail)?,
        };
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
                let connection = &mut session.connection;
                match timeout(Duration::ZERO, connection.reader.fill_buf()).await {
                    Err(_) => return connection.writer.flush().await.map_err(|e| e.to_string()),
                    Ok(Ok([])) => return Err("NATS connection closed by the server".into()),
                    Ok(Err(e)) => return Err(format!("NATS connection failed: {e}")),
                    Ok(Ok(_)) => {}
                }
                match timeout(wait, connection.incoming())
                    .await
                    .map_err(|_| "NATS frame incomplete".to_owned())??
                {
                    Incoming::Ping => connection.pong().await?,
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
            let _ = session.connection.writer.shutdown().await;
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
        // Optional: answer as a stream in this JetStream domain (a hub behind a leaf).
        let domain = Domain::parse(args.get(3).map(String::as_str).unwrap_or(""))
            .ok_or("Invalid JetStream domain")?;
        if args.len() > 4 {
            return Err("Unexpected simulator arguments".into());
        }
        println!(
            "READY {}",
            listener.local_addr().map_err(|e| e.to_string())?
        );
        return simulate_in(
            listener,
            receipts,
            Arc::new(AtomicBool::new(true)),
            policy()?.fixture_version,
            domain,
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
