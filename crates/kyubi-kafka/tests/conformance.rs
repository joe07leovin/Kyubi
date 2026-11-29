//! Real bundled producer qualification against its native mock broker, including outage/recovery.
#![allow(clippy::unwrap_used)]
use async_trait::async_trait;
use kyubi_core::{LogId, SeqId};
use kyubi_credentials::CredentialValues;
use kyubi_kafka::Producer;
use kyubi_sink_process::{
    Delivery, DeliveryFactory, Error,
    conformance::{self, BackendSession, Fixture},
    server::Backend,
};
use std::{
    path::Path,
    sync::{Arc, Mutex, mpsc},
};
enum Control {
    Available(bool, mpsc::Sender<()>),
    Stop,
}
struct Cluster {
    control: mpsc::Sender<Control>,
    thread: Option<std::thread::JoinHandle<()>>,
    brokers: String,
}
impl Cluster {
    fn new() -> Self {
        let (control, commands) = mpsc::channel();
        let (ready, endpoint) = mpsc::channel();
        let thread = std::thread::spawn(move || {
            let cluster = rdkafka::mocking::MockCluster::new(1).unwrap();
            cluster.create_topic("evidence", 1, 1).unwrap();
            cluster
                .create_topic(
                    &kyubi_sink_context::publication::Layout::load("layout.toml")
                        .unwrap()
                        .stream,
                    1,
                    1,
                )
                .unwrap();
            ready.send(cluster.bootstrap_servers()).unwrap();
            while let Ok(command) = commands.recv() {
                match command {
                    Control::Available(up, done) => {
                        if up {
                            cluster.broker_up(1).unwrap();
                        } else {
                            cluster.broker_down(1).unwrap();
                        }
                        done.send(()).unwrap();
                    }
                    Control::Stop => break,
                }
            }
        });
        Self {
            control,
            thread: Some(thread),
            brokers: endpoint.recv().unwrap(),
        }
    }
    fn available(&self, up: bool) {
        let (done, finished) = mpsc::channel();
        self.control.send(Control::Available(up, done)).unwrap();
        finished.recv().unwrap();
    }
}
impl Drop for Cluster {
    fn drop(&mut self) {
        let _ = self.control.send(Control::Stop);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
struct Installed {
    installation: conformance::InstalledFixture,
    cluster: Cluster,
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
            cluster: Cluster::new(),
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
            .insert("brokers".into(), self.cluster.brokers.clone());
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
        use rdkafka::{
            ClientConfig, Message, Offset, TopicPartitionList,
            consumer::{BaseConsumer, Consumer},
            error::KafkaError,
        };
        // An independent reader of the topic, from its first offset to its end.
        let consumer: BaseConsumer = ClientConfig::new()
            .set("bootstrap.servers", &self.cluster.brokers)
            .set("group.id", "order-readback")
            .set("enable.auto.commit", "false")
            .set("enable.partition.eof", "true")
            .create()
            .unwrap();
        let mut partitions = TopicPartitionList::new();
        partitions
            .add_partition_offset("evidence", 0, Offset::Beginning)
            .unwrap();
        consumer.assign(&partitions).unwrap();
        let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let mut received = vec![];
        loop {
            assert!(
                std::time::Instant::now() < until,
                "Kafka readback did not reach the end"
            );
            match consumer.poll(std::time::Duration::from_millis(50)) {
                Some(Err(KafkaError::PartitionEOF(_))) => return Some(received),
                Some(message) => {
                    let message = message.unwrap();
                    let payload = message.payload().unwrap();
                    received.push(conformance::Received {
                        key: String::from_utf8_lossy(message.key().unwrap_or_default()).into(),
                        sequence: position(&message),
                        evidence: payload.to_vec(),
                    });
                }
                None => {}
            }
        }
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
        .set("bootstrap.servers", &installed.cluster.brokers)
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
    let mut contexts = std::collections::BTreeSet::new();
    let mut readings = std::collections::BTreeSet::new();
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while contexts.len() < 4 || readings.len() < 3 {
        assert!(
            std::time::Instant::now() < until,
            "independent Kafka readback did not see context and sealed readings"
        );
        if let Some(message) = consumer.poll(std::time::Duration::from_millis(50)) {
            let message = message.unwrap();
            if message.topic() == layout.stream {
                let value: serde_json::Value =
                    serde_json::from_slice(message.payload().unwrap()).unwrap();
                let key = std::str::from_utf8(message.key().unwrap()).unwrap();
                assert!(
                    key.ends_with(
                        value[&layout.keys["asset"]][&layout.keys["id"]]
                            .as_str()
                            .unwrap()
                    )
                );
                contexts.insert((
                    key.to_owned(),
                    value[&layout.keys["version"]].as_str().unwrap().to_owned(),
                ));
            } else {
                // A reading is the JSON body its edge schema describes; the sealed record it
                // carries is in the headers.
                let body: serde_json::Value =
                    serde_json::from_slice(message.payload().unwrap()).unwrap();
                // The body's own evidence is the sealed record the headers name: same position,
                // and its bytes hash to the header's hash.
                let at = position(&message);
                assert_eq!(
                    body["position"].as_str(),
                    Some(at.to_string().as_str()),
                    "{body}"
                );
                let evidence = body["evidence"].as_str().unwrap();
                let bytes: Vec<u8> = (0..evidence.len())
                    .step_by(2)
                    .map(|i| u8::from_str_radix(&evidence[i..i + 2], 16).unwrap())
                    .collect();
                let sealed = kyubi_core::Envelope::decode(&bytes).unwrap();
                assert_eq!(sealed.id().get(), at);
                assert_eq!(sealed.hash().to_string(), header(&message, "kyubi-hash"));
                assert!(matches!(sealed.record(), kyubi_core::Record::RawPayload(_)));
                readings.insert(at);
            }
        }
    }
    assert_eq!(
        contexts
            .iter()
            .map(|(key, _)| key)
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        2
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
