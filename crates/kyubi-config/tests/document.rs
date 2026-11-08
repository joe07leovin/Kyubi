//! Reviewed settings documents preserve the existing revision authority.
#![allow(clippy::unwrap_used)]
use kyubi_config::{Database, bootstrap_policy, document::*};
use kyubi_core::{ActorId, TimestampMs, configuration::*};
use std::num::NonZeroU64;

#[test]
fn file_and_interactive_updates_share_validation_cas_and_preserved_history() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.db");
    let mut db = Database::open(&path, bootstrap_policy().unwrap(), TimestampMs::new(1)).unwrap();
    let initial = db.snapshot().unwrap();
    let mut file = Document::new(&initial);
    file.policy.ui.freshness_ms = NonZeroU64::new(750).unwrap();
    let encoded = file.encode().unwrap();
    let parsed = Document::parse(encoded.as_bytes()).unwrap();
    assert_eq!(parsed.expected().unwrap(), initial.revision);
    let next = db
        .update(
            parsed.expected().unwrap(),
            parsed.policy,
            ActorId::new("file-editor").unwrap(),
            TimestampMs::new(2),
        )
        .unwrap();
    assert_eq!(next.policy.ui.freshness_ms.get(), 750);
    assert_eq!(next.parent, Some(initial.revision));
    assert_eq!(
        db.update(
            initial.revision,
            initial.policy,
            ActorId::new("tui-editor").unwrap(),
            TimestampMs::new(3)
        ),
        Err(ConfigurationError::Stale)
    );
    drop(db);
    let reopened = Database::read(&path).unwrap();
    assert_eq!(reopened.snapshot().unwrap(), next);
    assert_eq!(
        reopened
            .history(next.revision, std::num::NonZeroUsize::new(10).unwrap())
            .unwrap(),
        vec![next, initial]
    );
    assert_ne!(
        Document::review_digest(encoded.as_bytes()),
        Document::review_digest(format!("{encoded}\n# edited after review\n").as_bytes())
    );
}

#[test]
fn invalid_documents_never_receive_defaults() {
    let policy = bootstrap_policy().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("settings.db"), policy, TimestampMs::new(1)).unwrap();
    let text = Document::new(&db.snapshot().unwrap()).encode().unwrap();
    for bad in [
        text.replace("version = 6", "version = 99"),
        text.replace("freshness_ms = 5000", "freshness_ms = 0"),
        text.replace("freshness_ms = 5000", "unknown_field = 5000"),
        text.replace(
            "freshness_ms = 5000",
            "freshness_ms = 5000\nfreshness_ms = 750",
        ),
        "".to_owned(),
    ] {
        assert!(Document::parse(bad.as_bytes()).is_err());
    }
    assert_eq!(
        Document::parse(&vec![b' '; MAX_DOCUMENT_BYTES + 1]).unwrap_err(),
        ConfigurationError::Capacity
    );
    assert_eq!(db.snapshot().unwrap().policy, policy);
}

#[test]
fn legacy_files_receive_frozen_compatibility_but_missing_current_settings_are_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(
        &dir.path().join("settings.db"),
        bootstrap_policy().unwrap(),
        TimestampMs::new(1),
    )
    .unwrap();
    let snapshot = db.snapshot().unwrap();
    let modern = Document::new(&snapshot).encode().unwrap();
    let v3 = modern
        .split("[policy.collector]")
        .next()
        .unwrap()
        .replace("version = 6", "version = 3");
    assert_eq!(
        Document::parse(v3.as_bytes()).unwrap().policy,
        snapshot.policy
    );
    let no_host = modern.split("[policy.collector]").next().unwrap();
    assert!(Document::parse(no_host.as_bytes()).is_err());
    let incomplete = modern.split("[policy.planning]").next().unwrap();
    assert!(Document::parse(incomplete.as_bytes()).is_err());
    let v2 = incomplete.replace("version = 6", "version = 2");
    let upgraded_v2 = Document::parse(v2.as_bytes()).unwrap();
    assert_eq!(upgraded_v2.policy, snapshot.policy);
    let old = modern
        .split("[policy.recovery]")
        .next()
        .unwrap()
        .replace("version = 6", "version = 1");
    let upgraded = Document::parse(old.as_bytes()).unwrap();
    assert_eq!(upgraded.expected().unwrap(), snapshot.revision);
    assert_eq!(upgraded.policy, snapshot.policy);
    assert!(upgraded.encode().unwrap().contains("version = 6"));
}

#[test]
fn supervision_documents_are_strict_and_v4_uses_frozen_compatibility() {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(
        &dir.path().join("settings.db"),
        bootstrap_policy().unwrap(),
        TimestampMs::new(1),
    )
    .unwrap();
    let original = Document::new(&db.snapshot().unwrap()).encode().unwrap();
    let mut value: toml::Value = toml::from_str(&original).unwrap();
    value["policy"]["supervision"]["control_queue"] = toml::Value::Integer(2);
    let parsed = Document::parse(toml::to_string(&value).unwrap().as_bytes()).unwrap();
    assert_eq!(parsed.policy.supervision.control_queue.get(), 2);
    for field in ["control_queue", "readiness_poll_ms", "reap_interval_ms"] {
        let mut bad = value.clone();
        bad["policy"]["supervision"]
            .as_table_mut()
            .unwrap()
            .remove(field);
        assert!(Document::parse(toml::to_string(&bad).unwrap().as_bytes()).is_err());
        let mut bad = value.clone();
        bad["policy"]["supervision"][field] = toml::Value::Integer(0);
        assert!(Document::parse(toml::to_string(&bad).unwrap().as_bytes()).is_err());
    }
    for (field, ceiling) in [
        (
            "control_queue",
            parsed.policy.admission.max_capacity.get() as u64,
        ),
        (
            "readiness_poll_ms",
            parsed.policy.admission.max_timer_ms.get(),
        ),
        (
            "reap_interval_ms",
            parsed.policy.admission.max_timer_ms.get(),
        ),
    ] {
        assert!(
            kyubi_config::with_numeric_value(
                parsed.policy,
                &format!("supervision.{field}"),
                ceiling + 1
            )
            .is_err()
        );
    }
    value["policy"]
        .as_table_mut()
        .unwrap()
        .remove("supervision");
    assert!(Document::parse(toml::to_string(&value).unwrap().as_bytes()).is_err());
    value["policy"].as_table_mut().unwrap().remove("inspection");
    value["version"] = toml::Value::Integer(4);
    let old = Document::parse(toml::to_string(&value).unwrap().as_bytes()).unwrap();
    assert_eq!(old.policy.supervision.control_queue.get(), 4);
    assert!(old.encode().unwrap().contains("version = 6"));
}

#[test]
fn inspection_documents_are_strict_and_v5_uses_frozen_values() {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(
        &dir.path().join("settings.db"),
        bootstrap_policy().unwrap(),
        TimestampMs::new(1),
    )
    .unwrap();
    let snapshot = db.snapshot().unwrap();
    let text = Document::new(&snapshot).encode().unwrap();
    let mut value: toml::Value = toml::from_str(&text).unwrap();
    value["policy"]["inspection"]["page_records"] = toml::Value::Integer(2);
    assert_eq!(
        Document::parse(toml::to_string(&value).unwrap().as_bytes())
            .unwrap()
            .policy
            .inspection
            .page_records
            .get(),
        2
    );
    for field in [
        "page_records",
        "scan_records",
        "query_max_bytes",
        "detail_text_max_bytes",
        "payload_hex_preview_bytes",
        "scalar_decode_max_bytes",
        "opaque_hex_preview_bytes",
        "read_name_width",
    ] {
        let mut bad = value.clone();
        bad["policy"]["inspection"]
            .as_table_mut()
            .unwrap()
            .remove(field);
        assert!(Document::parse(toml::to_string(&bad).unwrap().as_bytes()).is_err());
        let mut bad = value.clone();
        bad["policy"]["inspection"][field] = toml::Value::Integer(0);
        assert!(Document::parse(toml::to_string(&bad).unwrap().as_bytes()).is_err());
    }
    value["policy"].as_table_mut().unwrap().remove("inspection");
    assert!(Document::parse(toml::to_string(&value).unwrap().as_bytes()).is_err());
    value["version"] = toml::Value::Integer(5);
    let legacy = Document::parse(toml::to_string(&value).unwrap().as_bytes()).unwrap();
    assert_eq!(legacy.policy.inspection, snapshot.policy.inspection);
    assert!(legacy.encode().unwrap().contains("version = 6"));
}
