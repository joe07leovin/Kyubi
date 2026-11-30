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
/// `n` readings of one point of the sample log: the records its write profile writes.
fn readings(n: i64) -> Vec<kyubi_core::Envelope> {
    let mut chain = kyubi_core::Chain::new(kyubi_core::testing::sample_log());
    (1..=n)
        .map(|i| {
            chain
                .append(kyubi_context_contract::testing::reading(1000 + i, i, true))
                .unwrap()
        })
        .collect()
}
#[tokio::test]
async fn installed_sink_shared_contract() {
    kyubi_sink_process::conformance::contract(fixture(None), fixture(None), fixture(None)).await;
}
#[tokio::test]
async fn replay_and_lost_confirmation_keep_exact_remote_rows() {
    // Readings, the records its write profile writes; each receipt is the sealed record's hash
    // its audit headers carry.
    kyubi_sql_sink::qualification::replay_with(fixture(None), &readings(4), |e| {
        e.hash().to_string()
    })
    .await;
}
#[tokio::test]
async fn undeclared_shape_is_refused_before_connect() {
    let mut settings = native_webhook::DOCUMENTS
        .declaration()
        .unwrap()
        .initial_draft()
        .unwrap();
    settings.values.insert("format".into(), "undeclared".into());
    assert!(native_webhook::DOCUMENTS.validate(&settings).is_err());
}
/// A webhook saved before hole 60, in either form it served (readable evidence, or sealed
/// JSON), carries into this version's one format setting, by the package's data; as saved it
/// does not load. The new package keeps the shapes it carries (its upgrade is admitted).
#[test]
fn a_saved_webhook_of_either_earlier_form_carries_into_the_format() {
    use kyubi_adapter_contract::adapter_versions::{Compatibility, FORMAT};
    let declaration = native_webhook::DOCUMENTS.declaration().unwrap();
    let compatibility = native_webhook::DOCUMENTS.compatibility().unwrap();
    for old in ["readable-evidence-v2", "sealed-json-v1"] {
        let mut saved = declaration.initial_draft().unwrap();
        saved.values.remove(FORMAT).unwrap();
        saved.values.insert("payload_shape".into(), old.into());
        saved.values.insert("layout".into(), "shipped".into());
        assert!(declaration.validate_draft_details(&saved).is_err());
        let (carried, said) = compatibility.carry(&declaration, &saved).unwrap().unwrap();
        native_webhook::DOCUMENTS.validate(&carried).unwrap();
        assert_eq!(carried.values[FORMAT], "readable-json@2", "{said:?}");
    }
    let earlier: Compatibility = toml::from_str(
        r#"
[[speaks]]
label = "Webhook receiver"
accepted = ["idempotent-post-v1"]
[[serves]]
level = "idempotent-post-v1"
shape = "readable-evidence-v2"
[[serves]]
level = "idempotent-post-v1"
shape = "sealed-json-v1"
"#,
    )
    .unwrap();
    compatibility.preserves(&earlier).unwrap();
}
#[tokio::test]
async fn missing_confirmation_never_advances_remote_rows() {
    kyubi_sql_sink::qualification::blocked_with(fixture(None), &readings(4)).await;
}
#[tokio::test]
async fn http_failure_and_redirect_never_confirm() {
    use kyubi_sink_process::DeliveryFactory;
    let f = fixture(None);
    let log = kyubi_core::testing::sample_log();
    let bytes = readings(1)
        .iter()
        .map(kyubi_core::Envelope::to_wire)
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
    use kyubi_sink_process::conformance::Fixture;
    kyubi_sink_process::conformance::context_contract(fixture.as_ref(), &fixture.policy()).await;
    // What the receiver kept: each context set as one message of its write profile, and each
    // reading resolved against the context in force at its position (the fixture's second
    // reading names a point no context holds: its context fields are no value).
    let documents: Vec<serde_json::Value> =
        std::fs::read_to_string(fixture.directory().join("receipts.documents.jsonl"))
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
    let sets: Vec<&serde_json::Value> = documents
        .iter()
        .filter(|d| d["context"].get("set").is_some())
        .collect();
    assert_eq!(
        sets.iter()
            .map(|d| d["context"]["version"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["approved-a", "approved-b"]
    );
    let machines: Vec<&serde_json::Value> = documents
        .iter()
        .filter(|d| d.get("readable").is_some())
        .map(|d| &d["context"]["machine"])
        .collect();
    assert_eq!(
        machines,
        [
            &serde_json::json!("tank"),
            &serde_json::Value::Null,
            &serde_json::json!("tank")
        ]
    );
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

#[tokio::test]
async fn encrypted_wal_keeps_readable_webhook_fields() {
    let f = fixture(None);
    kyubi_sql_sink::qualification::encrypted_with(&f, |e| e.hash().to_string()).await;
    let body = std::fs::read_to_string(f.receipts().with_extension("documents.jsonl")).unwrap();
    let row: serde_json::Value = serde_json::from_str(body.trim()).unwrap();
    // The opened record is written by the write profile: the device clock as the reading's time.
    assert_eq!(row["readable"]["point"], "temperature");
    assert_eq!(row["readable"]["value"], 42);
    assert_eq!(row["readable"]["time"], 1_700_000_000_000_i64);
}
/// A value written as no value (NaN where webhook has none) is counted when the delivery is
/// confirmed, and handed to the host with the confirmation through the package's own pipe;
/// a delivery whose confirmation was lost counts nothing.
#[tokio::test]
async fn a_non_finite_number_is_counted_as_a_lost_value_on_delivery() {
    use kyubi_clr::seal::Typed;
    let records = kyubi_clr::writer::matrix::readings_in_context(&[
        Typed::F64(1.5),
        Typed::F64(f64::NAN),
        Typed::F64(2.5),
    ]);
    let lost = kyubi_sql_sink::qualification::lost_on_delivery(fixture(None), &records)
        .await
        .unwrap();
    assert_eq!(lost.values, 1, "{lost:?}");
    assert_eq!(lost.at, 3, "the NaN's record");
    assert_eq!(lost.reason, "a non-finite number written as no value");
    // Finite values in context lose nothing.
    let records = kyubi_clr::writer::matrix::readings_in_context(&[Typed::F64(1.5)]);
    assert_eq!(
        kyubi_sql_sink::qualification::lost_on_delivery(fixture(None), &records).await,
        None
    );
}
