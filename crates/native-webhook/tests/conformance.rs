//! Same installed sink suite plus remote receipt and lost-confirmation checks.
#![allow(clippy::unwrap_used)]
use kyubi_sql_sink::qualification::Installed;
use std::{path::Path, sync::Arc};
fn fixture(version: Option<&str>) -> Arc<Installed> {
    Installed::new(
        Path::new(env!("CARGO_BIN_EXE_native-webhook")),
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../connectors/native-webhook/simulate.py"),
        &native_webhook::DOCUMENTS,
        native_webhook::manifest,
        version,
    )
}
#[tokio::test]
async fn installed_sink_shared_contract() {
    kyubi_sink_process::conformance::contract(fixture(None), fixture(None), fixture(None)).await;
}
#[tokio::test]
async fn replay_and_lost_confirmation_keep_exact_remote_rows() {
    kyubi_sql_sink::qualification::replay(fixture(None)).await;
}
#[tokio::test]
async fn undeclared_shape_is_refused_before_connect() {
    let mut settings = native_webhook::DOCUMENTS
        .declaration()
        .unwrap()
        .initial_draft()
        .unwrap();
    settings
        .values
        .insert("payload_shape".into(), "undeclared".into());
    assert!(native_webhook::DOCUMENTS.validate(&settings).is_err());
}
#[tokio::test]
async fn missing_confirmation_never_advances_remote_rows() {
    kyubi_sql_sink::qualification::blocked(fixture(None)).await;
}
#[tokio::test]
async fn http_failure_and_redirect_never_confirm() {
    use kyubi_sink_process::DeliveryFactory;
    let f = fixture(None);
    let log = kyubi_core::testing::sample_log();
    let bytes = kyubi_core::testing::sealed_chain(&log, 1)
        .iter()
        .map(kyubi_core::Envelope::to_bytes)
        .collect::<Vec<_>>();
    for mode in ["reject", "redirect"] {
        f.control(mode);
        let mut session = f.open(&log).await.unwrap();
        assert!(session.deliver(bytes.clone()).await.is_err());
        assert!(f.rows().is_empty());
        let _ = session.close().await;
    }
}

#[tokio::test]
async fn data_profiles_contract() {
    kyubi_sql_sink::qualification::profiles(
        Path::new(env!("CARGO_BIN_EXE_native-webhook")),
        &native_webhook::DOCUMENTS,
        "contract",
    )
    .await;
}
#[tokio::test]
async fn data_profiles_replay() {
    kyubi_sql_sink::qualification::profiles(
        Path::new(env!("CARGO_BIN_EXE_native-webhook")),
        &native_webhook::DOCUMENTS,
        "replay",
    )
    .await;
}
#[tokio::test]
async fn data_profiles_blocked() {
    kyubi_sql_sink::qualification::profiles(
        Path::new(env!("CARGO_BIN_EXE_native-webhook")),
        &native_webhook::DOCUMENTS,
        "blocked",
    )
    .await;
}

#[tokio::test]
async fn confirmed_context_remap_replay_and_join_share_the_installed_contract() {
    let fixture = Installed::new_context(
        Path::new(env!("CARGO_BIN_EXE_native-webhook")),
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../connectors/native-webhook/simulate.py"),
        &native_webhook::DOCUMENTS,
        native_webhook::manifest,
    );
    kyubi_sql_sink::qualification::context(fixture).await;
}

#[test]
fn cli_inventory_matches_the_context_capable_backend_and_library_inventory() {
    let fingerprint = "0".repeat(64);
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_native-webhook"))
        .args([
            "--package-manifest",
            "native-webhook.exe",
            &fingerprint,
            "1",
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let actual: toml::Value = toml::from_str(std::str::from_utf8(&output.stdout).unwrap()).unwrap();
    let expected = toml::Value::try_from(
        native_webhook::manifest("native-webhook.exe".into(), fingerprint, 1).unwrap(),
    )
    .unwrap();
    assert_eq!(actual, expected);
}
