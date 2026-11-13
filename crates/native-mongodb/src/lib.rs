//! MongoDB destination: each sealed envelope becomes one document whose `_id` is
//! `<log>:<sequence>`, written with ordered `insert` commands; a batch counts as sent
//! only after the server's reply confirms every document under the chosen write concern.
//! The wire subset (OP_MSG, the OP_QUERY handshake, BSON, SCRAM-SHA-256) is written
//! here; the loopback simulator speaks the same subset.
use async_trait::async_trait;
use bson::{Document, Value};
use kyubi_core::{
    Envelope, LogId, Record, SeqId, adapter::*, adapter_sink::*, adapter_versions::*,
    connection_setup::*, credentials::CredentialValues,
};
use kyubi_sink_layout::{Field, Layout, Rules};
use kyubi_sink_process::{Error, server::Backend};
use std::{path::PathBuf, sync::Arc, sync::atomic::AtomicBool};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::{
        TcpListener, TcpStream,
        tcp::{OwnedReadHalf, OwnedWriteHalf},
    },
    time::{Duration, Instant, timeout, timeout_at},
};

pub mod bson;
pub mod scram;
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
    /// Largest reply message accepted.
    pub reply_bytes: std::num::NonZeroUsize,
    /// Deepest BSON nesting accepted.
    pub bson_depth: std::num::NonZeroUsize,
    /// Connect, handshake and login deadline in milliseconds.
    pub timeout_ms: std::num::NonZeroU64,
    /// Version the simulator announces.
    pub fixture_version: String,
    /// Version the negative fixture announces; it must be refused.
    pub unsupported_version: String,
    /// Simulator maxBsonObjectSize.
    pub simulator_max_bson_bytes: std::num::NonZeroUsize,
    /// Simulator maxMessageSizeBytes.
    pub simulator_max_message_bytes: std::num::NonZeroUsize,
    /// Simulator maxWriteBatchSize.
    pub simulator_max_write_batch: std::num::NonZeroUsize,
    /// Simulator fixture login name.
    pub simulator_username: String,
    /// Simulator fixture login password (fixture only, never a real account).
    pub simulator_password: String,
    /// Simulator SCRAM iteration count.
    pub simulator_iterations: u32,
}
/// Captured protocol bounds.
pub fn policy() -> Result<Policy, String> {
    toml::from_str(include_str!(
        "../../../connectors/native-mongodb/policy.toml"
    ))
    .map_err(|e| e.to_string())
}
/// Package-owned destination budgets.
pub fn delivery() -> Result<DeliveryPolicy, String> {
    toml::from_str(include_str!(
        "../../../connectors/native-mongodb/delivery.toml"
    ))
    .map_err(|e| e.to_string())
}
/// Far-side declarations and served representations.
pub fn compatibility() -> Result<Compatibility, String> {
    toml::from_str(include_str!(
        "../../../connectors/native-mongodb/versions.toml"
    ))
    .map_err(|e| e.to_string())
}
/// Setup descriptor; representation choices come from the compatibility data.
pub fn declaration() -> Result<SetupAdapter, String> {
    Ok(compatibility()?.setup(
        toml::from_str(include_str!(
            "../../../connectors/native-mongodb/setup.toml"
        ))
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
        "../../../connectors/native-mongodb/credentials.toml"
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
        toml::from_str(include_str!(
            "../../../connectors/native-mongodb/rating.toml"
        ))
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
            .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '@' | '/' | '\\' | ','))
}
/// A database name MongoDB accepts on every platform.
fn valid_database(name: &str) -> bool {
    !name.is_empty()
        && name.len() < 64
        && !name.chars().any(|c| {
            c.is_whitespace()
                || c.is_control()
                || matches!(
                    c,
                    '/' | '\\' | '.' | '"' | '$' | '*' | '<' | '>' | ':' | '|' | '?'
                )
        })
}
/// A collection name that is neither a system collection nor an operator.
fn valid_collection(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with("system.")
        && !name.starts_with('.')
        && !name.ends_with('.')
        && !name.chars().any(|c| c.is_control() || c == '$')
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
    if !valid_endpoint(value(settings, "endpoint")) {
        return Err(Error::Detail(
            "Server must be one host:port without credentials, a scheme or options".into(),
        ));
    }
    for field in ["database", "auth_source"] {
        if !valid_database(value(settings, field)) {
            return Err(Error::Detail(format!(
                "The {field} must be a database name without spaces, dots, slashes or $"
            )));
        }
    }
    if !valid_collection(value(settings, "collection")) {
        return Err(Error::Detail(
            "Collection must be a name without $ that does not start with system.".into(),
        ));
    }
    let set = |name: &str| !value(settings, name).is_empty();
    let consistent = match value(settings, "authentication") {
        "none" => !set("username") && !set("password"),
        "scram-sha-256" => set("username") && set("password"),
        _ => false,
    };
    if !consistent {
        return Err(Error::Detail(
            "Authentication needs exactly its own references: scram-sha-256 uses username and password, none uses neither".into(),
        ));
    }
    layout(value(settings, kyubi_sink_layout::SETTING)).map_err(Error::Detail)?;
    Ok(())
}

/// Source channel identity used as the record key (as the Kafka destination does).
fn key(log: &LogId, envelope: &Envelope) -> String {
    match envelope.record() {
        Record::RawPayload(value) => value.channel.id().to_string(),
        Record::DataGap(gap) => gap.channel.to_string(),
        _ => log.to_string(),
    }
}
/// `_id` of the document for one record of a log.
pub fn document_id(log: &LogId, sequence: u64) -> String {
    format!("{log}:{sequence}")
}
/// A document field name this package may write: not `_id`, not an operator, no path.
fn field_name(name: &str) -> Result<(), String> {
    if name == "_id" {
        return Err("_id is the document key <log>:<sequence>".into());
    }
    if name.starts_with('$') || name.contains('.') {
        return Err("a MongoDB field name does not start with $ or contain a dot".into());
    }
    Ok(())
}
const LAYOUT_RULES: Rules = Rules {
    allowed: &[
        Field::Log,
        Field::Sequence,
        Field::Key,
        Field::Kind,
        Field::Evidence,
        Field::SourceTime,
        Field::ObservedTime,
    ],
    required: &[Field::Sequence, Field::Evidence],
    name: field_name,
};
/// The document layout: the shipped one when `site` is empty, else the site's file.
pub fn layout(site: &str) -> Result<Layout, String> {
    Layout::select(
        include_str!("../../../connectors/native-mongodb/layout.toml"),
        site,
        &LAYOUT_RULES,
    )
}
/// The document stored for one sealed envelope: `_id`, then the layout's fields in
/// order. A replay under the same layout produces the identical document.
pub fn document(layout: &Layout, log: &LogId, envelope: &Envelope) -> Result<Document, String> {
    let sequence = envelope.id().get();
    let mut document = Document::new().with("_id", document_id(log, sequence));
    for output in layout.outputs() {
        let value = match output.field {
            Field::Log => Value::String(log.to_string()),
            Field::Sequence => {
                Value::Int64(i64::try_from(sequence).map_err(|_| "Sequence exceeds a BSON int64")?)
            }
            Field::Key => Value::String(key(log, envelope)),
            Field::Kind => Value::Int32(i32::from(envelope.record().kind() as u8)),
            Field::Evidence => Value::Binary(0, envelope.to_bytes()),
            Field::SourceTime | Field::ObservedTime => {
                kyubi_sink_layout::time(output.field, envelope).map_or(Value::Null, Value::Int64)
            }
        };
        document = document.with(&output.name, value);
    }
    Ok(document)
}

/// Why a delivery stopped: a broken connection is dropped, a refusal keeps it.
enum Failure {
    Broken(String),
    Refused(String),
}
/// Server limits announced in the handshake.
struct Limits {
    max_bson: usize,
    max_message: usize,
    max_batch: usize,
}
/// Bytes a command needs besides its documents (names, options, framing).
const COMMAND_OVERHEAD: usize = 1024;
/// Duplicate key error code.
const DUPLICATE_KEY: i64 = 11000;

/// One MongoDB connection.
struct Session {
    reader: BufReader<OwnedReadHalf>,
    writer: OwnedWriteHalf,
    next_request: i32,
    reply_bytes: usize,
    depth: usize,
    log: LogId,
    database: String,
    collection: String,
    write_concern: Document,
    majority: bool,
    layout: Layout,
    limits: Limits,
}
impl Session {
    fn request_id(&mut self) -> i32 {
        self.next_request = self.next_request.checked_add(1).unwrap_or(1);
        self.next_request
    }
    async fn exchange(&mut self, request: i32, bytes: &[u8]) -> Result<wire::Body, String> {
        self.writer
            .write_all(bytes)
            .await
            .map_err(|e| format!("MongoDB connection failed: {e}"))?;
        self.writer
            .flush()
            .await
            .map_err(|e| format!("MongoDB connection failed: {e}"))?;
        let reply = wire::read(&mut self.reader, self.reply_bytes, self.depth).await?;
        if reply.response_to != request {
            return Err("MongoDB answered another request".into());
        }
        Ok(reply.body)
    }
    /// One OP_MSG command; returns the reply body.
    async fn command(&mut self, command: &Document) -> Result<Document, String> {
        let request = self.request_id();
        let bytes = wire::msg(request, 0, command)?;
        match self.exchange(request, &bytes).await? {
            wire::Body::Msg(reply) => Ok(reply),
            _ => Err("MongoDB answered OP_MSG with another message type".into()),
        }
    }
    /// One legacy OP_QUERY command on admin.$cmd (handshake only).
    async fn legacy(&mut self, command: &Document) -> Result<Document, String> {
        let request = self.request_id();
        let bytes = wire::query(request, "admin.$cmd", command)?;
        match self.exchange(request, &bytes).await? {
            wire::Body::Reply(reply, false) => Ok(reply),
            wire::Body::Reply(reply, true) => Err(format!(
                "MongoDB refused the handshake: {}",
                wire::failure(&reply).unwrap_or_default()
            )),
            _ => Err("MongoDB answered OP_QUERY with another message type".into()),
        }
    }
    async fn login(&mut self, source: &str, username: &str, password: &str) -> Result<(), String> {
        use rand::RngCore;
        let mut random = [0_u8; 24];
        rand::rngs::OsRng.fill_bytes(&mut random);
        let (client, first) = scram::Client::start(username, &scram::base64(&random))?;
        let refused = |reply: &Document| {
            wire::failure(reply).map(|cause| format!("MongoDB refused the login: {cause}"))
        };
        let reply = self
            .command(
                &Document::new()
                    .with("saslStart", 1_i32)
                    .with("mechanism", "SCRAM-SHA-256")
                    .with("payload", Value::Binary(0, first.into_bytes()))
                    .with("autoAuthorize", 1_i32)
                    .with("options", Document::new().with("skipEmptyExchange", true))
                    .with("$db", source),
            )
            .await?;
        if let Some(cause) = refused(&reply) {
            return Err(cause);
        }
        let conversation = reply
            .get("conversationId")
            .cloned()
            .ok_or("MongoDB login reply has no conversation id")?;
        let challenge = std::str::from_utf8(reply.binary("payload").unwrap_or_default())
            .map_err(|_| "MongoDB SCRAM challenge is not UTF-8")?
            .to_owned();
        let (last, expected) = client.answer(password, &challenge)?;
        let mut payload = last.into_bytes();
        for _ in 0..2 {
            let reply = self
                .command(
                    &Document::new()
                        .with("saslContinue", 1_i32)
                        .with("conversationId", conversation.clone())
                        .with("payload", Value::Binary(0, std::mem::take(&mut payload)))
                        .with("$db", source),
                )
                .await?;
            if let Some(cause) = refused(&reply) {
                return Err(cause);
            }
            let answer = reply.binary("payload").unwrap_or_default();
            if !answer.is_empty() {
                scram::verify_server(
                    std::str::from_utf8(answer).map_err(|_| "MongoDB SCRAM reply is not UTF-8")?,
                    &expected,
                )?;
            }
            if reply.bool("done") == Some(true) {
                return Ok(());
            }
        }
        Err("MongoDB did not finish the SCRAM conversation".into())
    }
    /// A duplicate `_id` is a replay only when the stored document is the identical one.
    async fn verify(&mut self, expected: &Document) -> Result<(), Failure> {
        let id = expected.get("_id").cloned().unwrap_or(Value::Null);
        let mut find = Document::new()
            .with("find", self.collection.as_str())
            .with("filter", Document::new().with("_id", id))
            .with("limit", 1_i32)
            .with("singleBatch", true);
        if self.majority {
            find = find.with("readConcern", Document::new().with("level", "majority"));
        }
        let find = find.with("$db", self.database.as_str());
        let reply = self.command(&find).await.map_err(Failure::Broken)?;
        let shown = expected.str("_id").unwrap_or_default().to_owned();
        if let Some(cause) = wire::failure(&reply) {
            return Err(Failure::Refused(format!(
                "Cannot read back document {shown} after a duplicate key: {cause}"
            )));
        }
        match reply
            .doc("cursor")
            .and_then(|cursor| cursor.array("firstBatch"))
            .and_then(<[Value]>::first)
        {
            Some(Value::Document(stored)) if stored == expected => Ok(()),
            Some(_) => Err(Failure::Refused(format!(
                "Collection {}.{} already holds a different document with _id {shown}",
                self.database, self.collection
            ))),
            None => Err(Failure::Refused(format!(
                "Duplicate key for _id {shown}, but no committed document with that _id is readable yet"
            ))),
        }
    }
    /// Insert in envelope order: ordered commands, one in flight, each confirmed in full.
    async fn insert(&mut self, envelopes: &[Envelope]) -> Result<(), Failure> {
        // Build and size every document first, so a refusal never sends half a batch.
        let mut documents = Vec::with_capacity(envelopes.len());
        for envelope in envelopes {
            let document = document(&self.layout, &self.log, envelope).map_err(Failure::Refused)?;
            let bytes = document.to_bytes().map_err(Failure::Refused)?.len();
            if bytes > self.limits.max_bson {
                return Err(Failure::Refused(format!(
                    "Document for record {} needs {bytes} bytes; the server accepts at most {}",
                    envelope.id().get(),
                    self.limits.max_bson
                )));
            }
            documents.push((document, bytes));
        }
        let budget = self.limits.max_bson.min(self.limits.max_message);
        let mut start = 0;
        while start < documents.len() {
            let mut end = start;
            let mut used = COMMAND_OVERHEAD + self.collection.len() + self.database.len();
            while end < documents.len()
                && end - start < self.limits.max_batch
                && (end == start || used + documents[end].1 + 16 <= budget)
            {
                used += documents[end].1 + 16;
                end += 1;
            }
            let chunk: Vec<Value> = documents[start..end]
                .iter()
                .map(|(document, _)| Value::Document(document.clone()))
                .collect();
            let count = chunk.len();
            let command = Document::new()
                .with("insert", self.collection.as_str())
                .with("documents", chunk)
                .with("ordered", true)
                .with("writeConcern", self.write_concern.clone())
                .with("$db", self.database.as_str());
            let reply = self.command(&command).await.map_err(Failure::Broken)?;
            if let Some(cause) = wire::failure(&reply) {
                return Err(Failure::Broken(format!(
                    "MongoDB refused the insert into {}.{}: {cause}",
                    self.database, self.collection
                )));
            }
            let stored = reply.int("n").and_then(|n| usize::try_from(n).ok());
            let error = reply
                .array("writeErrors")
                .unwrap_or_default()
                .iter()
                .filter_map(|error| match error {
                    Value::Document(error) => Some(error),
                    _ => None,
                })
                .min_by_key(|error| error.int("index").unwrap_or(i64::MAX));
            let refused = |error: &Document| {
                wire::failure(&error.clone().with("ok", 0_i32)).unwrap_or_default()
            };
            let failed_at = match error {
                None => None,
                Some(error) => {
                    let index = error
                        .int("index")
                        .and_then(|index| usize::try_from(index).ok())
                        .filter(|index| *index < count && stored == Some(*index))
                        .ok_or_else(|| {
                            Failure::Refused(
                                "MongoDB write error does not match the ordered insert".into(),
                            )
                        })?;
                    if error.int("code") != Some(DUPLICATE_KEY) {
                        return Err(Failure::Refused(format!(
                            "MongoDB refused record {}: {}; nothing after it counts as sent",
                            documents[start + index].0.str("_id").unwrap_or_default(),
                            refused(error)
                        )));
                    }
                    Some(index)
                }
            };
            if let Some(concern) = reply.doc("writeConcernError") {
                return Err(Failure::Refused(format!(
                    "MongoDB did not confirm the write concern for {}.{}: {}",
                    self.database,
                    self.collection,
                    refused(concern)
                )));
            }
            match failed_at {
                None if stored == Some(count) => start = end,
                None => {
                    return Err(Failure::Refused(format!(
                        "MongoDB confirmed {} of {count} documents without naming an error",
                        stored.map_or_else(|| "none".to_owned(), |n| n.to_string())
                    )));
                }
                Some(index) => {
                    // A replay of an already stored record: accept it only when identical.
                    let expected = documents[start + index].0.clone();
                    self.verify(&expected).await?;
                    start += index + 1;
                }
            }
        }
        Ok(())
    }
}

/// One MongoDB connection per destination; nothing is shared between destinations.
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
        let scram = value(settings, "authentication") == "scram-sha-256";
        if !scram && !credentials.is_empty() {
            return Err(Error::Protocol);
        }
        let socket = timeout(wait, TcpStream::connect(endpoint))
            .await
            .map_err(|_| Error::Timeout)?
            .map_err(|e| Error::Detail(format!("Cannot reach MongoDB server {endpoint}: {e}")))?;
        socket
            .set_nodelay(true)
            .map_err(|e| Error::Detail(e.to_string()))?;
        let (reader, writer) = socket.into_split();
        let majority = value(settings, "write_concern") == "majority";
        let mut session = Session {
            reader: BufReader::new(reader),
            writer,
            next_request: 0,
            reply_bytes: policy.reply_bytes.get(),
            depth: policy.bson_depth.get(),
            log,
            database: value(settings, "database").to_owned(),
            collection: value(settings, "collection").to_owned(),
            write_concern: Document::new()
                .with(
                    "w",
                    if majority {
                        Value::from("majority")
                    } else {
                        Value::Int32(1)
                    },
                )
                .with("j", true)
                // The server's own write concern timeout ends before this package's
                // deadline (half the host's), so its cause reaches the operator.
                .with(
                    "wtimeout",
                    i32::try_from(delivery().map_err(Error::Detail)?.ack_timeout_ms.get() / 4)
                        .unwrap_or(i32::MAX),
                ),
            majority,
            layout: layout(value(settings, kyubi_sink_layout::SETTING)).map_err(Error::Detail)?,
            limits: Limits {
                max_bson: 0,
                max_message: 0,
                max_batch: 0,
            },
        };
        let hello = Document::new()
            .with("isMaster", 1_i32)
            .with("helloOk", true)
            .with(
                "client",
                Document::new()
                    .with(
                        "driver",
                        Document::new()
                            .with("name", "kyubi-native-mongodb")
                            .with("version", env!("CARGO_PKG_VERSION")),
                    )
                    .with("os", Document::new().with("type", std::env::consts::OS)),
            );
        let (hello, version) = timeout(wait, async {
            let hello = session.legacy(&hello).await?;
            if let Some(cause) = wire::failure(&hello) {
                return Err(format!("MongoDB refused the handshake: {cause}"));
            }
            let build = Document::new().with("buildInfo", 1_i32);
            // Servers without OP_MSG (wire version below 6) answer buildInfo over OP_QUERY,
            // so their real version reaches the host's refusal.
            let info = if hello.int("maxWireVersion").unwrap_or(0) >= 6 {
                session.command(&build.with("$db", "admin")).await?
            } else {
                session.legacy(&build).await?
            };
            if let Some(cause) = wire::failure(&info) {
                return Err(format!("MongoDB refused buildInfo: {cause}"));
            }
            let version = info
                .str("version")
                .ok_or_else(|| format!("{endpoint} did not announce a MongoDB version"))?
                .to_owned();
            Ok((hello, version))
        })
        .await
        .map_err(|_| Error::Timeout)?
        .map_err(Error::Detail)?;
        let label = compatibility
            .speaks
            .first()
            .ok_or(Error::Protocol)?
            .label
            .clone();
        self.peers = vec![PeerVersion {
            label,
            version: Some(version.clone()),
        }];
        if compatibility.check_peer(&self.peers).is_err() {
            // The host refuses this announcement with both versions; send nothing to it.
            return Ok(());
        }
        let wire_version = hello.int("maxWireVersion").unwrap_or(0);
        if wire_version < 6 {
            return Err(Error::Detail(format!(
                "MongoDB server {version} has wire version {wire_version}; OP_MSG needs 6 or later"
            )));
        }
        let writable = hello
            .bool("isWritablePrimary")
            .or_else(|| hello.bool("ismaster"));
        if writable != Some(true) {
            return Err(Error::Detail(format!(
                "MongoDB server {endpoint} is not a writable primary; point the destination at the primary or a mongos"
            )));
        }
        let limit = |name: &str, default: usize| {
            hello
                .int(name)
                .and_then(|value| usize::try_from(value).ok())
                .filter(|value| *value > 0)
                .unwrap_or(default)
        };
        session.limits = Limits {
            max_bson: limit("maxBsonObjectSize", 16 * 1024 * 1024),
            max_message: limit("maxMessageSizeBytes", 48_000_000),
            max_batch: limit("maxWriteBatchSize", 100_000),
        };
        if scram {
            let secret = |field: &str| {
                credentials
                    .get(field)
                    .map(|value| value.expose())
                    .ok_or_else(|| Error::Detail(format!("The {field} reference did not resolve")))
            };
            let source = value(settings, "auth_source").to_owned();
            let (username, password) = (secret("username")?, secret("password")?);
            timeout(wait, session.login(&source, username, password))
                .await
                .map_err(|_| Error::Timeout)?
                .map_err(Error::Detail)?;
        }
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
        match timeout_at(deadline, session.insert(&envelopes)).await {
            Ok(Ok(())) => Ok(through),
            Ok(Err(Failure::Refused(cause))) => Err(Error::Detail(cause)),
            Ok(Err(Failure::Broken(cause))) => {
                self.session = None;
                Err(Error::Detail(cause))
            }
            Err(_) => {
                // A reply may be half read; the next open starts a clean connection.
                self.session = None;
                Err(Error::Timeout)
            }
        }
    }
    async fn maintain(&mut self) -> Result<(), Error> {
        let Some(session) = self.session.as_mut() else {
            return Ok(());
        };
        // MongoDB never speaks unasked: readable bytes or an end of stream while idle
        // mean the connection is gone or out of step.
        let failure = match timeout(Duration::ZERO, session.reader.fill_buf()).await {
            Err(_) => return Ok(()),
            Ok(Ok([])) => "MongoDB connection closed by the server".to_owned(),
            Ok(Ok(_)) => "MongoDB sent a message nobody asked for".to_owned(),
            Ok(Err(e)) => format!("MongoDB connection failed: {e}"),
        };
        self.session = None;
        Err(Error::Detail(failure))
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
