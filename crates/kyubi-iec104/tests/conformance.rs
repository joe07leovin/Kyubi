//! This package supplies a fixture; the common qualification runner is included unchanged.
#![allow(clippy::unwrap_used)]
mod support;
use kyubi_adapter_contract::{
    adapter_capabilities::SourceDefinition,
    adapter_source::{WireChannel, WireProtocol},
    installed_sources::{InstalledConnection, SourcePolicy},
};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn iec104_package_passes_unchanged_shared_suite() {
    let server = support::start(support::Mode::Unknown).await;
    let temp = tempfile::tempdir().unwrap();
    let fixture = kyubi_source_conformance::conformance::install_native(
        temp.path(),
        std::path::Path::new(env!("CARGO_BIN_EXE_kyubi-iec104-adapter")),
        kyubi_iec104::package::manifest,
    )
    .unwrap();
    let manifest = fixture.package.manifest.clone();
    let installed = fixture.package;
    let state = fixture.state;
    let policy = kyubi_config::bootstrap_policy().unwrap();
    let mut settings = manifest.setup.initial_draft().unwrap();
    for (key, value) in [
        ("endpoints", server.address.as_str()),
        ("transport", "tcp"),
        ("acknowledge_insecure", "true"),
    ] {
        settings.values.insert(key.into(), value.into());
    }
    let source_policy: SourcePolicy =
        toml::from_str(kyubi_config::installed_sources::DEFAULTS).unwrap();
    let channel = WireChannel {
        protocol: WireProtocol {
            namespace: "iec104".into(),
        },
        address: "1/1".into(),
        encoding: "bytes".into(),
        settings: [
            ("casdu".into(), "1".into()),
            ("ioa".into(), "1".into()),
            ("type_id".into(), "32".into()),
        ]
        .into(),
    };
    let definition = SourceDefinition {
        connection: InstalledConnection {
            resource: kyubi_adapter_contract::adapter::ResourceKind::Signals,
            id: "reference-104".into(),
            adapter: manifest.id,
            version: manifest.version,
            digest: installed.digest,
            runtime: None,
            enabled: true,
            settings,
            channels: vec![channel],
            policy: source_policy,
        },
        runtime_profile: None,
        security: policy.security,
    };
    let mut cases: serde_json::Value = serde_json::from_str(include_str!("cases.json")).unwrap();
    cases["cases"] = serde_json::json!([{"state":state,"edge":"iec104-reference","definition":definition,"history":null}]);
    kyubi_source_conformance::conformance::qualify_cases(&serde_json::to_vec(&cases).unwrap())
        .await;
}
