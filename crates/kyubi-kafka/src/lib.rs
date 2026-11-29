//! Kafka lives entirely inside this installed destination package.
use async_trait::async_trait;
use futures_util::{StreamExt, stream::FuturesOrdered};
use kyubi_adapter_contract::{
    adapter_sink::{DeliveryPolicy, MappingRow},
    connection_setup::{SetupAdapter, SetupDraft},
};
use kyubi_core::{Envelope, LogId, Record, SeqId};
use kyubi_credentials::CredentialValues;
use kyubi_sink_process::{Error, server::Backend};
/// A cap well inside librdkafka's accepted range for `queue.buffering.max.messages`; the
/// window and the request size keep the queue far below it.
const LOCAL_QUEUE_RECORDS: usize = 10_000_000;
use rdkafka::{
    ClientConfig, ClientContext,
    config::RDKafkaLogLevel,
    error::{KafkaError, RDKafkaErrorCode},
    message::{Header, OwnedHeaders},
    producer::{FutureProducer, FutureRecord, Producer as _},
};

/// Package-owned far-side declarations.
pub fn compatibility() -> Result<kyubi_adapter_contract::adapter_versions::Compatibility, String> {
    kyubi_sink_process::data::json(
        "versions.json",
        include_str!("../../../connectors/native-kafka/versions.json"),
    )
    .map_err(|_| "Invalid package version declarations".into())
}
/// Package-owned delivery policy, used by the artifact and its emitted manifest.
pub fn policy() -> Result<DeliveryPolicy, String> {
    kyubi_sink_process::data::toml(
        "delivery.toml",
        include_str!("../../../connectors/native-kafka/delivery.toml"),
    )
    .map_err(|_| "Invalid package delivery settings".into())
}
/// Package-owned setup descriptor.
pub fn declaration() -> Result<SetupAdapter, String> {
    kyubi_sink_process::data::toml(
        "setup.toml",
        include_str!("../../../connectors/native-kafka/setup.toml"),
    )
    .map(|setup| compatibility().map(|v| v.setup(setup)))
    .map_err(|_| "Invalid package setup declaration".to_owned())?
    .map_err(|_| "Invalid package setup declaration".into())
}
/// Emit exact immutable installation metadata.
pub fn manifest(
    artifact: String,
    hash: String,
    bytes: u64,
) -> Result<kyubi_adapter_contract::adapter::AdapterManifest, String> {
    let mut manifest = kyubi_sink_process::package::manifest(
        kyubi_sink_process::package::NativeArtifact {
            file: kyubi_adapter_contract::adapter::PackageFile {
                path: artifact,
                sha256: hash,
                bytes,
            },
            version: env!("CARGO_PKG_VERSION").into(),
        },
        declaration()?,
        policy()?,
        kyubi_sink_process::data::toml(
            "rating.toml",
            include_str!("../../../connectors/native-kafka/rating.toml"),
        )
        .map_err(|_| "Invalid reference rating")?,
        credentials()?,
        vec!["kafka".into()],
        compatibility()?,
    )?;
    kyubi_sink_context::enable(&mut manifest)?;
    // It writes a reading from the signed contract's lines the host sends with every batch:
    // the JSON body its edge schema describes (context/edge/kafka-json.toml).
    kyubi_sink_process::package::enable_mapped(&mut manifest)?;
    kyubi_sink_process::package::enable_window(&mut manifest)?;
    kyubi_sink_process::package::enable_preview(&mut manifest)?;
    // It answers "describe yourself": the topic is there for this login; its records are its
    // own (no schema registry is read yet), so their fields are shown unchecked.
    kyubi_sink_process::package::enable_describe(&mut manifest)?;
    Ok(manifest)
}
/// Callback diagnostics are not logged. Typed failures cross only the redacted reply.
#[derive(Clone, Default)]
pub struct QuietContext(std::sync::Arc<std::sync::Mutex<Option<String>>>);
impl QuietContext {
    fn failure(&self, fallback: impl std::fmt::Display) -> Error {
        Error::Detail(
            self.0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone()
                .unwrap_or_else(|| fallback.to_string()),
        )
    }
}
impl ClientContext for QuietContext {
    fn log(&self, _level: RDKafkaLogLevel, _facility: &str, _message: &str) {}
    fn error(&self, error: KafkaError, _reason: &str) {
        *self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(error.to_string());
    }
}
/// One owned idempotent producer; no shared mutable session between destinations.
pub struct Producer {
    producer: Option<FutureProducer<QuietContext>>,
    topic: String,
    log: Option<LogId>,
    policy: DeliveryPolicy,
    /// Unconfirmed messages on the wire: the package's number until the host sends its own.
    window: std::num::NonZeroUsize,
    context_layout: Option<kyubi_sink_context::publication::Layout>,
    /// The readings layout (`layout` setting), reshaped by the signed lines into the JSON body
    /// the edge schema describes (context/edge/kafka-json.toml).
    reading_layout: Option<kyubi_sql_sink::layout::Layout>,
    /// The `layout` setting's value: the format a body written with no signed lines is in.
    layout_name: String,
    /// The signed contract's lines the next delivery is written from (the host sends them with
    /// every batch).
    lines: Vec<kyubi_adapter_contract::adapter_sink::MappedLine>,
    /// The readings layout reshaped by `lines`, made once when the lines or the layout change,
    /// never per message; or why the lines cannot shape it, refused at the next delivery.
    readings: Option<Result<kyubi_sql_sink::layout::Layout, String>>,
    /// The edge schema's `id@version`, the `kyubi-format` of a body written from signed lines;
    /// read once at open.
    edge_format: String,
    /// The largest message this output sends, counted as Kafka counts it (`connection.toml`); a
    /// bigger one is refused.
    max_message_bytes: usize,
    /// What Kafka adds to a message beyond its key, headers and body (`connection.toml`).
    overhead: Overhead,
    /// The site's signed name for readable rows (`site`).
    site_name: Option<String>,
    /// Bound for one topic metadata lookup, fixed at Open.
    metadata_timeout: std::time::Duration,
    /// The broker has the context stream topic; checked once per session, before first use.
    context_ready: bool,
    /// The native client's last error, shared with its callbacks.
    diagnostics: QuietContext,
    /// Bytes of a binary record "Will send" shows in hex (`connection.toml`).
    preview_bytes: usize,
}
impl Producer {
    /// Capture the same budgets emitted in the package manifest.
    pub fn new(policy: DeliveryPolicy) -> Self {
        Self {
            producer: None,
            topic: String::new(),
            log: None,
            window: policy.in_flight,
            policy,
            context_layout: None,
            reading_layout: None,
            layout_name: String::new(),
            lines: Vec::new(),
            readings: None,
            edge_format: String::new(),
            max_message_bytes: 0,
            overhead: Overhead::default(),
            site_name: None,
            metadata_timeout: std::time::Duration::ZERO,
            context_ready: false,
            diagnostics: QuietContext::default(),
            preview_bytes: 0,
        }
    }
    fn config(
        &self,
        settings: &SetupDraft,
        credentials: &CredentialValues,
    ) -> Result<ClientConfig, Error> {
        validate_settings(settings)?;
        let value = |name: &str| settings.values.get(name).map(String::as_str).unwrap_or("");
        let brokers = value("brokers");
        let mut config = ClientConfig::new();
        config
            .set("bootstrap.servers", brokers)
            .set("security.protocol", value("security_protocol"))
            .set("enable.idempotence", "true")
            .set("acks", "all")
            .set("message.timeout.ms", self.policy.ack_timeout_ms.to_string())
            .set("retry.backoff.ms", self.policy.retry_ms.to_string())
            .set("retry.backoff.max.ms", self.policy.retry_ms.to_string())
            .set("request.timeout.ms", self.policy.ack_timeout_ms.to_string())
            // The host's window bounds what waits in the local queue, and it can grow past
            // the package's starting number. A request of N bytes never holds more than N
            // records, so the queue never holds more than one request either way.
            .set(
                "queue.buffering.max.messages",
                self.policy
                    .request_bytes
                    .get()
                    .min(LOCAL_QUEUE_RECORDS)
                    .to_string(),
            );
        // librdkafka's protocol-defined idempotence ceiling is five in-flight requests.
        config.set("max.in.flight.requests.per.connection", "5");
        if !value("ca_file").is_empty() {
            if !std::path::Path::new(value("ca_file")).is_absolute() {
                return Err(Error::Protocol);
            }
            config.set("ssl.ca.location", value("ca_file"));
        }
        if value("security_protocol").starts_with("sasl_") {
            if !matches!(
                value("sasl_mechanism"),
                "PLAIN" | "SCRAM-SHA-256" | "SCRAM-SHA-512"
            ) {
                return Err(Error::Protocol);
            }
            config.set("sasl.mechanism", value("sasl_mechanism"));
            for (field, key) in [("username", "sasl.username"), ("password", "sasl.password")] {
                config.set(key, credentials.get(field).ok_or(Error::Protocol)?.expose());
            }
        } else if !credentials.is_empty() {
            return Err(Error::Protocol);
        }
        Ok(config)
    }
}
#[async_trait]
impl Backend for Producer {
    async fn arrived(
        &mut self,
        _limit: std::num::NonZeroUsize,
        _after: Option<String>,
    ) -> Result<
        (
            Vec<kyubi_adapter_contract::adapter_sink::ArrivedItem>,
            Option<String>,
        ),
        Error,
    > {
        Err(Error::Detail(
            "this Kafka output does not read its topic back; read it with a consumer of the topic"
                .into(),
        ))
    }
    async fn preview(
        &mut self,
        envelopes: Vec<Envelope>,
        lines: Vec<kyubi_adapter_contract::adapter_sink::MappedLine>,
        limit: std::num::NonZeroUsize,
    ) -> Result<(Vec<kyubi_adapter_contract::adapter_sink::PreviewItem>, u64), Error> {
        // The records the delivery would produce, by its own encoder; nothing is produced.
        let log = self.log.as_ref().ok_or(Error::Protocol)?.to_string();
        // Written under the lines asked about, as a delivery under them would write it.
        let readings = kyubi_sql_sink::mapped::apply(
            self.reading_layout.as_ref().ok_or(Error::Protocol)?,
            &lines,
        )?;
        let records = self.records(&envelopes, &readings, &self.format_of(&lines))?;
        let more = records.len().saturating_sub(limit.get());
        let items = records
            .iter()
            .rev()
            .take(limit.get())
            .map(|m| {
                let mut pieces = Vec::new();
                let head = m
                    .headers(&log)
                    .iter()
                    .fold(format!("key {}\n", m.key), |head, (key, value)| {
                        format!("{head}header {key}: {value}\n")
                    });
                kyubi_sink_process::preview::push(&mut pieces, head);
                pieces.extend(kyubi_sink_process::preview::body(
                    &m.body,
                    &lines,
                    self.preview_bytes,
                ));
                kyubi_sink_process::preview::item(format!("topic {}", m.topic), pieces)
            })
            .collect();
        Ok((items, u64::try_from(more).unwrap_or(u64::MAX)))
    }
    fn speaks(&self) -> Vec<kyubi_adapter_contract::adapter_versions::PeerVersion> {
        kyubi_sink_context::speaks()
    }
    /// (a) The topic is there, with partitions, and this login may see it (a refusal comes
    /// back as the topic's own error). (b) Its records are this output's own: it writes from the
    /// contract's lines, so a mapped field is answered (as unchecked) where the body the next
    /// delivery writes, the readings layout reshaped by those lines, carries that part under
    /// that path; lines that cannot shape a body are refused with the reason.
    async fn describe(
        &mut self,
        only: Vec<String>,
    ) -> Result<Vec<kyubi_adapter_contract::adapter_sink::DescribedField>, Error> {
        self.require_topic(self.topic.clone(), |topic| {
            format!("topic {topic} does not exist, or this login cannot see it")
        })
        .await?;
        let readings = match self.readings.as_ref().ok_or(Error::Protocol)? {
            Ok(readings) => readings,
            Err(why) => return Err(Error::Detail(why.clone())),
        };
        let emitted = kyubi_sql_sink::mapped::emitted(readings)?;
        Ok(
            kyubi_adapter_contract::adapter_sink::asked(&self.lines, &only)
                .filter(|l| emitted.contains(&(l.part.clone(), l.field.clone())))
                .map(|l| {
                    kyubi_adapter_contract::adapter_sink::DescribedField::self_made(l.field.clone())
                })
                .collect(),
        )
    }
    fn window(&mut self, in_flight: std::num::NonZeroUsize) -> std::num::NonZeroUsize {
        self.window = in_flight;
        in_flight
    }
    fn peer_versions(&self) -> Vec<kyubi_adapter_contract::adapter_versions::PeerVersion> {
        compatibility().map(|v| v.unannounced()).unwrap_or_default()
    }
    async fn validate(&mut self, settings: SetupDraft) -> Result<(), Error> {
        validate_settings(&settings)?;
        kyubi_sql_sink::layout::Layout::selected(&settings)?;
        Ok(())
    }
    fn lines(&mut self, lines: Vec<kyubi_adapter_contract::adapter_sink::MappedLine>) {
        // The host sends the lines with every batch: reshape only when they change.
        if lines == self.lines && self.readings.is_some() {
            return;
        }
        self.lines = lines;
        self.reshape();
    }
    async fn open(
        &mut self,
        log: LogId,
        settings: SetupDraft,
        _mappings: Vec<MappingRow>,
        credentials: CredentialValues,
    ) -> Result<(), Error> {
        let config = self.config(&settings, &credentials)?;
        self.topic = settings
            .values
            .get("topic")
            .cloned()
            .ok_or(Error::Protocol)?;
        let context = QuietContext::default();
        self.diagnostics = context.clone();
        self.producer = Some(
            config
                .create_with_context(context)
                .map_err(|error| Error::Detail(error.to_string()))?,
        );
        let connection = ConnectionPolicy::load(include_str!(
            "../../../connectors/native-kafka/connection.toml"
        ))?;
        // The metadata attempt uses at most half the enclosing exchange so its
        // own failure can be returned before the host's confirmation deadline.
        self.metadata_timeout = std::time::Duration::from_millis(
            connection
                .metadata_timeout_ms
                .get()
                .min(self.policy.ack_timeout_ms.get().div_ceil(2)),
        );
        self.preview_bytes = connection.preview_bytes.get();
        self.max_message_bytes = connection.max_message_bytes.get();
        self.overhead = Overhead {
            record: connection.record_overhead_bytes.get(),
            header: connection.header_overhead_bytes.get(),
        };
        self.context_ready = false;
        self.require_topic(self.topic.clone(), |_| {
            "destination topic is missing".into()
        })
        .await?;
        self.context_layout = Some(kyubi_sink_context::publication::Layout::load(
            "layout.toml",
        )?);
        self.edge_format = readings_format()?;
        self.reading_layout = Some(kyubi_sql_sink::layout::Layout::selected(&settings)?);
        self.layout_name = settings.values.get("layout").cloned().unwrap_or_default();
        self.reshape();
        self.site_name = kyubi_sql_sink::site_name();
        self.log = Some(log);
        Ok(())
    }
    async fn deliver(&mut self, envelopes: Vec<Envelope>) -> Result<SeqId, Error> {
        if !self.context_ready
            && envelopes.iter().any(|e| {
                <kyubi_context_contract::context_rows::Snapshot as kyubi_core::RecordKind>::is(
                    &e.record().kind(),
                )
            })
        {
            // A topic the broker does not have never confirms: fail before sending any record.
            let stream = self
                .context_layout
                .as_ref()
                .ok_or(Error::Protocol)?
                .stream
                .clone();
            self.require_topic(stream, |stream| {
                format!(
                    "context topic `{stream}` is missing on the broker; create it beside the evidence topic"
                )
            })
            .await?;
            self.context_ready = true;
        }
        let producer = self.producer.as_ref().ok_or(Error::Protocol)?;
        let through = envelopes.last().ok_or(Error::Protocol)?.id();
        let log = self.log.as_ref().ok_or(Error::Protocol)?;
        let log_identity = log.to_string();
        // Enqueue in source order, then retire confirmations in that same order.
        // Delivery futures own their native message; awaiting one does not stall
        // the other messages already admitted into this bounded window.
        let readings = match self.readings.as_ref().ok_or(Error::Protocol)? {
            Ok(readings) => readings,
            Err(why) => return Err(Error::Detail(why.clone())),
        };
        let records = self.records(&envelopes, readings, &self.format_of(&self.lines))?;
        deliver_window(records, &self.policy, self.window, |m| {
            let headers =
                m.headers(&log_identity)
                    .iter()
                    .fold(OwnedHeaders::new(), |all, (key, value)| {
                        all.insert(Header {
                            key,
                            value: Some(value.as_str()),
                        })
                    });
            producer
                .send_result(
                    FutureRecord::to(&m.topic)
                        .key(&m.key)
                        .payload(&m.body)
                        .headers(headers),
                )
                .map(|delivery| async move {
                    delivery
                        .await
                        .map_err(|error| Error::Detail(error.to_string()))?
                        .map(|_| ())
                        .map_err(|(error, _)| Error::Detail(error.to_string()))
                })
                .map_err(|(error, _)| {
                    let full = matches!(
                        error,
                        KafkaError::MessageProduction(RDKafkaErrorCode::QueueFull)
                    );
                    (Error::Detail(error.to_string()), full)
                })
        })
        .await?;
        Ok(through)
    }
    async fn close(&mut self) -> Result<(), Error> {
        self.producer = None;
        self.log = None;
        self.context_ready = false;
        Ok(())
    }
}
impl Producer {
    /// The readings layout reshaped by the current lines (once per change), or why it cannot be.
    fn reshape(&mut self) {
        self.readings = self.reading_layout.as_ref().map(|layout| {
            kyubi_sql_sink::mapped::apply(layout, &self.lines)
                .map_err(|e| format!("the signed mapping cannot shape this output's messages: {e}"))
        });
    }
    /// The `kyubi-format` of a readings body written under `lines`: the edge schema's
    /// `id@version` when written from signed lines, else the readings layout that wrote it
    /// (`layout:<name>`), never a format the body is not in.
    fn format_of(&self, lines: &[kyubi_adapter_contract::adapter_sink::MappedLine]) -> String {
        if lines.is_empty() {
            format!("layout:{}", self.layout_name)
        } else {
            self.edge_format.clone()
        }
    }
    /// What a delivery of `envelopes` sends, in order, readings written by `readings` in
    /// `format`. One encoder for delivering and for "Will send".
    fn records(
        &self,
        envelopes: &[Envelope],
        readings: &kyubi_sql_sink::layout::Layout,
        format: &str,
    ) -> Result<Vec<Message>, Error> {
        let log = self.log.as_ref().ok_or(Error::Protocol)?;
        let log_identity = log.to_string();
        let mut records = Vec::new();
        for envelope in envelopes {
            if <kyubi_context_contract::context_rows::Snapshot as kyubi_core::RecordKind>::is(
                &envelope.record().kind(),
            ) {
                let layout = self.context_layout.as_ref().ok_or(Error::Protocol)?;
                records.extend(layout.messages(log, envelope)?.into_iter().map(
                    |(key, _, body)| Message {
                        topic: layout.stream.clone(),
                        key,
                        body,
                        position: envelope.id().get(),
                        hash: envelope.hash().to_string(),
                        format: context_format(),
                    },
                ));
            } else {
                records.push(reading(
                    readings,
                    format,
                    log,
                    self.site_name.as_deref(),
                    &self.topic,
                    envelope,
                )?);
            }
        }
        if let Some((m, size)) = records
            .iter()
            .map(|m| (m, m.size(&log_identity, self.overhead)))
            .find(|(_, size)| *size > self.max_message_bytes)
        {
            return Err(Error::Detail(format!(
                "the message for record {} is {size} bytes with its key and headers, more than \
                 this output sends ({} bytes, connection.toml max_message_bytes)",
                m.position, self.max_message_bytes
            )));
        }
        Ok(records)
    }
    /// The broker has `topic` without error; `missing` words the cause when it does not.
    async fn require_topic(
        &self,
        topic: String,
        missing: impl FnOnce(&str) -> String + Send + 'static,
    ) -> Result<(), Error> {
        let producer = self.producer.as_ref().ok_or(Error::Protocol)?.clone();
        let diagnostics = self.diagnostics.clone();
        let timeout = self.metadata_timeout;
        tokio::task::spawn_blocking(move || {
            let metadata = producer
                .client()
                .fetch_metadata(Some(&topic), timeout)
                .map_err(|error| diagnostics.failure(error))?;
            let missing = missing(&topic);
            let Some(found) = metadata.topics().iter().find(|item| item.name() == topic) else {
                return Err(Error::Detail(missing));
            };
            if let Some(error) = found.error() {
                return Err(Error::Detail(format!("{error:?}: {missing}")));
            }
            if found.partitions().is_empty() {
                return Err(Error::Detail(format!("{missing}: it has no partitions")));
            }
            Ok::<_, Error>(())
        })
        .await
        .map_err(|error| Error::Detail(error.to_string()))?
    }
}

/// The format a readings body is written in, sent as the `kyubi-format` header: the edge schema
/// this output's card names and its version (`kafka-json@2`), read from that schema itself, so a
/// consumer tells bodies apart and a new version is never mistaken for the old one.
///
/// # Errors
/// The edge schema does not read.
pub fn readings_format() -> Result<String, Error> {
    #[derive(serde::Deserialize)]
    struct Card {
        edge_schema: String,
    }
    #[derive(serde::Deserialize)]
    struct Edge {
        id: String,
        version: u32,
    }
    let card: Card = toml::from_str(include_str!("../../../connectors/native-kafka/card.toml"))
        .map_err(|e| Error::Detail(format!("package card: {e}")))?;
    let edge: Edge = toml::from_str(include_str!("../../../context/edge/kafka-json.toml"))
        .map_err(|e| Error::Detail(format!("edge schema: {e}")))?;
    if edge.id != card.edge_schema {
        return Err(Error::Detail(format!(
            "the card names edge schema {}, the package reads {}",
            card.edge_schema, edge.id
        )));
    }
    Ok(format!("{}@{}", edge.id, edge.version))
}

/// The format a context message is written in (`kyubi-format`): the context capability's own
/// name and version.
fn context_format() -> String {
    kyubi_sink_context::speaks()
        .first()
        .map(|v| match &v.version {
            Some(version) => format!("{}@{version}", v.label),
            None => v.label.clone(),
        })
        .unwrap_or_default()
}

/// The package's own `connection.toml`. Every number is counted against a real message or a
/// real deadline, so a zero is refused when the file is read, never taken as "nothing".
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ConnectionPolicy {
    metadata_timeout_ms: std::num::NonZeroU64,
    preview_bytes: std::num::NonZeroUsize,
    max_message_bytes: std::num::NonZeroUsize,
    record_overhead_bytes: std::num::NonZeroUsize,
    header_overhead_bytes: std::num::NonZeroUsize,
}
impl ConnectionPolicy {
    /// Read through the package data path (`connection.toml`), `default` when none is selected.
    fn load(default: &str) -> Result<Self, Error> {
        kyubi_sink_process::data::toml("connection.toml", default).map_err(Error::Detail)
    }
}
/// What Kafka adds to a message beyond its key, headers and body, in bytes (`connection.toml`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Overhead {
    /// Once per message (its batch header and record fields).
    pub record: usize,
    /// Once per header (its key and value lengths).
    pub header: usize,
}

/// One message a delivery sends: where, its key, its body, the format it is written in, and the
/// sealed record it carries (position and hash, sent as headers so a consumer can check it
/// against the log).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    /// The topic.
    pub topic: String,
    /// The key: the reading's point (its channel), or the log for a record with no point.
    pub key: String,
    /// The body.
    pub body: Vec<u8>,
    /// The sealed record's position in the log.
    pub position: u64,
    /// The sealed record's hash.
    pub hash: String,
    /// The format the body is written in (`kyubi-format` header).
    pub format: String,
}

impl Message {
    /// The headers it is sent with, in order: the log it came from (`log`), the sealed record's
    /// position and hash, and the body's format. Delivery, "Will send" and the size cap use
    /// these.
    #[must_use]
    pub fn headers(&self, log: &str) -> [(&'static str, String); 4] {
        [
            ("kyubi-log", log.to_owned()),
            ("kyubi-position", self.position.to_string()),
            ("kyubi-hash", self.hash.clone()),
            ("kyubi-format", self.format.clone()),
        ]
    }
    /// Its size as Kafka counts it against a message limit: key, header keys and values, body,
    /// and Kafka's own record and header fields (`overhead`).
    #[must_use]
    pub fn size(&self, log: &str, overhead: Overhead) -> usize {
        self.key.len()
            + self.body.len()
            + overhead.record
            + self
                .headers(log)
                .iter()
                .map(|(key, value)| key.len() + value.len() + overhead.header)
                .sum::<usize>()
    }
}

/// The message a reading (or any non-context record) is sent as: the JSON body the readings
/// layout writes under the signed lines (`readings` is already reshaped by them), the body its
/// edge schema describes, in `format`. Delivery and "Will send" use this one encoder.
///
/// # Errors
/// The record is not one a readable row is made from, or the layout refuses it.
pub fn reading(
    readings: &kyubi_sql_sink::layout::Layout,
    format: &str,
    log: &LogId,
    site_name: Option<&str>,
    topic: &str,
    envelope: &Envelope,
) -> Result<Message, Error> {
    let key = match envelope.record() {
        Record::RawPayload(value) => value.channel.id().to_string(),
        Record::DataGap(gap) => gap.channel.to_string(),
        _ => log.to_string(),
    };
    let row = kyubi_sql_sink::Row::from_envelope(log, envelope)
        .map_err(|e| Error::Detail(e.to_string()))?
        .named(site_name);
    let body = serde_json::to_vec(&readings.object(&row, &log.to_string(), true)?)
        .map_err(|e| Error::Detail(e.to_string()))?;
    Ok(Message {
        topic: topic.to_owned(),
        key,
        body,
        position: envelope.id().get(),
        hash: envelope.hash().to_string(),
        format: format.to_owned(),
    })
}

// One window, with admission retried before advancing to the next record. The
// native callback may wake its delivery future before releasing the queue slot.
async fn deliver_window<T, F, D>(
    records: impl IntoIterator<Item = T>,
    policy: &DeliveryPolicy,
    window: std::num::NonZeroUsize,
    mut enqueue: F,
) -> Result<(), Error>
where
    F: FnMut(&T) -> Result<D, (Error, bool)>,
    D: std::future::Future<Output = Result<(), Error>>,
{
    use std::time::Duration;
    use tokio::time::{Instant, sleep_until};
    // Leave half the enclosing exchange for reporting the native cause to the host.
    let deadline = Instant::now() + Duration::from_millis(policy.ack_timeout_ms.get().div_ceil(2));
    let retry = Duration::from_millis(policy.idle_ms.get());
    let mut pending = FuturesOrdered::new();
    for record in records {
        let delivery = loop {
            match enqueue(&record) {
                Ok(delivery) => break delivery,
                Err((cause, true)) => {
                    if Instant::now() >= deadline {
                        return Err(cause);
                    }
                    sleep_until((Instant::now() + retry).min(deadline)).await;
                }
                Err((cause, false)) => return Err(cause),
            }
        };
        pending.push_back(delivery);
        if pending.len() >= window.get() {
            pending.next().await.ok_or(Error::Protocol)??;
        }
    }
    while let Some(delivery) = pending.next().await {
        delivery?;
    }
    Ok(())
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct CredentialMetadata {
    credentials: Vec<kyubi_credentials::CredentialDeclaration>,
}
fn credentials() -> Result<Vec<kyubi_credentials::CredentialDeclaration>, String> {
    kyubi_sink_process::data::toml::<CredentialMetadata>(
        "credentials.toml",
        include_str!("../../../connectors/native-kafka/credentials.toml"),
    )
    .map(|metadata| metadata.credentials)
    .map_err(|_| "Invalid credential declaration".into())
}

fn validate_settings(settings: &SetupDraft) -> Result<(), Error> {
    declaration()
        .map_err(|_| Error::Protocol)?
        .validate_draft_details(settings)
        .map_err(|_| Error::Protocol)?;
    let value = |name: &str| settings.values.get(name).map(String::as_str).unwrap_or("");
    let brokers = value("brokers");
    if brokers.split(',').any(|broker| {
        broker.is_empty()
            || broker.contains(['@', '/', '\\'])
            || broker.chars().any(char::is_whitespace)
    }) {
        return Err(Error::Protocol);
    }
    let layout = kyubi_sink_context::publication::Layout::load("layout.toml")?;
    let descriptor = declaration().map_err(Error::Detail)?;
    let limit = descriptor
        .fields
        .iter()
        .find(|f| f.id == "topic")
        .ok_or(Error::Protocol)?
        .max_bytes
        .get();
    for topic in [value("topic"), layout.stream.as_str()] {
        if topic.len() > limit {
            return Err(Error::Protocol);
        }
        if topic.is_empty()
            || !topic
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
            || matches!(topic, "." | "..")
        {
            return Err(Error::Protocol);
        }
    }
    if layout.stream == value("topic") {
        return Err(Error::Detail(
            "Context stream must be separate from the sealed evidence topic".into(),
        ));
    }

    if !value("ca_file").is_empty() && !std::path::Path::new(value("ca_file")).is_absolute() {
        return Err(Error::Protocol);
    }
    if value("security_protocol").starts_with("sasl_") {
        if !matches!(
            value("sasl_mechanism"),
            "PLAIN" | "SCRAM-SHA-256" | "SCRAM-SHA-512"
        ) || value("username").is_empty()
            || value("password").is_empty()
        {
            return Err(Error::Protocol);
        }
    } else if !value("username").is_empty() || !value("password").is_empty() {
        return Err(Error::Protocol);
    }
    Ok(())
}

#[cfg(feature = "test-support")]
pub mod testing;
#[cfg(test)]
mod tests;
