//! Same installed sink suite plus remote receipt and lost-confirmation checks.
#![allow(clippy::unwrap_used)]
use kyubi_sql_sink::qualification::Installed;
use std::{path::Path, sync::Arc};
fn fixture(version: Option<&str>) -> Arc<Installed> {
    Installed::new(
        Path::new(env!("CARGO_BIN_EXE_native-mysql")),
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../connectors/native-mysql/simulate.py"),
        &native_mysql::DOCUMENTS,
        native_mysql::manifest,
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
    let mut settings = native_mysql::DOCUMENTS
        .declaration()
        .unwrap()
        .initial_draft()
        .unwrap();
    settings
        .values
        .insert("payload_shape".into(), "undeclared".into());
    assert!(native_mysql::DOCUMENTS.validate(&settings).is_err());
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
async fn data_profiles_contract() {
    kyubi_sql_sink::qualification::profiles(
        Path::new(env!("CARGO_BIN_EXE_native-mysql")),
        &native_mysql::DOCUMENTS,
        "contract",
    )
    .await;
}
#[tokio::test]
async fn data_profiles_replay() {
    kyubi_sql_sink::qualification::profiles(
        Path::new(env!("CARGO_BIN_EXE_native-mysql")),
        &native_mysql::DOCUMENTS,
        "replay",
    )
    .await;
}
#[tokio::test]
async fn data_profiles_blocked() {
    kyubi_sql_sink::qualification::profiles(
        Path::new(env!("CARGO_BIN_EXE_native-mysql")),
        &native_mysql::DOCUMENTS,
        "blocked",
    )
    .await;
}

#[test]
fn source_profile_native_process_probe() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let output = std::process::Command::new(
        std::env::var_os("KYUBI_TEST_PLUGIN_PYTHON").unwrap_or_else(|| "python3".into()),
    )
    .current_dir(&root)
    .arg(root.join("crates/kyubi-poll-source/tests/probe.py"))
    .arg(root.join("connectors/native-sql-in/smoke.toml"))
    .args([
        "--case",
        "native-sql-in-mysql",
        "--binary",
        env!("CARGO_BIN_EXE_native-mysql"),
    ])
    .output()
    .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}
#[tokio::test(flavor = "multi_thread")]
async fn source_profile_shared_contract() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    kyubi_source_process::conformance::qualify_smoke(
        Path::new(env!("CARGO_BIN_EXE_native-mysql")),
        kyubi_sql_sink::source::manifest,
        &root.join("connectors/native-sql-in/smoke.toml"),
        "native-sql-in-mysql",
    )
    .await;
}

#[tokio::test]
async fn confirmed_context_remap_replay_and_join_share_the_installed_contract() {
    let fixture = Installed::new_context(
        Path::new(env!("CARGO_BIN_EXE_native-mysql")),
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../connectors/native-mysql/simulate.py"),
        &native_mysql::DOCUMENTS,
        native_mysql::manifest,
    );
    kyubi_sql_sink::qualification::context(fixture).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn sealed_through_shared_replay() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    kyubi_source_process::conformance::qualify_replay_smoke(
        Path::new(env!("CARGO_BIN_EXE_native-mysql")),
        kyubi_sql_sink::source::manifest,
        &root.join("connectors/native-sql-in/smoke.toml"),
        "native-sql-in-mysql",
    )
    .await;
}
