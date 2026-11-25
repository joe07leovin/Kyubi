//! This package supplies a fixture; the common qualification runner is included unchanged.
#![allow(clippy::unwrap_used)]
mod support;
use kyubi_adapter_contract::{
    adapter_capabilities::SourceDefinition,
    adapter_source::{WireChannel, WireProtocol},
    installed_sources::{InstalledConnection, SourcePolicy},
};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn fins_package_passes_unchanged_shared_suite() {
    let mut servers = Vec::new();
    let temp = tempfile::tempdir().unwrap();
    let fixture = kyubi_source_conformance::conformance::install_native(
        temp.path(),
        std::path::Path::new(env!("CARGO_BIN_EXE_kyubi-fins-adapter")),
        kyubi_fins::package::manifest,
    )
    .unwrap();
    let manifest = fixture.package.manifest.clone();
    let installed = fixture.package;
    let state = fixture.state;
    let policy = kyubi_config::bootstrap_policy().unwrap();
    let mut cases: serde_json::Value = serde_json::from_str(include_str!("cases.json")).unwrap();
    let mut definitions = Vec::new();
    for tcp in [false, true] {
        let server = support::start(tcp, support::Fault::None, 0).await;
        let mut settings = manifest.setup.initial_draft().unwrap();
        for (key, value) in [
            ("endpoint", server.address.as_str()),
            ("transport", if tcp { "tcp" } else { "udp" }),
            ("acknowledge_insecure", "true"),
            ("browse_ranges", "DM0-2"),
        ] {
            settings.values.insert(key.into(), value.into());
        }
        let source_policy: SourcePolicy =
            toml::from_str(kyubi_config::installed_sources::DEFAULTS).unwrap();
        let channel = WireChannel {
            protocol: WireProtocol {
                namespace: "fins".into(),
            },
            address: "DM0".into(),
            encoding: "bytes".into(),
            settings: [
                ("area".into(), "DM".into()),
                ("address".into(), "0".into()),
                ("bit".into(), "".into()),
                ("type".into(), "word".into()),
            ]
            .into(),
        };
        let definition = SourceDefinition {
            connection: InstalledConnection {
                resource: kyubi_adapter_contract::adapter::ResourceKind::Signals,
                id: if tcp {
                    "reference-fins-tcp"
                } else {
                    "reference-fins-udp"
                }
                .into(),
                adapter: manifest.id.clone(),
                version: manifest.version.clone(),
                digest: installed.digest.clone(),
                runtime: None,
                enabled: true,
                settings,
                channels: vec![channel],
                policy: source_policy,
            },
            runtime_profile: None,
            security: policy.security,
        };
        definitions.push(serde_json::json!({"state":state,"edge":"fins-reference","definition":definition,"history":null}));
        servers.push(server);
    }
    cases["cases"] = serde_json::json!(definitions);
    kyubi_source_conformance::conformance::qualify_cases(&serde_json::to_vec(&cases).unwrap())
        .await;
}
