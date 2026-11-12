//! Replace simulator/point/settings; keep the shared suite and negative peer check.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use kyubi_core::{
    adapter_capabilities::{BrowseFactory, SourceDefinition},
    installed_sources::{InstalledConnection, SourcePolicy},
};
use kyubi_source_process::conformance;
use tokio::net::TcpListener;

#[tokio::test(flavor = "multi_thread")]
async fn copied_source_passes_unchanged_suite_and_refuses_incompatible_peer() {
    let directory = tempfile::tempdir().unwrap();
    let installation = conformance::install_native(
        directory.path(),
        std::path::Path::new(env!("CARGO_BIN_EXE_template-source")),
        template_source::manifest,
    )
    .unwrap();
    let policy = kyubi_config::bootstrap_policy().unwrap();
    let fixture_policy = template_source::policy().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = listener.local_addr().unwrap().to_string();
    let server = tokio::spawn(template_source::simulate(
        listener,
        fixture_policy.fixture_version.clone(),
    ));
    let mut settings = installation.package.manifest.setup.initial_draft().unwrap();
    settings.values.insert("endpoint".into(), endpoint);
    let mut source_policy: SourcePolicy =
        toml::from_str(kyubi_config::installed_sources::DEFAULTS).unwrap();
    source_policy.interval_ms = fixture_policy.poll_ms;
    let mut definition = SourceDefinition {
        connection: InstalledConnection {
            id: "copied-source".into(),
            adapter: installation.package.manifest.id.clone(),
            version: installation.package.manifest.version.clone(),
            digest: installation.package.digest.clone(),
            runtime: None,
            resource: kyubi_core::adapter::ResourceKind::Signals,
            enabled: true,
            settings,
            channels: vec![template_source::channel().unwrap()],
            policy: source_policy,
        },
        runtime_profile: None,
        security: policy.security,
    };
    let mut cases = conformance::case_document();
    cases["cases"] = serde_json::json!([{"state":installation.state,"edge":"template-source-fixture","definition":definition,"history":null}]);
    conformance::qualify_cases(&serde_json::to_vec(&cases).unwrap()).await;
    server.abort();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    definition.connection.settings.values.insert(
        "endpoint".into(),
        listener.local_addr().unwrap().to_string(),
    );
    let server = tokio::spawn(template_source::simulate(
        listener,
        fixture_policy.unsupported_version.clone(),
    ));
    let factory = conformance::installed_factory(
        installation.state,
        kyubi_core::EdgeId::new("template-source-fixture").unwrap(),
        policy,
    );
    let error = BrowseFactory::browse(&factory, &definition)
        .await
        .err()
        .expect("incompatible peer must not connect")
        .to_string();
    assert!(
        error.contains(&fixture_policy.unsupported_version),
        "{error}"
    );
    assert!(error.contains(&fixture_policy.fixture_version), "{error}");
    server.abort();
}
