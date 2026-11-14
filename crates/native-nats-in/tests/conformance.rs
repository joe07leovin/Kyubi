//! The unchanged shared source suite against the loopback JetStream simulator, and an
//! incompatible announced server version refused by the host.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use kyubi_core::{
    adapter_capabilities::{BrowseFactory, SourceDefinition},
    installed_sources::{InstalledConnection, SourcePolicy},
};
use kyubi_source_process::conformance;
use native_nats_in::simulator::Simulator;
use tokio::net::TcpListener;

#[tokio::test(flavor = "multi_thread")]
async fn nats_in_passes_shared_suite_and_refuses_incompatible_server() {
    let directory = tempfile::tempdir().unwrap();
    let installation = conformance::install_native(
        directory.path(),
        std::path::Path::new(env!("CARGO_BIN_EXE_native-nats-in")),
        native_nats_in::manifest,
    )
    .unwrap();
    let policy = kyubi_config::bootstrap_policy().unwrap();
    let package = native_nats_in::policy().unwrap();
    let simulator = Simulator::from_policy(&package);
    let counter = simulator.spawn_counter(&package);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = listener.local_addr().unwrap().to_string();
    let server = {
        let (simulator, package) = (simulator.clone(), package.clone());
        tokio::spawn(async move {
            simulator
                .serve(listener, &package, package.fixture_version.clone())
                .await
        })
    };
    let mut settings = installation.package.manifest.setup.initial_draft().unwrap();
    settings.values.insert("endpoint".into(), endpoint);
    settings
        .values
        .insert("stream".into(), package.simulator_stream.clone());
    let mut source_policy: SourcePolicy =
        toml::from_str(kyubi_config::installed_sources::DEFAULTS).unwrap();
    source_policy.interval_ms = std::num::NonZeroU64::new(50).unwrap();
    let mut definition = SourceDefinition {
        connection: InstalledConnection {
            id: "nats-in".into(),
            adapter: installation.package.manifest.id.clone(),
            version: installation.package.manifest.version.clone(),
            digest: installation.package.digest.clone(),
            runtime: None,
            resource: kyubi_core::adapter::ResourceKind::Signals,
            enabled: true,
            settings,
            channels: vec![
                native_nats_in::channel(&package.simulator_subjects[0], "utf8").unwrap(),
                native_nats_in::channel(&package.simulator_subjects[1], "json").unwrap(),
            ],
            policy: source_policy,
        },
        runtime_profile: None,
        security: policy.security,
    };
    let mut cases = conformance::case_document();
    cases["cases"] = serde_json::json!([{"state":installation.state,"edge":"nats-in-fixture","definition":definition,"history":null}]);
    conformance::qualify_cases(&serde_json::to_vec(&cases).unwrap()).await;
    assert_eq!(simulator.acknowledgements(), 0, "nothing is acknowledged");
    server.abort();
    counter.abort();

    // A server announcing a release below the declared minimum is refused by the host
    // with both versions, before any login or consumer.
    let refused = Simulator::from_policy(&package);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    definition.connection.settings.values.insert(
        "endpoint".into(),
        listener.local_addr().unwrap().to_string(),
    );
    let server = {
        let (refused, package) = (refused.clone(), package.clone());
        tokio::spawn(async move {
            refused
                .serve(listener, &package, package.unsupported_version.clone())
                .await
        })
    };
    let factory = conformance::installed_factory(
        installation.state,
        kyubi_core::EdgeId::new("nats-in-fixture").unwrap(),
        policy,
    );
    let error = BrowseFactory::browse(&factory, &definition)
        .await
        .err()
        .expect("incompatible server must not connect")
        .to_string();
    assert!(error.contains(&package.unsupported_version), "{error}");
    let minimum = native_nats_in::compatibility().unwrap().speaks[0]
        .minimum
        .clone()
        .unwrap();
    assert!(error.contains(&minimum), "{error}");
    assert_eq!(refused.consumers(), 0);
    server.abort();
}

#[tokio::test(flavor = "multi_thread")]
async fn sealed_through_shared_replay() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    conformance::qualify_replay_smoke(
        std::path::Path::new(env!("CARGO_BIN_EXE_native-nats-in")),
        native_nats_in::manifest,
        &root.join("connectors/native-nats-in/smoke.toml"),
        "nats-in",
    )
    .await;
}
