//! Actual native process restart and source contract probe; no WAL requirement.
#![allow(clippy::unwrap_used)]
#[test]
fn native_process_probe() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    {
        let case = "native-csv-in";
        let output = std::process::Command::new(
            std::env::var_os("KYUBI_TEST_PLUGIN_PYTHON").unwrap_or_else(|| "python3".into()),
        )
        .current_dir(&root)
        .arg(root.join("crates/kyubi-source-process/tests/source_probe.py"))
        .arg(root.join("connectors/native-csv-in/smoke.toml"))
        .arg("--case")
        .arg(case)
        .arg("--binary")
        .arg(env!("CARGO_BIN_EXE_native-csv-in"))
        .output()
        .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(String::from_utf8_lossy(&output.stdout).contains("PASS:"));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn installed_shared_source_contract() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    kyubi_source_process::conformance::qualify_smoke(
        std::path::Path::new(env!("CARGO_BIN_EXE_native-csv-in")),
        native_csv_in::manifest,
        &root.join("connectors/native-csv-in/smoke.toml"),
        "native-csv-in",
    )
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn sealed_through_shared_replay() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    kyubi_source_process::conformance::qualify_replay_smoke(
        std::path::Path::new(env!("CARGO_BIN_EXE_native-csv-in")),
        native_csv_in::manifest,
        &root.join("connectors/native-csv-in/smoke.toml"),
        "native-csv-in",
    )
    .await;
}
