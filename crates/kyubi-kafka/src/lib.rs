//! Kafka lives entirely inside this installed destination package.
use async_trait::async_trait;
use futures_util::{StreamExt, stream::FuturesOrdered};
use kyubi_core::{
    Envelope, LogId, Record, SeqId,
    adapter_sink::{DeliveryPolicy, MappingRow},
    connection_setup::{SetupAdapter, SetupDraft},
    credentials::CredentialValues,
};
use kyubi_sink_process::{Error, server::Backend};
use rdkafka::{
    ClientConfig, ClientContext,
    config::RDKafkaLogLevel,
    error::KafkaError,
    message::{Header, OwnedHeaders},
    producer::{FutureProducer, FutureRecord, Producer as _},
};

/// Package-owned delivery policy, used by the artifact and its emitted manifest.
pub fn policy() -> Result<DeliveryPolicy, String> {
    toml::from_str(include_str!(
        "../../../connectors/native-kafka/delivery.toml"
    ))
    .map_err(|_| "Invalid package delivery settings".into())
}
/// Package-owned setup descriptor.
pub fn declaration() -> Result<SetupAdapter, String> {
    toml::from_str(include_str!("../../../connectors/native-kafka/setup.toml"))
        .map_err(|_| "Invalid package setup declaration".into())
}
/// Emit exact immutable installation metadata.
pub fn manifest(
    artifact: String,
    hash: String,
    bytes: u64,
) -> Result<kyubi_core::adapter::AdapterManifest, String> {
    kyubi_sink_process::package::manifest(
        kyubi_core::adapter::PackageFile {
            path: artifact,
            sha256: hash,
            bytes,
        },
        declaration()?,
        policy()?,
        toml::from_str(include_str!("../../../connectors/native-kafka/rating.toml"))
            .map_err(|_| "Invalid reference rating")?,
        credentials()?,
        vec!["kafka".into()],
    )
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
}
impl Producer {
    /// Capture the same budgets emitted in the package manifest.
    pub fn new(policy: DeliveryPolicy) -> Self {
        Self {
            producer: None,
            topic: String::new(),
            log: None,
            policy,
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
            .set(
                "queue.buffering.max.messages",
                self.policy.in_flight.to_string(),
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
    async fn validate(&mut self, settings: SetupDraft) -> Result<(), Error> {
        validate_settings(&settings)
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
        self.producer = Some(
            config
                .create_with_context(context.clone())
                .map_err(|error| Error::Detail(error.to_string()))?,
        );
        let producer = self.producer.as_ref().ok_or(Error::Protocol)?.clone();
        let topic = self.topic.clone();
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct ConnectionPolicy {
            metadata_timeout_ms: std::num::NonZeroU64,
        }
        let connection: ConnectionPolicy = toml::from_str(include_str!(
            "../../../connectors/native-kafka/connection.toml"
        ))
        .map_err(|_| Error::Protocol)?;
        // The metadata attempt uses at most half the enclosing exchange so its
        // own failure can be returned before the host's confirmation deadline.
        let timeout = std::time::Duration::from_millis(
            connection
                .metadata_timeout_ms
                .get()
                .min(self.policy.ack_timeout_ms.get().div_ceil(2)),
        );
        tokio::task::spawn_blocking(move || {
            let metadata = producer
                .client()
                .fetch_metadata(Some(&topic), timeout)
                .map_err(|error| context.failure(error))?;
            let found = metadata
                .topics()
                .iter()
                .find(|item| item.name() == topic)
                .ok_or_else(|| Error::Detail("destination topic is missing".into()))?;
            if let Some(error) = found.error() {
                return Err(Error::Detail(format!("{error:?}")));
            }
            Ok::<_, Error>(())
        })
        .await
        .map_err(|error| Error::Detail(error.to_string()))??;
        self.log = Some(log);
        Ok(())
    }
    async fn deliver(&mut self, envelopes: Vec<Envelope>) -> Result<SeqId, Error> {
        let producer = self.producer.as_ref().ok_or(Error::Protocol)?;
        let through = envelopes.last().ok_or(Error::Protocol)?.id();
        let log = self.log.as_ref().ok_or(Error::Protocol)?;
        let log_identity = log.to_string();
        // Enqueue in source order, then retire confirmations in that same order.
        // Delivery futures own their native message; awaiting one does not stall
        // the other messages already admitted into this bounded window.
        let mut pending = FuturesOrdered::new();
        for envelope in envelopes {
            let key = match envelope.record() {
                Record::RawPayload(value) => value.channel.id().to_string(),
                Record::DataGap(gap) => gap.channel.to_string(),
                _ => log.to_string(),
            };
            let bytes = envelope.to_bytes();
            pending.push_back(
                producer
                    .send_result(
                        FutureRecord::to(&self.topic)
                            .key(&key)
                            .payload(&bytes)
                            .headers(OwnedHeaders::new().insert(Header {
                                key: "kyubi-log",
                                value: Some(log_identity.as_str()),
                            })),
                    )
                    .map_err(|(error, _)| Error::Detail(error.to_string()))?,
            );
            if pending.len() == self.policy.in_flight.get() {
                pending
                    .next()
                    .await
                    .ok_or(Error::Protocol)?
                    .map_err(|error| Error::Detail(error.to_string()))?
                    .map_err(|(error, _)| Error::Detail(error.to_string()))?;
            }
        }
        while let Some(delivery) = pending.next().await {
            delivery
                .map_err(|error| Error::Detail(error.to_string()))?
                .map_err(|(error, _)| Error::Detail(error.to_string()))?;
        }
        Ok(through)
    }
    async fn close(&mut self) -> Result<(), Error> {
        self.producer = None;
        self.log = None;
        Ok(())
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct CredentialMetadata {
    credentials: Vec<kyubi_core::credentials::CredentialDeclaration>,
}
fn credentials() -> Result<Vec<kyubi_core::credentials::CredentialDeclaration>, String> {
    toml::from_str::<CredentialMetadata>(include_str!(
        "../../../connectors/native-kafka/credentials.toml"
    ))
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
    let topic = value("topic");
    if topic.is_empty()
        || !topic
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
        || matches!(topic, "." | "..")
    {
        return Err(Error::Protocol);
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

#[cfg(test)]
mod tests;
