//! The shared source suite, end to end through the host and the log, against a real
//! PostgreSQL started by connectors/native-sql-in/simulate.py.
#![allow(clippy::unwrap_used)]

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs PostgreSQL installed (initdb on PATH or in the usual folders)"]
async fn installed_shared_source_contract() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    kyubi_source_conformance::conformance::qualify_smoke(
        std::path::Path::new(env!("CARGO_BIN_EXE_native-sql-in")),
        native_sql_in::manifest,
        &root.join("connectors/native-sql-in/smoke.toml"),
        "native-sql-in",
    )
    .await;
}

#[test]
fn the_manifest_declares_a_positioned_read_only_source() {
    let manifest = native_sql_in::manifest("native-sql-in".into(), "0".repeat(64), 1).unwrap();
    assert_eq!(manifest.id, "native-sql-in");
    assert!(manifest.position_bytes.is_some_and(|b| b.get() >= 1024));
    manifest.validate_position().unwrap();
    let fields: Vec<_> = manifest
        .credentials
        .iter()
        .map(|c| c.field.as_str())
        .collect();
    assert_eq!(fields, ["username", "password"]);
}

#[test]
fn every_dialect_version_label_is_declared() {
    let manifest = native_sql_in::manifest("native-sql-in".into(), "0".repeat(64), 1).unwrap();
    for (id, _) in native_sql_in::profile::DIALECTS {
        let dialect = native_sql_in::profile::Dialect::named(id).unwrap();
        let mut seen = manifest.compatibility.unannounced();
        for v in &dialect.versions {
            let peer = seen.iter_mut().find(|p| p.label == v.label).unwrap();
            peer.version = Some("16.15".into());
        }
        manifest
            .compatibility
            .check_peer(&seen)
            .unwrap_or_else(|e| panic!("{id}: {e}"));
    }
}
