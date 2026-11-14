//! The shared source suite against the loopback broker, and a missing topic refused by
//! the installed package. Kafka announces no release, so the template's incompatible-peer
//! check is replaced by the missing-topic refusal (see tests/events.rs for loss events).
#![allow(clippy::unwrap_used, clippy::expect_used)]
use kyubi_core::{
    adapter_capabilities::{SourceContext, SourceDefinition, SourceFactory},
    installed_sources::{InstalledConnection, SourcePolicy},
};
use kyubi_source_process::conformance;
use native_kafka_in::simulator::Simulator;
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

#[tokio::test(flavor = "multi_thread")]
async fn kafka_source_passes_shared_suite_and_refuses_missing_topic() {
    let directory = tempfile::tempdir().unwrap();
    let installation = conformance::install_native(
        directory.path(),
        std::path::Path::new(env!("CARGO_BIN_EXE_native-kafka-in")),
        native_kafka_in::manifest,
    )
    .unwrap();
    let policy = kyubi_config::bootstrap_policy().unwrap();
    let package = native_kafka_in::policy().unwrap();
    let simulator = Simulator::new(&["counter".to_owned()], 5000);
    let counter = simulator.spawn_counter(Duration::from_millis(package.simulator_period_ms.get()));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = listener.local_addr().unwrap().to_string();
    let server = {
        let simulator = simulator.clone();
        let frame = package.frame_bytes.get();
        tokio::spawn(async move { simulator.serve(listener, frame).await })
    };
    let mut settings = installation.package.manifest.setup.initial_draft().unwrap();
    settings.values.insert("brokers".into(), endpoint);
    let mut source_policy: SourcePolicy =
        toml::from_str(kyubi_config::installed_sources::DEFAULTS).unwrap();
    source_policy.interval_ms = std::num::NonZeroU64::new(50).unwrap();
    let mut definition = SourceDefinition {
        connection: InstalledConnection {
            id: "kafka-in".into(),
            adapter: installation.package.manifest.id.clone(),
            version: installation.package.manifest.version.clone(),
            digest: installation.package.digest.clone(),
            runtime: None,
            resource: kyubi_core::adapter::ResourceKind::Signals,
            enabled: true,
            settings,
            channels: vec![native_kafka_in::channel("counter", "json").unwrap()],
            policy: source_policy,
        },
        runtime_profile: None,
        security: policy.security,
    };
    let mut cases = conformance::case_document();
    cases["cases"] = serde_json::json!([{"state":installation.state,"edge":"kafka-in-fixture","definition":definition,"history":null}]);
    conformance::qualify_cases(&serde_json::to_vec(&cases).unwrap()).await;

    // A topic the broker does not have is refused as a configuration error, never
    // created (the client asks for metadata with automatic creation disabled).
    definition.connection.channels =
        vec![native_kafka_in::channel("missing-topic", "json").unwrap()];
    let factory = conformance::installed_factory(
        installation.state,
        kyubi_core::EdgeId::new("kafka-in-fixture").unwrap(),
        policy,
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
                log: kyubi_core::LogId::raw(kyubi_core::EdgeId::new("kafka-in-log").unwrap()),
                alarms: Arc::new(Alarms),
            },
        )
    })
    .await
    .unwrap()
    .unwrap();
    let error = source
        .connect()
        .await
        .expect_err("a missing topic must not open");
    assert!(
        matches!(error, kyubi_core::SourceError::Configuration(_)) && error.is_terminal(),
        "{error}"
    );
    assert_eq!(error.to_string(), "source configuration error");
    assert!(simulator.append("missing-topic", Some(b"x")).is_none());
    server.abort();
    counter.abort();
}

#[tokio::test(flavor = "multi_thread")]
async fn sealed_through_shared_replay() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    conformance::qualify_replay_smoke(
        std::path::Path::new(env!("CARGO_BIN_EXE_native-kafka-in")),
        native_kafka_in::manifest,
        &root.join("connectors/native-kafka-in/smoke.toml"),
        "kafka-in",
    )
    .await;
}
