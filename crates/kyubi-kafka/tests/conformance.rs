//! Real bundled producer qualification against its native mock broker, including outage/recovery.
#![allow(clippy::unwrap_used)]
use async_trait::async_trait;
use kyubi_core::{LogId, SeqId, credentials::CredentialValues};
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
        })
    }
}
#[async_trait]
impl DeliveryFactory for Installed {
    async fn open(&self, log: &LogId) -> Result<Box<dyn Delivery>, Error> {
        let declaration = kyubi_kafka::declaration().unwrap();
        let mut settings = kyubi_core::connection_setup::SetupDraft {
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
    fn policy(&self) -> kyubi_core::adapter_sink::DeliveryPolicy {
        let mut policy = kyubi_kafka::policy().unwrap();
        policy.batch_records = 2.try_into().unwrap();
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
}
#[tokio::test]
async fn installed_kafka_delivery_contract() {
    conformance::contract(Installed::new(), Installed::new(), Installed::new()).await;
}
