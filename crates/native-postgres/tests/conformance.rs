//! Same installed sink suite plus remote receipt and lost-confirmation checks.
#![allow(clippy::unwrap_used)]
use kyubi_sql_sink::qualification::Installed;
use std::{path::Path, sync::Arc};
fn fixture(version: Option<&str>) -> Arc<Installed> {
    Installed::new(
        Path::new(env!("CARGO_BIN_EXE_native-postgres")),
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../connectors/native-postgres/simulate.py"),
        &native_postgres::DOCUMENTS,
        native_postgres::manifest,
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
    let mut settings = native_postgres::DOCUMENTS
        .declaration()
        .unwrap()
        .initial_draft()
        .unwrap();
    settings
        .values
        .insert("payload_shape".into(), "undeclared".into());
    assert!(native_postgres::DOCUMENTS.validate(&settings).is_err());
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
        Path::new(env!("CARGO_BIN_EXE_native-postgres")),
        &native_postgres::DOCUMENTS,
        "contract",
    )
    .await;
}
#[tokio::test]
async fn data_profiles_replay() {
    kyubi_sql_sink::qualification::profiles(
        Path::new(env!("CARGO_BIN_EXE_native-postgres")),
        &native_postgres::DOCUMENTS,
        "replay",
    )
    .await;
}
#[tokio::test]
async fn data_profiles_blocked() {
    kyubi_sql_sink::qualification::profiles(
        Path::new(env!("CARGO_BIN_EXE_native-postgres")),
        &native_postgres::DOCUMENTS,
        "blocked",
    )
    .await;
}

#[tokio::test]
async fn confirmed_context_remap_replay_and_join_share_the_installed_contract() {
    let fixture = Installed::new_context(
        Path::new(env!("CARGO_BIN_EXE_native-postgres")),
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../connectors/native-postgres/simulate.py"),
        &native_postgres::DOCUMENTS,
        native_postgres::manifest,
    );
    kyubi_sql_sink::qualification::context(fixture).await;
}

#[tokio::test]
async fn hostile_values_are_stored_exactly_or_refused_never_run() {
    kyubi_sql_sink::qualification::hostile(fixture(None)).await;
}

#[tokio::test]
async fn data_profiles_hostile() {
    kyubi_sql_sink::qualification::profiles(
        Path::new(env!("CARGO_BIN_EXE_native-postgres")),
        &native_postgres::DOCUMENTS,
        "hostile",
    )
    .await;
}

#[tokio::test]
async fn encrypted_wal_keeps_readable_postgres_fields() {
    let f = fixture(None);
    std::fs::write(f.receipts().with_file_name("trace.on"), "").unwrap();
    kyubi_sql_sink::qualification::encrypted(&f).await;
    let trace = std::fs::read_to_string(f.receipts().with_file_name("trace.jsonl")).unwrap();
    let readable = trace
        .lines()
        .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
        .find(|entry| {
            entry["sql"]
                .as_str()
                .unwrap()
                .contains("INSERT INTO kyubi_evidence_readings")
        })
        .unwrap();
    let parameters = readable["params"].as_array().unwrap();
    for value in ["temperature", "42", "1700000000000", "1700000000001"] {
        assert!(
            parameters.iter().any(|parameter| parameter == value),
            "{readable}"
        );
    }
}

/// Every major from 14 through 18 opens; 13 and 19 are refused before any remote row.
#[tokio::test]
async fn majors_fourteen_through_eighteen_open_and_others_are_refused() {
    use kyubi_sink_process::DeliveryFactory;
    for accepted in ["14.13", "15.8", "16.4", "17.2", "18.0"] {
        let f = fixture(Some(accepted));
        assert!(
            f.open(&kyubi_core::testing::sample_log()).await.is_ok(),
            "{accepted}"
        );
    }
    for refused in ["13.16", "19.0"] {
        let f = fixture(Some(refused));
        let error = f
            .open(&kyubi_core::testing::sample_log())
            .await
            .err()
            .unwrap()
            .to_string();
        assert!(error.contains("announced"), "{refused}: {error}");
        assert!(f.rows().is_empty(), "{refused}");
    }
}

/// The output's Test applies the running output's version rule: a 17 server is accepted and
/// named, a 13 server is refused with what it announced and what the package accepts, and
/// neither Test stores a row.
#[tokio::test]
async fn the_test_checks_the_server_version_with_the_running_rule() {
    let log = kyubi_core::testing::sample_log();
    let accepted = fixture(Some("17.2"));
    let versions = accepted.host().check(&log).await.unwrap();
    assert_eq!(versions[0].version.as_deref(), Some("17.2"));
    assert!(accepted.rows().is_empty());
    let refused = fixture(Some("13.16"));
    let error = refused.host().check(&log).await.err().unwrap().to_string();
    assert!(error.contains("announced 13.16"), "{error}");
    assert!(error.contains("14"), "{error}");
    assert!(refused.rows().is_empty());
}

#[test]
fn driver_exposes_the_parameter_port_and_the_profile_supplies_transactions() {
    fn transport<T: kyubi_sql_sink::Connect + kyubi_sql_sink::Parameters>() {}
    fn transaction<T: kyubi_sql_sink::Database>() {}
    transport::<native_postgres::Postgres>();
    transaction::<kyubi_sql_sink::profile::Planned<native_postgres::Postgres>>();
}

#[test]
fn rules_log_can_be_routed_to_the_evidence_database() {
    use kyubi_adapter_contract::adapter_sink::Capability;
    let manifest = native_postgres::manifest("driver".into(), "11".repeat(32), 1).unwrap();
    assert!(
        manifest
            .sink
            .unwrap()
            .capabilities
            .contains(&Capability::Rules)
    );
}
