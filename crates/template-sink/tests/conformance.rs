//! Replace the destination simulator; keep the unchanged sealed-delivery suite.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use async_trait::async_trait;
use kyubi_core::{LogId, SeqId};
use kyubi_credentials::CredentialValues;
use kyubi_sink_conformance::conformance::{self, Fixture, RecordedDelivery};
use kyubi_sink_process::{Delivery, DeliveryFactory, Error, Host};
use std::{
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};
use tokio::net::TcpListener;
struct Installed {
    installation: conformance::InstalledFixture,
    host: Host,
    directory: tempfile::TempDir,
    confirmed: Arc<Mutex<Vec<SeqId>>>,
    available: Arc<AtomicBool>,
    simulator: tokio::task::JoinHandle<Result<(), String>>,
}
impl Installed {
    async fn new() -> Arc<Self> {
        let directory = tempfile::tempdir().unwrap();
        let package = conformance::install_native(
            directory.path(),
            std::path::Path::new(env!("CARGO_BIN_EXE_template-sink")),
            template_sink::manifest,
        )
        .unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut settings = package.package.manifest.setup.initial_draft().unwrap();
        settings.values.insert(
            "endpoint".into(),
            listener.local_addr().unwrap().to_string(),
        );
        let host =
            conformance::installed_host(&package, settings, CredentialValues::new()).unwrap();
        let available = Arc::new(AtomicBool::new(true));
        let simulator = tokio::spawn(template_sink::simulate(
            listener,
            directory.path().join("receipts.jsonl"),
            available.clone(),
            template_sink::policy().unwrap().fixture_version,
        ));
        Arc::new(Self {
            installation: package,
            host,
            directory,
            confirmed: Arc::default(),
            available,
            simulator,
        })
    }
}
impl Drop for Installed {
    fn drop(&mut self) {
        self.simulator.abort();
    }
}
#[async_trait]
impl DeliveryFactory for Installed {
    async fn open(&self, log: &LogId) -> Result<Box<dyn Delivery>, Error> {
        Ok(Box::new(RecordedDelivery::new(
            self.host.open(log).await?,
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
        template_sink::delivery().unwrap()
    }
    fn available(&self, available: bool) {
        self.available.store(available, Ordering::Release);
    }
    fn confirmed(&self) -> Vec<SeqId> {
        self.confirmed.lock().unwrap().clone()
    }
    fn directory(&self) -> &Path {
        self.directory.path()
    }
    fn received(&self) -> Option<Vec<conformance::Received>> {
        // The simulator's durable receipts, one line per request it took, in arrival order.
        let receipts = match std::fs::read_to_string(self.directory.path().join("receipts.jsonl")) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(e) => panic!("{e}"),
        };
        Some(
            receipts
                .lines()
                .map(|line| {
                    let value: serde_json::Value = serde_json::from_str(line).unwrap();
                    conformance::Received {
                        key: String::new(),
                        sequence: value["sequence"].as_u64().unwrap(),
                        evidence: line.as_bytes().to_vec(),
                    }
                })
                .collect(),
        )
    }
}
#[tokio::test]
async fn copied_sink_passes_unchanged_delivery_suite() {
    conformance::contract(
        Installed::new().await,
        Installed::new().await,
        Installed::new().await,
    )
    .await;
}

#[tokio::test]
async fn undeclared_destination_shape_is_refused_before_connect() {
    let directory = tempfile::tempdir().unwrap();
    let package = conformance::install_native(
        directory.path(),
        std::path::Path::new(env!("CARGO_BIN_EXE_template-sink")),
        template_sink::manifest,
    )
    .unwrap();
    let mut settings = package.package.manifest.setup.initial_draft().unwrap();
    settings
        .values
        .insert("payload_shape".into(), "undeclared-fixture-shape".into());
    assert!(
        matches!(conformance::installed_host(&package,settings,CredentialValues::new()),Err(Error::Detail(cause)) if cause.contains("Undeclared"))
    );
}

#[tokio::test]
async fn incompatible_destination_version_is_refused_without_a_receipt() {
    let directory = tempfile::tempdir().unwrap();
    let package = conformance::install_native(
        directory.path(),
        std::path::Path::new(env!("CARGO_BIN_EXE_template-sink")),
        template_sink::manifest,
    )
    .unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut settings = package.package.manifest.setup.initial_draft().unwrap();
    settings.values.insert(
        "endpoint".into(),
        listener.local_addr().unwrap().to_string(),
    );
    let receipts = directory.path().join("refused.jsonl");
    let policy = template_sink::policy().unwrap();
    let server = tokio::spawn(template_sink::simulate(
        listener,
        receipts.clone(),
        Arc::new(AtomicBool::new(true)),
        policy.unsupported_version.clone(),
    ));
    let host = conformance::installed_host(&package, settings, CredentialValues::new()).unwrap();
    let error = host
        .open(&kyubi_core::testing::sample_log())
        .await
        .err()
        .expect("unsupported peer must not open")
        .to_string();
    assert!(
        error.contains(&policy.unsupported_version) && error.contains(&policy.fixture_version),
        "{error}"
    );
    assert!(!receipts.exists());
    server.abort();
}
