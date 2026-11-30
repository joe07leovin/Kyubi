//! Kafka lives entirely inside this installed destination package.
use async_trait::async_trait;
use futures_util::{StreamExt, stream::FuturesOrdered};
use kyubi_adapter_contract::{
    adapter_sink::{DeliveryPolicy, MappingRow},
    connection_setup::{SetupAdapter, SetupDraft},
};
use kyubi_core::{Envelope, LogId, SeqId};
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
    // Every record goes out as the message its write profile writes (the CLR output layer);
    // the signed lines say which of its fields the contract maps, they never reshape it.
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
    /// The context stream's topic (`layout.toml`), beside the readings topic.
    context_stream: String,
    /// The output's writer: the write profile its `format` setting names, addressed by the
    /// package's `addressing.toml` bound to its topics; the only place a message is built.
    writer: Option<kyubi_clr::writer::Writer>,
    /// The signed contract's lines (the host sends them with every batch), for describe.
    lines: Vec<kyubi_adapter_contract::adapter_sink::MappedLine>,
    /// The largest message this output sends, counted as Kafka counts it (`connection.toml`); a
    /// bigger one is refused.
    max_message_bytes: usize,
    /// What Kafka adds to a message beyond its key, headers and body (`connection.toml`).
    overhead: Overhead,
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
            context_stream: String::new(),
            writer: None,
            lines: Vec::new(),
            max_message_bytes: 0,
            overhead: Overhead::default(),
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
        // The records the delivery would produce, by its own writer; nothing is produced and
        // the writer's reader is left as it was.
        let (records, not_sent) = self.records(&envelopes)?;
        let more = (records.len() + not_sent.len()).saturating_sub(limit.get());
        // A record the format declares not sent is shown as such, with why: never hidden.
        let declared = not_sent.iter().map(|n| {
            (
                n.at,
                kyubi_sink_process::preview::declared(n.at.get(), &n.kind, &n.why),
            )
        });
        let mut items: Vec<_> = declared
            .chain(records.iter().map(|(at, m)| {
                let mut pieces = Vec::new();
                let head = m.audit().headers().iter().fold(
                    format!("key {}\n", m.key().unwrap_or_default()),
                    |head, (key, value)| format!("{head}header {key}: {value}\n"),
                );
                kyubi_sink_process::preview::push(&mut pieces, head);
                pieces.extend(kyubi_sink_process::preview::body(
                    m.bytes(),
                    &lines,
                    self.preview_bytes,
                ));
                for loss in m.losses() {
                    kyubi_sink_process::preview::push(
                        &mut pieces,
                        format!("\nno value for {}: {}", loss.field, loss.reason),
                    );
                }
                (
                    *at,
                    kyubi_sink_process::preview::item(
                        format!("topic {}", m.topic().join("")),
                        pieces,
                    ),
                )
            }))
            .collect();
        // Newest first, in log order.
        items.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
        let items = items
            .into_iter()
            .take(limit.get())
            .map(|(_, i)| i)
            .collect();
        Ok((items, u64::try_from(more).unwrap_or(u64::MAX)))
    }
    fn speaks(&self) -> Vec<kyubi_adapter_contract::adapter_versions::PeerVersion> {
        kyubi_sink_context::speaks()
    }
    /// (a) The topic is there, with partitions, and this login may see it (a refusal comes
    /// back as the topic's own error). (b) Its records are this output's own: a mapped field is
    /// answered (as unchecked) where its write profile writes that field
    /// (`kyubi_clr::writer::Writer::answered`, the one answer for every output).
    async fn describe(
        &mut self,
        only: Vec<String>,
    ) -> Result<Vec<kyubi_adapter_contract::adapter_sink::DescribedField>, Error> {
        self.require_topic(self.topic.clone(), |topic| {
            format!("topic {topic} does not exist, or this login cannot see it")
        })
        .await?;
        let writer = self.writer.as_ref().ok_or(Error::Protocol)?;
        Ok(writer
            .answered(kyubi_adapter_contract::adapter_sink::asked(
                &self.lines,
                &only,
            ))
            .into_iter()
            .map(|l| {
                kyubi_adapter_contract::adapter_sink::DescribedField::self_made(l.field.clone())
            })
            .collect())
    }
    fn window(&mut self, in_flight: std::num::NonZeroUsize) -> std::num::NonZeroUsize {
        self.window = in_flight;
        in_flight
    }
    fn peer_versions(&self) -> Vec<kyubi_adapter_contract::adapter_versions::PeerVersion> {
        compatibility().map(|v| v.unannounced()).unwrap_or_default()
    }
    async fn validate(&mut self, settings: SetupDraft) -> Result<(), Error> {
        validate_settings(&settings)
    }
    fn lines(&mut self, lines: Vec<kyubi_adapter_contract::adapter_sink::MappedLine>) {
        self.lines = lines;
    }
    fn contract(&mut self, contract: Option<String>) {
        if let Some(writer) = self.writer.as_mut() {
            writer.contract(contract.as_deref());
        }
    }
    fn resume(&mut self, in_force: Envelope) {
        if let Some(writer) = self.writer.as_mut() {
            writer.resume(&in_force);
        }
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
        self.context_stream = kyubi_sink_context::publication::Layout::load("layout.toml")?.stream;
        let mut writer = writer(&settings, &self.context_stream)?;
        writer.open(log.clone());
        self.writer = Some(writer);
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
            self.require_topic(self.context_stream.clone(), |stream| {
                format!(
                    "context topic `{stream}` is missing on the broker; create it beside the evidence topic"
                )
            })
            .await?;
            self.context_ready = true;
        }
        let producer = self.producer.as_ref().ok_or(Error::Protocol)?;
        let through = envelopes.last().ok_or(Error::Protocol)?.id();
        let batch = self.sized(&envelopes)?;
        // Enqueue in source order, then retire confirmations in that same order.
        // Delivery futures own their native message; awaiting one does not stall
        // the other messages already admitted into this bounded window.
        deliver_window(&batch.items, &self.policy, self.window, |(_, m)| {
            let headers =
                m.audit()
                    .headers()
                    .iter()
                    .fold(OwnedHeaders::new(), |all, (key, value)| {
                        all.insert(Header {
                            key,
                            value: Some(value.as_str()),
                        })
                    });
            let topic = m.topic().first().map_or("", String::as_str);
            let mut record = FutureRecord::to(topic).payload(m.bytes()).headers(headers);
            if let Some(key) = m.key() {
                record = record.key(key);
            }
            producer
                .send_result(record)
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
        let refused = batch.refused.clone();
        if let Some(writer) = self.writer.as_mut() {
            writer.commit(&batch);
        }
        // Every record before a refused one is confirmed; the refused one is the host's to set
        // aside, with the writer's reason.
        match refused {
            Some((at, reason)) => Err(Error::Refused { at, reason }),
            None => Ok(through),
        }
    }
    /// What the batches this writer committed were written without, taken once per delivery.
    fn lost(&mut self) -> Option<kyubi_adapter_contract::adapter_sink::Lost> {
        self.writer
            .as_mut()
            .and_then(kyubi_clr::writer::Writer::lost)
    }
    async fn close(&mut self) -> Result<(), Error> {
        self.producer = None;
        self.log = None;
        self.context_ready = false;
        Ok(())
    }
}
impl Producer {
    /// What a delivery of `envelopes` sends, in order, and what its format declares not sent:
    /// one writer for delivering and for "Will send". A record the writer refuses ends the list
    /// (the host sets it aside).
    #[allow(clippy::type_complexity)]
    fn records(
        &self,
        envelopes: &[Envelope],
    ) -> Result<
        (
            Vec<(SeqId, kyubi_clr::output::EncodedMessage)>,
            Vec<kyubi_clr::writer::NotSent>,
        ),
        Error,
    > {
        let batch = self
            .writer
            .as_ref()
            .ok_or(Error::Protocol)?
            .messages(envelopes)
            .map_err(|e| Error::Detail(e.to_string()))?;
        self.check_sizes(&batch.items)?;
        Ok((batch.items, batch.not_sent))
    }
    /// What a delivery of `envelopes` sends: the writer's batch, ended at the first message
    /// larger than Kafka takes, which is refused with why (the host sets it aside; it is never
    /// sent again and again). The writer reads only as far as that record, as for a record it
    /// refuses itself.
    fn sized(
        &self,
        envelopes: &[Envelope],
    ) -> Result<kyubi_clr::writer::Batch<kyubi_clr::output::EncodedMessage>, Error> {
        let writer = self.writer.as_ref().ok_or(Error::Protocol)?;
        let batch = writer
            .messages(envelopes)
            .map_err(|e| Error::Detail(e.to_string()))?;
        let Err(Error::Detail(reason)) = self.check_sizes(&batch.items) else {
            return Ok(batch);
        };
        let at = batch
            .items
            .iter()
            .find(|(_, m)| size(m, self.overhead) > self.max_message_bytes)
            .map(|(at, _)| *at)
            .ok_or(Error::Protocol)?;
        let end = envelopes
            .iter()
            .position(|e| e.id() == at)
            .ok_or(Error::Protocol)?;
        let mut batch = writer
            .messages(&envelopes[..=end])
            .map_err(|e| Error::Detail(e.to_string()))?;
        batch.items.retain(|(id, _)| *id < at);
        batch.refused = Some((at, reason));
        Ok(batch)
    }
    /// Every message within the size Kafka takes, counted as Kafka counts it.
    fn check_sizes(
        &self,
        messages: &[(SeqId, kyubi_clr::output::EncodedMessage)],
    ) -> Result<(), Error> {
        if let Some((at, size)) = messages
            .iter()
            .map(|(at, m)| (at, size(m, self.overhead)))
            .find(|(_, size)| *size > self.max_message_bytes)
        {
            return Err(Error::Detail(format!(
                "the message for record {} is {size} bytes with its key and headers, more than \
                 this output sends ({} bytes, connection.toml max_message_bytes)",
                at.get(),
                self.max_message_bytes
            )));
        }
        Ok(())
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

/// The output's writer: the write profile its `format` setting names among the ones this
/// package takes (`formats.toml`, data), addressed by its `addressing.toml` bound to its topic
/// setting and its context stream.
///
/// # Errors
/// The format is not one this package takes, or does not load, or the addressing refuses a
/// topic.
pub fn writer(
    settings: &SetupDraft,
    context_stream: &str,
) -> Result<kyubi_clr::writer::Writer, Error> {
    let writer = kyubi_clr::writer::Writer::selected(
        settings
            .values
            .get(kyubi_adapter_contract::adapter_versions::FORMAT)
            .map(String::as_str),
        &kyubi_sink_process::data::text(
            "formats.toml",
            include_str!("../../../connectors/native-kafka/formats.toml"),
        )
        .map_err(Error::Detail)?,
        &compatibility().map_err(Error::Detail)?.formats(),
    )
    .map_err(Error::Detail)?;
    let addressing = kyubi_sink_process::data::text(
        "addressing.toml",
        include_str!("../../../connectors/native-kafka/addressing.toml"),
    )
    .map_err(Error::Detail)?;
    writer
        .addressed(&addressing, |name| match name {
            "context_stream" => Some(context_stream.to_owned()),
            name => settings.values.get(name).cloned(),
        })
        .map_err(Error::Detail)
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

/// A message's size as Kafka counts it against a message limit: key, header keys and values,
/// body, and Kafka's own record and header fields (`overhead`).
#[must_use]
pub fn size(m: &kyubi_clr::output::EncodedMessage, overhead: Overhead) -> usize {
    m.key().map_or(0, str::len)
        + m.bytes().len()
        + overhead.record
        + m.audit()
            .headers()
            .iter()
            .map(|(key, value)| key.len() + value.len() + overhead.header)
            .sum::<usize>()
}

// One window, with admission retried before advancing to the next record. The
// native callback may wake its delivery future before releasing the queue slot.
async fn deliver_window<'a, T: 'a, F, D>(
    records: impl IntoIterator<Item = &'a T>,
    policy: &DeliveryPolicy,
    window: std::num::NonZeroUsize,
    mut enqueue: F,
) -> Result<(), Error>
where
    F: FnMut(&'a T) -> Result<D, (Error, bool)>,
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
            match enqueue(record) {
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
    // The format is one this output takes, and both topics are Kafka topic names (the
    // addressing's own rule, bound here as it is at open).
    writer(settings, &layout.stream)?;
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
