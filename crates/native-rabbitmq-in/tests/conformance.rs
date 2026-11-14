//! The unchanged shared source suite against the loopback broker (the outage
//! kills the package process, so its unacknowledged deliveries come back
//! redelivered), plus refusals by the installed package: a broker older than
//! the declared minimum and a queue that does not exist.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use kyubi_core::{
    adapter_capabilities::{SourceContext, SourceDefinition, SourceFactory},
    installed_sources::{InstalledConnection, SourcePolicy},
};
use kyubi_source_process::conformance;
use native_rabbitmq_in::simulator::Simulator;
use std::{sync::Arc, time::Duration};
use tokio::net::TcpListener;

#[derive(Debug)]
struct Links;
impl kyubi_core::operations::LinkObserver for Links {
    fn link(&self, _: kyubi_core::operations::LinkState) {}
}
struct Alarms;
impl kyubi_core::AlarmSink for Alarms {
    fn raise(&self, _: kyubi_core::Alarm) {}
}

/// A loopback broker with the policy's queues, filled continuously.
async fn broker(
    version: &str,
) -> (
    Simulator,
    String,
    tokio::task::JoinHandle<Result<(), String>>,
    tokio::task::JoinHandle<()>,
) {
    let policy = native_rabbitmq_in::policy().unwrap();
    let simulator = Simulator::new(&policy.simulator_queues, policy.simulator_retained.get());
    let counter = simulator.spawn_counter(Duration::from_millis(policy.simulator_period_ms.get()));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = listener.local_addr().unwrap().to_string();
    let server = tokio::spawn(simulator.clone().serve(
        listener,
        version.to_owned(),
        policy.frame_bytes.get(),
        Duration::from_millis(policy.simulator_tick_ms.get()),
    ));
    (simulator, endpoint, server, counter)
}

/// Connect an installed source once and return its error.
async fn refusal(
    installation: &conformance::InstalledFixture,
    definition: &SourceDefinition,
) -> kyubi_core::SourceError {
    let factory = conformance::installed_factory(
        installation.state.clone(),
        kyubi_core::EdgeId::new("rabbitmq-in-fixture").unwrap(),
        kyubi_config::bootstrap_policy().unwrap(),
    );
    let captured = definition.clone();
    let mut source = tokio::task::spawn_blocking(move || {
        SourceFactory::source(
            &factory,
            &captured,
            SourceContext {
                position: None,
                lifecycle: None,
                run: kyubi_core::RunId::new(1),
                last_seen: Default::default(),
                observer: Arc::new(Links),
                log: kyubi_core::LogId::raw(kyubi_core::EdgeId::new("rabbitmq-in-log").unwrap()),
                alarms: Arc::new(Alarms),
            },
        )
    })
    .await
    .unwrap()
    .unwrap();
    source
        .connect()
        .await
        .expect_err("the source must not open")
}

#[tokio::test(flavor = "multi_thread")]
async fn rabbitmq_source_passes_shared_suite_and_refuses_old_broker_and_missing_queue() {
    let directory = tempfile::tempdir().unwrap();
    let installation = conformance::install_native(
        directory.path(),
        std::path::Path::new(env!("CARGO_BIN_EXE_native-rabbitmq-in")),
        native_rabbitmq_in::manifest,
    )
    .unwrap();
    let policy = kyubi_config::bootstrap_policy().unwrap();
    let package = native_rabbitmq_in::policy().unwrap();
    let (simulator, endpoint, server, counter) = broker(&package.fixture_version).await;
    let mut settings = installation.package.manifest.setup.initial_draft().unwrap();
    settings.values.insert("endpoint".into(), endpoint);
    settings
        .values
        .insert("authentication".into(), "anonymous".into());
    let mut source_policy: SourcePolicy =
        toml::from_str(kyubi_config::installed_sources::DEFAULTS).unwrap();
    source_policy.interval_ms = std::num::NonZeroU64::new(50).unwrap();
    let mut definition = SourceDefinition {
        connection: InstalledConnection {
            id: "rabbitmq-in".into(),
            adapter: installation.package.manifest.id.clone(),
            version: installation.package.manifest.version.clone(),
            digest: installation.package.digest.clone(),
            runtime: None,
            resource: kyubi_core::adapter::ResourceKind::Signals,
            enabled: true,
            settings,
            channels: vec![native_rabbitmq_in::channel("counter", "utf8").unwrap()],
            policy: source_policy,
        },
        runtime_profile: None,
        security: policy.security,
    };
    let mut cases = conformance::case_document();
    cases["cases"] = serde_json::json!([{"state":installation.state,"edge":"rabbitmq-in-fixture","definition":definition,"history":null}]);
    conformance::qualify_cases(&serde_json::to_vec(&cases).unwrap()).await;
    let stats = simulator.stats();
    assert!(
        stats.violations.is_empty(),
        "acknowledged a tag it was not given: {stats:?}"
    );
    assert!(stats.acked > 0, "{stats:?}");
    // The outage killed the package with deliveries in hand: they came back.
    assert!(stats.requeued > 0, "{stats:?}");

    // A queue the broker does not have is refused, never created.
    definition.connection.channels =
        vec![native_rabbitmq_in::channel("missing-queue", "utf8").unwrap()];
    let error = refusal(&installation, &definition).await;
    assert!(
        matches!(error, kyubi_core::SourceError::Configuration(_)) && error.is_terminal(),
        "{error}"
    );
    assert!(!simulator.publish(
        "missing-queue",
        native_rabbitmq_in::simulator::Message {
            body: b"x".to_vec(),
            id: None,
            timestamp: None,
            headers: None,
            redelivered: false,
        }
    ));
    server.abort();
    counter.abort();

    // A broker announcing a release below the declared minimum is refused.
    let (_old, endpoint, server, counter) = broker(&package.unsupported_version).await;
    definition.connection.channels = vec![native_rabbitmq_in::channel("counter", "utf8").unwrap()];
    definition
        .connection
        .settings
        .values
        .insert("endpoint".into(), endpoint);
    let error = refusal(&installation, &definition).await;
    let minimum = native_rabbitmq_in::compatibility().unwrap().speaks[0]
        .minimum
        .clone()
        .unwrap();
    assert!(
        matches!(error, kyubi_core::SourceError::IncompatibleVersion(_)) && error.is_terminal(),
        "{error}"
    );
    let text = error.to_string();
    assert!(
        text.contains(&package.unsupported_version) && text.contains(&minimum),
        "{text}"
    );
    server.abort();
    counter.abort();
}

#[tokio::test(flavor = "multi_thread")]
async fn sealed_through_shared_replay() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    conformance::qualify_replay_smoke(
        std::path::Path::new(env!("CARGO_BIN_EXE_native-rabbitmq-in")),
        native_rabbitmq_in::manifest,
        &root.join("connectors/native-rabbitmq-in/smoke.toml"),
        "rabbitmq-in",
    )
    .await;
}
