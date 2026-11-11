//! This package supplies a fixture; the common qualification runner is included unchanged.
#![allow(clippy::unwrap_used)]
#[path = "../../kyubi-source-process/tests/conformance.rs"]
mod shared;
mod support;
use kyubi_core::{
    adapter::PackageRepository,
    adapter_capabilities::SourceDefinition,
    adapter_source::{WireChannel, WireProtocol},
    installed_sources::{InstalledConnection, SourcePolicy},
};
use std::process::{Command, Stdio};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn fins_package_passes_unchanged_shared_suite() {
    let mut servers = Vec::new();
    let temp = tempfile::tempdir().unwrap();
    let package = temp.path().join("package");
    std::fs::create_dir(&package).unwrap();
    let executable = std::path::Path::new(env!("CARGO_BIN_EXE_kyubi-fins-adapter"));
    let artifact = if cfg!(windows) {
        "source-adapter.exe"
    } else {
        "source-adapter"
    };
    let bytes = std::fs::read(executable).unwrap();
    std::fs::write(package.join(artifact), &bytes).unwrap();
    let manifest = kyubi_fins::package::manifest(
        artifact.into(),
        kyubi_security::fingerprint(&bytes),
        bytes.len() as u64,
    )
    .unwrap();
    std::fs::write(
        package.join("adapter.toml"),
        toml::to_string(&manifest).unwrap(),
    )
    .unwrap();
    let policy = kyubi_config::bootstrap_policy().unwrap();
    let state = temp.path().join("state");
    let mut repository =
        kyubi_config::packages::DirectoryPackages::in_state(&state, policy.packages).unwrap();
    let review = repository.review(package.to_str().unwrap()).unwrap();
    let installed = repository
        .install(package.to_str().unwrap(), &review.review)
        .unwrap();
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
                resource: kyubi_core::adapter::ResourceKind::Signals,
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
    let case = temp.path().join("cases.json");
    std::fs::write(&case, serde_json::to_vec(&cases).unwrap()).unwrap();
    // The child alone receives the environment variable; no global env mutation or suite change.
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "shared::installed_packages_pass_the_same_capability_and_wal_rate_contract",
            "--nocapture",
        ])
        .env("KYUBI_SOURCE_CONFORMANCE_CASES", &case)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(60);
    loop {
        if child.try_wait().unwrap().is_some() {
            break;
        }
        if tokio::time::Instant::now() >= deadline {
            child.kill().unwrap();
            panic!("Shared conformance child exceeded fixture deadline");
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    let output = child.wait_with_output().unwrap();
    eprintln!("{}", String::from_utf8_lossy(&output.stderr));
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("sealed values/s"),
        "Child must execute qualification, not skip it"
    );
}
