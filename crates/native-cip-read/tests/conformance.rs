//! The installed package through the shared source suite, against the independent simulator.
#![allow(clippy::unwrap_used)]
#[test]
fn native_wire_probe() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let output = std::process::Command::new(
        std::env::var_os("KYUBI_TEST_PLUGIN_PYTHON").unwrap_or_else(|| "python3".into()),
    )
    .arg(root.join("crates/kyubi-plant-source/tests/probe.py"))
    .arg(root.join("connectors/native-cip-read/smoke.toml"))
    .arg("--binary")
    .arg(env!("CARGO_BIN_EXE_native-cip-read"))
    .output()
    .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(String::from_utf8_lossy(&output.stdout).contains("PASS:"));
}

#[tokio::test(flavor = "multi_thread")]
async fn installed_shared_source_contract() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    kyubi_source_conformance::conformance::qualify_smoke(
        std::path::Path::new(env!("CARGO_BIN_EXE_native-cip-read")),
        native_cip_read::manifest,
        &root.join("connectors/native-cip-read/smoke.toml"),
        "native-cip-read",
    )
    .await;
}
