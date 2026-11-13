//! The unchanged sealed-delivery suite against the installed package and its OTLP simulator.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use async_trait::async_trait;
use kyubi_core::{LogId, SeqId, credentials::CredentialValues};
use kyubi_sink_process::{
    Delivery, DeliveryFactory, Error, Host,
    conformance::{self, Fixture, RecordedDelivery},
};
use native_otlp::{Answer, Control};
use std::{
    path::Path,
    sync::{Arc, Mutex, atomic::Ordering},
};
use tokio::net::TcpListener;
struct Installed {
    installation: conformance::InstalledFixture,
    host: Host,
    directory: tempfile::TempDir,
    confirmed: Arc<Mutex<Vec<SeqId>>>,
    control: Arc<Control>,
    simulator: tokio::task::JoinHandle<Result<(), String>>,
}
fn install(directory: &Path) -> conformance::InstalledFixture {
    conformance::install_native(
        directory,
        Path::new(env!("CARGO_BIN_EXE_native-otlp")),
        native_otlp::manifest,
    )
    .unwrap()
}
fn settings(
    package: &conformance::InstalledFixture,
    endpoint: String,
) -> kyubi_core::connection_setup::SetupDraft {
    let mut settings = package.package.manifest.setup.initial_draft().unwrap();
    settings
        .values
        .insert("endpoint".into(), format!("http://{endpoint}"));
    settings
}
async fn simulator(
    directory: &Path,
) -> (
    String,
    Arc<Control>,
    tokio::task::JoinHandle<Result<(), String>>,
) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = listener.local_addr().unwrap().to_string();
    let control = Arc::new(Control::default());
    let task = tokio::spawn(native_otlp::simulate(
        listener,
        directory.join("receipts.jsonl"),
        control.clone(),
    ));
    (endpoint, control, task)
}
impl Installed {
    async fn new() -> Arc<Self> {
        let directory = tempfile::tempdir().unwrap();
        let package = install(directory.path());
        let (endpoint, control, simulator) = simulator(directory.path()).await;
        let host = conformance::installed_host(
            &package,
            settings(&package, endpoint),
            CredentialValues::new(),
        )
        .unwrap();
        Arc::new(Self {
            installation: package,
            host,
            directory,
            confirmed: Arc::default(),
            control,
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
        native_otlp::delivery().unwrap()
    }
    fn available(&self, available: bool) {
        self.control.available.store(available, Ordering::Release);
    }
    fn confirmed(&self) -> Vec<SeqId> {
        self.confirmed.lock().unwrap().clone()
    }
    fn directory(&self) -> &Path {
        self.directory.path()
    }
}
#[tokio::test]
async fn otlp_sink_passes_unchanged_delivery_suite() {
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
    let package = install(directory.path());
    let mut settings = settings(&package, "127.0.0.1:4318".into());
    settings
        .values
        .insert("payload_shape".into(), "undeclared-fixture-shape".into());
    assert!(
        matches!(conformance::installed_host(&package,settings,CredentialValues::new()),Err(Error::Detail(cause)) if cause.contains("Undeclared"))
    );
}

/// OTLP announces no version, so the template's refused-version case cannot occur; the
/// installed package instead reports "not announced" and refuses non-2xx and partial replies.
#[tokio::test]
async fn installed_package_refuses_non_success_and_partial_replies() {
    let directory = tempfile::tempdir().unwrap();
    let package = install(directory.path());
    let (endpoint, control, simulator) = simulator(directory.path()).await;
    let host = conformance::installed_host(
        &package,
        settings(&package, endpoint),
        CredentialValues::new(),
    )
    .unwrap();
    let log = kyubi_core::testing::sample_log();
    let chain: Vec<Vec<u8>> = kyubi_core::testing::sealed_chain(&log, 1)
        .iter()
        .map(kyubi_core::Envelope::to_bytes)
        .collect();
    for (answer, expected) in [
        (Answer::Busy, "HTTP 503"),
        (Answer::Refuse, "HTTP 400"),
        (Answer::Partial, "rejected 1"),
    ] {
        control.answer(answer);
        let mut session = host.open(&log).await.unwrap();
        let error = session
            .deliver(chain.clone())
            .await
            .unwrap_err()
            .to_string();
        assert!(error.contains(expected), "{error}");
        let _ = session.close().await;
    }
    assert!(!directory.path().join("receipts.jsonl").exists());
    simulator.abort();
}
