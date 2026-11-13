//! The unchanged sealed-delivery suite against the installed package and its NATS simulator.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use async_trait::async_trait;
use kyubi_core::{LogId, SeqId, credentials::CredentialValues};
use kyubi_sink_process::{
    Delivery, DeliveryFactory, Error, Host,
    conformance::{self, Fixture, RecordedDelivery},
};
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
fn settings(
    package: &conformance::InstalledFixture,
    endpoint: String,
) -> kyubi_core::connection_setup::SetupDraft {
    let policy = native_nats::policy().unwrap();
    let mut settings = package.package.manifest.setup.initial_draft().unwrap();
    settings.values.insert("endpoint".into(), endpoint);
    settings
        .values
        .insert("subject".into(), policy.simulator_subject);
    settings
        .values
        .insert("stream".into(), policy.simulator_stream);
    settings
}
impl Installed {
    async fn new() -> Arc<Self> {
        let directory = tempfile::tempdir().unwrap();
        let package = conformance::install_native(
            directory.path(),
            std::path::Path::new(env!("CARGO_BIN_EXE_native-nats")),
            native_nats::manifest,
        )
        .unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let settings = settings(&package, listener.local_addr().unwrap().to_string());
        let host =
            conformance::installed_host(&package, settings, CredentialValues::new()).unwrap();
        let available = Arc::new(AtomicBool::new(true));
        let simulator = tokio::spawn(native_nats::simulate(
            listener,
            directory.path().join("receipts.jsonl"),
            available.clone(),
            native_nats::policy().unwrap().fixture_version,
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
    fn policy(&self) -> kyubi_core::adapter_sink::DeliveryPolicy {
        native_nats::delivery().unwrap()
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
}
#[tokio::test]
async fn nats_sink_passes_unchanged_delivery_suite() {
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
        std::path::Path::new(env!("CARGO_BIN_EXE_native-nats")),
        native_nats::manifest,
    )
    .unwrap();
    let mut settings = settings(&package, "127.0.0.1:4222".into());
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
        std::path::Path::new(env!("CARGO_BIN_EXE_native-nats")),
        native_nats::manifest,
    )
    .unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let settings = settings(&package, listener.local_addr().unwrap().to_string());
    let receipts = directory.path().join("refused.jsonl");
    let policy = native_nats::policy().unwrap();
    let server = tokio::spawn(native_nats::simulate(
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
    // The server announces a version; the refusal names it and the declared minimum.
    let minimum = native_nats::compatibility().unwrap().speaks[0]
        .minimum
        .clone()
        .unwrap();
    assert!(
        error.contains(&policy.unsupported_version) && error.contains(&minimum),
        "{error}"
    );
    assert!(!receipts.exists());
    server.abort();
}
