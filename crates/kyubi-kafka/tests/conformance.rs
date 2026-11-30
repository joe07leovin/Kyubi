//! Real bundled producer qualification against its native mock broker, including outage/recovery.
#![allow(clippy::unwrap_used)]
use async_trait::async_trait;
use kyubi_core::{LogId, SeqId};
use kyubi_credentials::CredentialValues;
use kyubi_kafka::Producer;
use kyubi_kafka::testing::Loopback;
use kyubi_sink_process::{
    Delivery, DeliveryFactory, Error,
    conformance::{self, BackendSession, Fixture},
    server::Backend,
};
use std::{
    path::Path,
    sync::{Arc, Mutex},
};
struct Installed {
    installation: conformance::InstalledFixture,
    cluster: Loopback,
    directory: tempfile::TempDir,
    confirmed: Arc<Mutex<Vec<SeqId>>>,
    batch: usize,
}
impl Installed {
    fn new() -> Arc<Self> {
        let directory = tempfile::tempdir().unwrap();
        let installation = conformance::install_native(
            directory.path(),
            std::path::Path::new(env!("CARGO_BIN_EXE_kyubi-kafka-adapter")),
            kyubi_kafka::manifest,
        )
        .unwrap();
        Arc::new(Self {
            installation,
            cluster: Loopback::new(&[
                "evidence",
                &kyubi_sink_context::publication::Layout::load("layout.toml")
                    .unwrap()
                    .stream,
            ]),
            directory,
            confirmed: Arc::default(),
            batch: 2,
        })
    }
}
#[async_trait]
impl DeliveryFactory for Installed {
    async fn open(&self, log: &LogId) -> Result<Box<dyn Delivery>, Error> {
        let declaration = kyubi_kafka::declaration().unwrap();
        let mut settings = kyubi_adapter_contract::connection_setup::SetupDraft {
            adapter: declaration.id,
            values: declaration
                .fields
                .iter()
                .map(|field| (field.id.clone(), field.default.clone().unwrap_or_default()))
                .collect(),
        };
        settings
            .values
            .insert("brokers".into(), self.cluster.brokers().to_owned());
        settings.values.insert("topic".into(), "evidence".into());
        settings
            .values
            .insert("security_protocol".into(), "plaintext".into());
        let mut backend = Producer::new(self.policy());
        backend
            .open(
                log.clone(),
                settings,
                conformance::mappings(),
                CredentialValues::new(),
            )
            .await?;
        Ok(Box::new(BackendSession::new(
            Box::new(backend),
            self.policy(),
            self.confirmed.clone(),
        )))
    }
}
impl Fixture for Installed {
    fn installation(&self) -> Option<&conformance::InstalledFixture> {
        Some(&self.installation)
    }
    fn policy(&self) -> kyubi_adapter_contract::adapter_sink::DeliveryPolicy {
        let mut policy = kyubi_kafka::policy().unwrap();
        policy.batch_records = self.batch.try_into().unwrap();
        policy.ack_timeout_ms = 5000.try_into().unwrap();
        policy
    }
    fn available(&self, available: bool) {
        self.cluster.available(available);
    }
    fn confirmed(&self) -> Vec<SeqId> {
        self.confirmed.lock().unwrap().clone()
    }
    fn directory(&self) -> &Path {
        self.directory.path()
    }
    fn received(&self) -> Option<Vec<conformance::Received>> {
        // An independent reader of the topic, from its first offset to its end.
        Some(
            self.cluster
                .read("evidence", std::time::Duration::from_secs(10))
                .into_iter()
                .map(|landed| conformance::Received {
                    key: String::from_utf8_lossy(&landed.key).into(),
                    sequence: landed.headers["kyubi-position"].parse().unwrap(),
                    evidence: landed.body,
                })
                .collect(),
        )
    }
    fn shipped(&self) -> Option<Arc<Self>> {
        let mut installed = Arc::into_inner(Self::new()).unwrap();
        installed.batch = kyubi_kafka::policy().unwrap().batch_records.get();
        Some(Arc::new(installed))
    }
}
#[tokio::test]
async fn installed_kafka_delivery_contract() {
    conformance::contract(Installed::new(), Installed::new(), Installed::new()).await;
}

#[tokio::test]
async fn keyed_context_uses_the_same_confirmed_delivery_and_replay_contract() {
    let installed = Installed::new();
    conformance::context_contract(installed.as_ref(), &installed.policy()).await;
    use rdkafka::{
        ClientConfig, Message, Offset, TopicPartitionList,
        consumer::{BaseConsumer, Consumer},
    };
    let layout = kyubi_sink_context::publication::Layout::load("layout.toml").unwrap();
    let consumer: BaseConsumer = ClientConfig::new()
        .set("bootstrap.servers", installed.cluster.brokers())
        .set("group.id", "context-readback")
        .set("enable.auto.commit", "false")
        .create()
        .unwrap();
    let mut partitions = TopicPartitionList::new();
    partitions
        .add_partition_offset(&layout.stream, 0, Offset::Beginning)
        .unwrap();
    partitions
        .add_partition_offset("evidence", 0, Offset::Beginning)
        .unwrap();
    consumer.assign(&partitions).unwrap();
    // Each context set is one message on the context stream, keyed by its log; each reading
    // one message on the readings topic. Delivered twice (a replay), so each arrives twice,
    // identical.
    let mut contexts = std::collections::BTreeMap::new();
    let mut readings = std::collections::BTreeSet::new();
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while contexts.len() < 2 || readings.len() < 3 {
        assert!(
            std::time::Instant::now() < until,
            "independent Kafka readback did not see context sets and readings"
        );
        if let Some(message) = consumer.poll(std::time::Duration::from_millis(50)) {
            let message = message.unwrap();
            let body: serde_json::Value =
                serde_json::from_slice(message.payload().unwrap()).unwrap();
            let at = position(&message);
            // The body names the record its audit headers name.
            assert_eq!(body["position"], at, "{body}");
            assert_eq!(header(&message, "kyubi-format"), "readable-json@2");
            if message.topic() == layout.stream {
                let key = std::str::from_utf8(message.key().unwrap())
                    .unwrap()
                    .to_owned();
                assert_eq!(key, header(&message, "kyubi-log"));
                let version = body["context"]["version"].as_str().unwrap().to_owned();
                assert!(body["context"]["set"].is_object(), "{body}");
                if let Some(seen) = contexts.insert(at, version.clone()) {
                    assert_eq!(seen, version, "a replay changed the context set");
                }
            } else {
                assert_eq!(body["readable"]["value_kind"], "i64", "{body}");
                readings.insert(at);
            }
        }
    }
    assert_eq!(
        contexts.values().map(String::as_str).collect::<Vec<_>>(),
        ["approved-a", "approved-b"]
    );
    assert_eq!(readings, [2, 3, 5].into_iter().collect());
}

/// One header's value as text.
#[allow(clippy::expect_used, reason = "a test reads what it sent")]
fn header<M: rdkafka::message::Message>(message: &M, key: &str) -> String {
    use rdkafka::message::Headers;
    let headers = message.headers().expect("a message carries headers");
    let found = headers
        .iter()
        .find(|h| h.key == key)
        .and_then(|h| h.value)
        .expect("the header is there");
    String::from_utf8(found.to_vec()).expect("a text header")
}

/// The sealed record's position a message carries (header `kyubi-position`).
#[allow(clippy::expect_used, reason = "a test reads what it sent")]
fn position<M: rdkafka::message::Message>(message: &M) -> u64 {
    use rdkafka::message::Headers;
    let headers = message
        .headers()
        .expect("a message carries its sealed record in headers");
    headers
        .iter()
        .find(|h| h.key == "kyubi-position")
        .and_then(|h| h.value)
        .and_then(|v| std::str::from_utf8(v).ok())
        .and_then(|v| v.parse().ok())
        .expect("a kyubi-position header")
}

/// A context path that does not resolve (a reading with no context set in force) is written as
/// no value, and counted with the confirmation of the delivery that sent it; the same reading in
/// context loses nothing.
#[tokio::test]
async fn an_unresolved_context_path_is_counted_as_a_lost_value_on_delivery() {
    let installed = Installed::new();
    let log = kyubi_core::testing::sample_log();
    let mut chain = kyubi_core::Chain::new(log.clone());
    let alone = vec![
        chain
            .append(kyubi_context_contract::testing::reading(1500, 21, true))
            .unwrap(),
    ];
    let wire = |e: &[kyubi_core::Envelope]| e.iter().map(kyubi_core::Envelope::to_wire).collect();
    let mut session = installed.open(&log).await.unwrap();
    assert_eq!(session.deliver(wire(&alone)).await.unwrap().get(), 1);
    let lost = session.lost().unwrap();
    assert!(lost.values >= 1, "{lost:?}");
    assert_eq!(lost.at, 1);
    assert!(
        lost.field.starts_with("context.") || lost.field == "readable.unit",
        "a context part: {lost:?}"
    );
    assert_eq!(session.lost(), None, "taken once");
    session.close().await.unwrap();
    // A fresh topic, so the same log starts again from its first record.
    let fresh = Installed::new();
    let in_context =
        kyubi_clr::writer::matrix::readings_in_context(&[kyubi_clr::seal::Typed::I64(21)]);
    let mut session = fresh.open(&log).await.unwrap();
    assert_eq!(session.deliver(wire(&in_context)).await.unwrap().get(), 2);
    assert_eq!(session.lost(), None, "in context nothing is lost");
    session.close().await.unwrap();
}
