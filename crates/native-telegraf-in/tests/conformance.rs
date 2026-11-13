//! Actual process/HTTP proof plus the unchanged shared installed-source exercise.
#![allow(clippy::unwrap_used)]
use kyubi_push_source::Codec;
#[test]
fn native_http_handoff_and_crash_probe() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let output = std::process::Command::new(
        std::env::var_os("KYUBI_TEST_PLUGIN_PYTHON").unwrap_or_else(|| "python3".into()),
    )
    .arg(root.join("crates/kyubi-push-source/tests/probe.py"))
    .arg("native-telegraf-in")
    .arg(env!("CARGO_BIN_EXE_native-telegraf-in"))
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
    let mut settings = native_telegraf_in::DOCUMENTS
        .declaration()
        .unwrap()
        .initial_draft()
        .unwrap();
    settings
        .values
        .insert("unauthenticated_loopback".into(), "true".into());
    settings.values.insert("token".into(), String::new());
    kyubi_push_source::installed_fixture::fixture(
        std::path::Path::new(env!("CARGO_BIN_EXE_native-telegraf-in")),
        native_telegraf_in::manifest,
        &root.join("connectors/native-telegraf-in/simulate.py"),
        native_telegraf_in::LineProtocol::points(&settings).unwrap(),
        native_telegraf_in::policy().unwrap().poll_ms,
    )
    .await;
}
