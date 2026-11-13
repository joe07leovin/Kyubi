//! The unchanged sealed-delivery suite against the loopback AMQP simulator,
//! plus refusals: undeclared shape, old broker, unroutable and refused messages.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use async_trait::async_trait;
use kyubi_core::{LogId, SeqId, credentials::CredentialValues};
use kyubi_sink_process::{
    Delivery, DeliveryFactory, Error, Host,
    conformance::{self, Fixture, RecordedDelivery},
    server::Backend,
};
use std::{
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};
use tokio::net::TcpListener;

fn draft(
    package: &conformance::InstalledFixture,
    endpoint: String,
) -> kyubi_core::connection_setup::SetupDraft {
    let mut settings = package.package.manifest.setup.initial_draft().unwrap();
    settings.values.insert("endpoint".into(), endpoint);
    settings.values.insert(
        "routing_key".into(),
        native_rabbitmq::policy().unwrap().simulator_routing_key,
    );
    settings
        .values
        .insert("authentication".into(), "anonymous".into());
    settings
}
fn install(directory: &Path) -> conformance::InstalledFixture {
    conformance::install_native(
        directory,
        Path::new(env!("CARGO_BIN_EXE_native-rabbitmq")),
        native_rabbitmq::manifest,
    )
    .unwrap()
}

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
        let package = install(directory.path());
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let settings = draft(&package, listener.local_addr().unwrap().to_string());
        let host =
            conformance::installed_host(&package, settings, CredentialValues::new()).unwrap();
        let available = Arc::new(AtomicBool::new(true));
        let simulator = tokio::spawn(native_rabbitmq::simulate(
            listener,
            directory.path().join("receipts.jsonl"),
            available.clone(),
            native_rabbitmq::policy().unwrap().fixture_version,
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
        native_rabbitmq::delivery().unwrap()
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
async fn rabbitmq_sink_passes_unchanged_delivery_suite() {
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
    let mut settings = draft(&package, "127.0.0.1:5672".into());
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
    let package = install(directory.path());
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let settings = draft(&package, listener.local_addr().unwrap().to_string());
    let receipts = directory.path().join("refused.jsonl");
    let policy = native_rabbitmq::policy().unwrap();
    let server = tokio::spawn(native_rabbitmq::simulate(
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
    // The range is a minimum, so the refusal names the announced and the minimum version.
    let minimum = native_rabbitmq::compatibility().unwrap().speaks[0]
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

/// Open the backend directly against a fresh simulator.
async fn direct(
    routing_key: &str,
    exchange: &str,
) -> (
    native_rabbitmq::Native,
    Result<(), Error>,
    tempfile::TempDir,
    tokio::task::JoinHandle<Result<(), String>>,
) {
    let directory = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut settings = native_rabbitmq::declaration()
        .unwrap()
        .initial_draft()
        .unwrap();
    let values = [
        ("endpoint", listener.local_addr().unwrap().to_string()),
        ("routing_key", routing_key.into()),
        ("exchange", exchange.into()),
        ("authentication", "anonymous".into()),
    ];
    for (name, value) in values {
        settings.values.insert(name.into(), value);
    }
    let server = tokio::spawn(native_rabbitmq::simulate(
        listener,
        directory.path().join("receipts.jsonl"),
        Arc::new(AtomicBool::new(true)),
        native_rabbitmq::policy().unwrap().fixture_version,
    ));
    let mut native = native_rabbitmq::Native::default();
    let opened = native
        .open(
            kyubi_core::testing::sample_log(),
            settings,
            vec![],
            CredentialValues::new(),
        )
        .await;
    (native, opened, directory, server)
}

#[tokio::test]
async fn confirmed_batch_reports_the_announced_version_and_stores_receipts() {
    let key = native_rabbitmq::policy().unwrap().simulator_routing_key;
    let (mut native, opened, directory, server) = direct(&key, "").await;
    opened.unwrap();
    assert_eq!(
        native.peer_versions()[0].version.as_deref(),
        Some(native_rabbitmq::policy().unwrap().fixture_version.as_str())
    );
    let chain = kyubi_core::testing::sealed_chain(&kyubi_core::testing::sample_log(), 200);
    let through = native.deliver(chain.clone()).await.unwrap();
    assert_eq!(through, chain.last().unwrap().id());
    let receipts = std::fs::read_to_string(directory.path().join("receipts.jsonl")).unwrap();
    let sequences: Vec<u64> = receipts
        .lines()
        .map(|line| {
            serde_json::from_str::<serde_json::Value>(line).unwrap()["sequence"]
                .as_u64()
                .unwrap()
        })
        .collect();
    assert_eq!(sequences, (1..=200).collect::<Vec<_>>());
    native.close().await.unwrap();
    server.abort();
}

#[tokio::test]
async fn unroutable_message_is_returned_and_not_confirmed() {
    let (mut native, opened, directory, server) = direct("nowhere", "").await;
    opened.unwrap();
    let chain = kyubi_core::testing::sealed_chain(&kyubi_core::testing::sample_log(), 3);
    let error = native.deliver(chain).await.unwrap_err().to_string();
    assert!(
        error.contains("NO_ROUTE") && error.contains("unroutable"),
        "{error}"
    );
    assert!(!directory.path().join("receipts.jsonl").exists());
    server.abort();
}

#[tokio::test]
async fn refused_message_fails_the_batch() {
    let key = native_rabbitmq::policy().unwrap().simulator_refuse_key;
    let (mut native, opened, _directory, server) = direct(&key, "").await;
    opened.unwrap();
    let chain = kyubi_core::testing::sealed_chain(&kyubi_core::testing::sample_log(), 2);
    let error = native.deliver(chain).await.unwrap_err().to_string();
    assert!(error.contains("basic.nack"), "{error}");
    server.abort();
}

#[tokio::test]
async fn missing_exchange_is_refused_at_open() {
    let (_, opened, _directory, server) = direct("evidence", "missing-evidence").await;
    let error = opened.unwrap_err().to_string();
    assert!(
        error.contains("404") && error.contains("NOT_FOUND"),
        "{error}"
    );
    server.abort();
}

#[tokio::test]
async fn withheld_confirm_times_out_instead_of_succeeding() {
    let directory = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut settings = native_rabbitmq::declaration()
        .unwrap()
        .initial_draft()
        .unwrap();
    settings.values.insert(
        "endpoint".into(),
        listener.local_addr().unwrap().to_string(),
    );
    settings
        .values
        .insert("routing_key".into(), "evidence".into());
    settings
        .values
        .insert("authentication".into(), "anonymous".into());
    let available = Arc::new(AtomicBool::new(false));
    let server = tokio::spawn(native_rabbitmq::simulate(
        listener,
        directory.path().join("receipts.jsonl"),
        available.clone(),
        native_rabbitmq::policy().unwrap().fixture_version,
    ));
    let mut native = native_rabbitmq::Native::default();
    native
        .open(
            kyubi_core::testing::sample_log(),
            settings,
            vec![],
            CredentialValues::new(),
        )
        .await
        .unwrap();
    let chain = kyubi_core::testing::sealed_chain(&kyubi_core::testing::sample_log(), 1);
    let pending =
        tokio::time::timeout(std::time::Duration::from_millis(200), native.deliver(chain)).await;
    assert!(
        pending.is_err(),
        "deliver must not succeed without a confirm"
    );
    available.store(true, Ordering::Release);
    server.abort();
}

#[tokio::test]
async fn password_login_needs_both_references_and_offered_mechanism() {
    let mut settings = native_rabbitmq::declaration()
        .unwrap()
        .initial_draft()
        .unwrap();
    settings
        .values
        .insert("routing_key".into(), "evidence".into());
    let mut native = native_rabbitmq::Native::default();
    let error = native.validate(settings.clone()).await.unwrap_err();
    assert!(
        error.to_string().contains("username and password"),
        "{error}"
    );
    settings
        .values
        .insert("username".into(), "env:KYUBI_TEST_RABBITMQ_USER".into());
    settings
        .values
        .insert("password".into(), "env:KYUBI_TEST_RABBITMQ_PASSWORD".into());
    native.validate(settings.clone()).await.unwrap();
    settings
        .values
        .insert("authentication".into(), "anonymous".into());
    assert!(native.validate(settings).await.is_err());
}

/// A broker that offers `mechanisms` and refuses every login, echoing the SASL
/// response into its reply text so redaction is exercised.
async fn refusing_broker(mechanisms: &'static str) -> (String, tokio::task::JoinHandle<()>) {
    use native_rabbitmq::amqp::{self, Close, Method, Wire};
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = listener.local_addr().unwrap().to_string();
    let task = tokio::spawn(async move {
        let (socket, _) = listener.accept().await.unwrap();
        let mut wire = Wire::new(socket, 131072);
        wire.expect_protocol_header().await.unwrap();
        wire.send_method(
            0,
            &Method::ConnectionStart {
                major: 0,
                minor: 9,
                properties: vec![],
                mechanisms: mechanisms.into(),
                locales: "en_US".into(),
            },
        )
        .await
        .unwrap();
        let Ok(frame) = wire.next().await else {
            return;
        };
        let Ok(Method::ConnectionStartOk { response, .. }) = amqp::method_of(&frame) else {
            return;
        };
        let echoed = String::from_utf8_lossy(&response).replace('\0', " ");
        let _ = wire
            .send_method(
                0,
                &Method::ConnectionClose(Close {
                    code: 403,
                    text: format!("ACCESS_REFUSED - Login was refused for{echoed}"),
                    class: 0,
                    method: 0,
                }),
            )
            .await;
        let _ = wire.next().await;
    });
    (endpoint, task)
}

fn password_draft(endpoint: String) -> kyubi_core::connection_setup::SetupDraft {
    let mut settings = native_rabbitmq::declaration()
        .unwrap()
        .initial_draft()
        .unwrap();
    for (name, value) in [
        ("endpoint", endpoint),
        ("routing_key", "evidence".into()),
        ("username", "env:KYUBI_TEST_RABBITMQ_USER".into()),
        ("password", "env:KYUBI_TEST_RABBITMQ_PASSWORD".into()),
    ] {
        settings.values.insert(name.into(), value);
    }
    settings
}
fn secrets(password: &str) -> CredentialValues {
    let limit = std::num::NonZeroUsize::new(4096).unwrap();
    let value = |text: &str| kyubi_core::credentials::SecretValue::new(text.into(), limit).unwrap();
    CredentialValues::from([
        ("username".into(), value("fixture-user")),
        ("password".into(), value(password)),
    ])
}

#[tokio::test]
async fn password_login_reaches_the_simulator_over_plain() {
    let directory = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let settings = password_draft(listener.local_addr().unwrap().to_string());
    let server = tokio::spawn(native_rabbitmq::simulate(
        listener,
        directory.path().join("receipts.jsonl"),
        Arc::new(AtomicBool::new(true)),
        native_rabbitmq::policy().unwrap().fixture_version,
    ));
    let mut native = native_rabbitmq::Native::default();
    native
        .open(
            kyubi_core::testing::sample_log(),
            settings,
            vec![],
            secrets("PRIVATE-CREDENTIAL-CANARY"),
        )
        .await
        .unwrap();
    let chain = kyubi_core::testing::sealed_chain(&kyubi_core::testing::sample_log(), 2);
    assert_eq!(native.deliver(chain.clone()).await.unwrap(), chain[1].id());
    native.close().await.unwrap();
    server.abort();
}

#[tokio::test]
async fn refused_login_names_the_cause_without_the_password() {
    let (endpoint, task) = refusing_broker("PLAIN AMQPLAIN").await;
    let mut native = native_rabbitmq::Native::default();
    let error = native
        .open(
            kyubi_core::testing::sample_log(),
            password_draft(endpoint),
            vec![],
            secrets("PRIVATE-CREDENTIAL-CANARY"),
        )
        .await
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("403") && error.contains("ACCESS_REFUSED"),
        "{error}"
    );
    assert!(!error.contains("PRIVATE-CREDENTIAL-CANARY"), "{error}");
    task.abort();
}

#[tokio::test]
async fn anonymous_login_fails_clearly_when_not_offered() {
    let (endpoint, task) = refusing_broker("PLAIN AMQPLAIN").await;
    let mut settings = password_draft(endpoint);
    settings.values.insert("username".into(), String::new());
    settings.values.insert("password".into(), String::new());
    settings
        .values
        .insert("authentication".into(), "anonymous".into());
    let mut native = native_rabbitmq::Native::default();
    let error = native
        .open(
            kyubi_core::testing::sample_log(),
            settings,
            vec![],
            CredentialValues::new(),
        )
        .await
        .unwrap_err()
        .to_string();
    assert!(error.contains("does not offer SASL ANONYMOUS"), "{error}");
    task.abort();
}

#[tokio::test]
async fn a_site_layout_renames_and_drops_headers() {
    use native_rabbitmq::amqp::Value;
    let log = kyubi_core::testing::sample_log();
    let chain = kyubi_core::testing::sealed_chain(&log, 2);
    let names = |layout: &kyubi_sink_layout::Layout| -> Vec<String> {
        native_rabbitmq::headers(layout, &log, &chain[1])
            .into_iter()
            .map(|(name, _)| name)
            .collect()
    };
    assert_eq!(
        names(&native_rabbitmq::layout("").unwrap()),
        ["kyubi-log", "kyubi-key"]
    );
    let validate = async |layout: &str| {
        let mut settings = native_rabbitmq::declaration()
            .unwrap()
            .initial_draft()
            .unwrap();
        for (name, value) in [
            ("endpoint", "127.0.0.1:5672"),
            ("routing_key", "evidence"),
            ("authentication", "anonymous"),
            ("layout", layout),
        ] {
            settings.values.insert(name.into(), value.into());
        }
        native_rabbitmq::Native::default().validate(settings).await
    };
    // The site's documents reach the package as reviewed package data, in a child run.
    if !kyubi_sink_layout::testing::with_documents(
        "a_site_layout_renames_and_drops_headers",
        &[
            (
                "site.toml",
                "[[output]]\nname = \"plant-position\"\nfield = \"sequence\"\n[[output]]\nname = \"plant-source\"\nfield = \"log\"\n",
            ),
            (
                "broker-owned.toml",
                "[[output]]\nname = \"x-match\"\nfield = \"log\"\n",
            ),
        ],
    ) {
        let missing = validate("site.toml").await.unwrap_err().to_string();
        assert!(
            missing.contains("not in this package's reviewed data"),
            "{missing}"
        );
        return;
    }
    let renamed = native_rabbitmq::layout("site.toml").unwrap();
    assert_eq!(names(&renamed), ["plant-position", "plant-source"]);
    assert_eq!(
        native_rabbitmq::headers(&renamed, &log, &chain[1])[0].1,
        Value::I64(2)
    );
    // The setting reaches validation; a broker-owned x- key is refused with its cause.
    let refused = validate("broker-owned.toml").await.unwrap_err().to_string();
    assert!(refused.contains("read by the broker"), "{refused}");
}
