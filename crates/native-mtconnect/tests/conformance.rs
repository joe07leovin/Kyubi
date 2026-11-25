//! Real bounded process and independent read-only peer.
#![allow(clippy::unwrap_used)]
#[test]
fn native_wire_probe() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let output = std::process::Command::new(
        std::env::var_os("KYUBI_TEST_PLUGIN_PYTHON").unwrap_or_else(|| "python3".into()),
    )
    .arg(root.join("crates/kyubi-plant-source/tests/probe.py"))
    .arg(root.join("connectors/native-mtconnect/smoke.toml"))
    .arg("--binary")
    .arg(env!("CARGO_BIN_EXE_native-mtconnect"))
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
        std::path::Path::new(env!("CARGO_BIN_EXE_native-mtconnect")),
        native_mtconnect::manifest,
        &root.join("connectors/native-mtconnect/smoke.toml"),
        "native-mtconnect",
    )
    .await;
}

#[test]
fn full_page_with_sequence_hole_moves_position() {
    let script = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/full_page.py");
    let output = std::process::Command::new(
        std::env::var_os("KYUBI_TEST_PLUGIN_PYTHON").unwrap_or_else(|| "python3".into()),
    )
    .arg(script)
    .arg(env!("CARGO_BIN_EXE_native-mtconnect"))
    .arg(kyubi_package_data::ENV)
    .output()
    .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}
