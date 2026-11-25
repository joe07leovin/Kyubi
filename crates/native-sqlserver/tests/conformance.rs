//! Same installed sink suite plus remote receipt and lost-confirmation checks.
#![allow(clippy::unwrap_used)]
use kyubi_sql_sink::qualification::Installed;
use std::{path::Path, sync::Arc};
fn fixture(version: Option<&str>) -> Arc<Installed> {
    Installed::new(
        Path::new(env!("CARGO_BIN_EXE_native-sqlserver")),
        &Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../connectors/native-sqlserver/simulate.py"),
        &native_sqlserver::DOCUMENTS,
        native_sqlserver::manifest,
        version,
    )
}
#[tokio::test]
async fn installed_sink_shared_contract() {
    kyubi_sink_conformance::conformance::contract(fixture(None), fixture(None), fixture(None))
        .await;
}
#[tokio::test]
async fn replay_and_lost_confirmation_keep_exact_remote_rows() {
    kyubi_sql_sink::qualification::replay(fixture(None)).await;
}
#[tokio::test]
async fn undeclared_shape_is_refused_before_connect() {
    let mut settings = native_sqlserver::DOCUMENTS
        .declaration()
        .unwrap()
        .initial_draft()
        .unwrap();
    settings
        .values
        .insert("payload_shape".into(), "undeclared".into());
    assert!(native_sqlserver::DOCUMENTS.validate(&settings).is_err());
}
#[tokio::test]
async fn unsupported_peer_is_refused_without_remote_rows() {
    use kyubi_sink_process::DeliveryFactory;
    let f = fixture(Some("0.1"));
    let error = f
        .open(&kyubi_core::testing::sample_log())
        .await
        .err()
        .unwrap()
        .to_string();
    assert!(error.contains("announced"), "{error}");
    assert!(f.rows().is_empty());
}
#[tokio::test]
async fn missing_confirmation_never_advances_remote_rows() {
    kyubi_sql_sink::qualification::blocked(fixture(None)).await;
}

#[tokio::test]
async fn confirmed_context_remap_replay_and_join_share_the_installed_contract() {
    let fixture = Installed::new_context(
        Path::new(env!("CARGO_BIN_EXE_native-sqlserver")),
        &Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../connectors/native-sqlserver/simulate.py"),
        &native_sqlserver::DOCUMENTS,
        native_sqlserver::manifest,
    );
    kyubi_sql_sink::qualification::context(fixture).await;
}

#[tokio::test]
async fn hostile_values_are_stored_exactly_or_refused_never_run() {
    kyubi_sql_sink::qualification::hostile(fixture(None)).await;
}
