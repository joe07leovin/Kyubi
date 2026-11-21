//! Disposable settings revisions: no demo files, mappings or WALs are opened.
#![allow(clippy::unwrap_used)]
use kyubi_adapter_contract::configuration::*;
use kyubi_config::*;
use kyubi_core::{ActorId, TimestampMs};
use std::num::{NonZeroU64, NonZeroUsize};
fn actor() -> ActorId {
    ActorId::new("configuration-test").unwrap()
}
#[test]
fn bootstrap_is_once_and_two_editors_cannot_overwrite_each_other() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.db");
    let seed = bootstrap_policy().unwrap();
    let mut first = Database::open(&path, seed, TimestampMs::new(1)).unwrap();
    let initial = first.snapshot().unwrap();
    let mut other_seed = seed;
    other_seed.runtime.live_queue = NonZeroUsize::new(19).unwrap();
    let mut second = Database::open(&path, other_seed, TimestampMs::new(2)).unwrap();
    assert_eq!(second.snapshot().unwrap(), initial);
    let mut changed = seed;
    changed.runtime.live_queue = NonZeroUsize::new(17).unwrap();
    let next = first
        .update(initial.revision, changed, actor(), TimestampMs::new(3))
        .unwrap();
    assert_eq!(next.parent, Some(initial.revision));
    assert_eq!(next.by, actor());
    assert_eq!(
        second.update(initial.revision, other_seed, actor(), TimestampMs::new(4)),
        Err(ConfigurationError::Stale)
    );
    assert_eq!(second.snapshot().unwrap(), next);
    drop(first);
    drop(second);
    let reader = Database::read(&path).unwrap();
    assert_eq!(reader.snapshot().unwrap(), next);
    assert_eq!(
        reader
            .history(next.revision, NonZeroUsize::new(10).unwrap())
            .unwrap(),
        vec![next, initial]
    );
}
#[test]
fn corrupt_or_missing_database_never_uses_the_shipped_seed() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.db");
    assert!(matches!(
        Database::read(&path),
        Err(ConfigurationError::Unavailable)
    ));
    assert!(!path.exists());
    let store = Database::open(&path, bootstrap_policy().unwrap(), TimestampMs::new(1)).unwrap();
    drop(store);
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute("UPDATE revisions SET body=?", [b"{}".as_slice()])
        .unwrap();
    drop(db);
    assert!(matches!(
        Database::open(&path, bootstrap_policy().unwrap(), TimestampMs::new(2)),
        Err(ConfigurationError::Invalid)
    ));
    assert!(matches!(
        Database::read(&path),
        Err(ConfigurationError::Invalid)
    ));
    let db = rusqlite::Connection::open(&path).unwrap();
    let retained: Vec<u8> = db
        .query_row("SELECT body FROM revisions", [], |r| r.get(0))
        .unwrap();
    assert_eq!(retained, b"{}");
}
#[test]
fn ui_edits_do_not_change_runtime_identity_and_invalid_values_are_refused() {
    let seed = bootstrap_policy().unwrap();
    let original = runtime_digest(&seed).unwrap();
    let mut changed = seed;
    changed.ui.freshness_ms = NonZeroU64::new(900).unwrap();
    assert_eq!(runtime_digest(&changed).unwrap(), original);
    changed.recovery.job_capacity = NonZeroUsize::new(3).unwrap();
    assert_ne!(runtime_digest(&changed).unwrap(), original);
    changed = seed;
    changed.runtime.live_queue = NonZeroUsize::new(17).unwrap();
    assert_ne!(runtime_digest(&changed).unwrap(), original);
    changed.ui.business_catalog_capacity = NonZeroUsize::new(1_000_001).unwrap();
    assert_eq!(changed.validate(), Err(ConfigurationError::Invalid));
}
#[test]
fn full_database_preserves_the_last_revision_and_never_deletes_history() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.db");
    let mut seed = bootstrap_policy().unwrap();
    seed.repository.max_database_bytes = NonZeroUsize::new(65536).unwrap();
    let mut store = Database::open(&path, seed, TimestampMs::new(1)).unwrap();
    let mut last = store.snapshot().unwrap();
    let mut filled = false;
    for step in 2..100 {
        let mut next = last.policy;
        next.ui.history_seconds = std::num::NonZeroU32::new(step).unwrap();
        match store.update(
            last.revision,
            next,
            actor(),
            TimestampMs::new(i64::from(step)),
        ) {
            Ok(snapshot) => last = snapshot,
            Err(ConfigurationError::Capacity) => {
                filled = true;
                break;
            }
            Err(error) => panic!("unexpected fixture storage error: {error}"),
        }
    }
    assert!(filled);
    assert_eq!(store.snapshot().unwrap(), last);
    assert!(
        store
            .history(last.revision, NonZeroUsize::new(1000).unwrap())
            .unwrap()
            .len()
            > 1
    );
    drop(store);
    assert_eq!(Database::read(&path).unwrap().snapshot().unwrap(), last);
}

#[test]
fn truncated_existing_store_is_not_reseeded() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.db");
    std::fs::write(&path, []).unwrap();
    assert!(matches!(
        Database::open(&path, bootstrap_policy().unwrap(), TimestampMs::new(1)),
        Err(ConfigurationError::Invalid)
    ));
    assert_eq!(std::fs::metadata(path).unwrap().len(), 0);
}

#[test]
fn recovery_admission_rejects_impossible_percentage_and_unbounded_capacity() {
    let mut policy = bootstrap_policy().unwrap();
    policy.recovery.live_busy_percent = std::num::NonZeroU32::new(101).unwrap();
    assert_eq!(policy.validate(), Err(ConfigurationError::Invalid));
    policy.recovery.live_busy_percent = std::num::NonZeroU32::new(75).unwrap();
    policy.recovery.job_capacity = NonZeroUsize::new(1_000_001).unwrap();
    assert_eq!(policy.validate(), Err(ConfigurationError::Invalid));
}

#[test]
fn planner_defaults_have_one_asset_and_unsafe_chunk_counts_are_rejected() {
    // That the planner defaults and these settings are one asset is checked in kyubi-history.
    let policy = bootstrap_policy().unwrap();
    assert!(with_numeric_value(policy, "planning.skew_margin_ms", 0).is_ok());
    assert!(with_numeric_value(policy, "planning.chunk_span_ms", 1).is_err());
    let mut safe = policy;
    safe.planning.max_age_ms = NonZeroU64::new(1000).unwrap();
    safe.planning.skew_margin_ms = 0;
    safe.planning.chunk_span_ms = NonZeroU64::new(1).unwrap();
    safe.planning.max_chunks = NonZeroUsize::new(1000).unwrap();
    assert!(safe.validate().is_ok());
    safe.planning.max_chunks = NonZeroUsize::new(999).unwrap();
    assert_eq!(
        safe.validate(),
        Err(ConfigurationError::PlanningCapacity {
            required: 1000,
            allowed: 999
        })
    );
}

#[test]
fn all_host_groups_share_validation_revision_and_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.db");
    let mut db = Database::open(&path, bootstrap_policy().unwrap(), TimestampMs::new(1)).unwrap();
    let original = db.snapshot().unwrap();
    let mut candidate = original.policy;
    for (name, value) in [
        ("collector.slow_append_ms", 7),
        ("collector.default_dedupe_skew_ms", 0),
        ("collector.lookup_window_records", 3),
        ("collector.lookup_yield_records", 2),
        ("storage.reader_chunk_bytes", 1),
        ("storage.replay_queue", 1),
        ("storage.batch_records", 2),
        ("ingress.request_timeout_ms", 25),
        ("ingress.max_in_flight", 1),
        ("publishing.retry_ms", 17),
        ("publishing.idle_ack_ms", 3),
        ("gateway.health_ms", 23),
        ("gateway.observation_rows", 7),
        ("presentation.follow_name_width", 17),
        ("presentation.workbook_spare_rows", 3),
        ("presentation.workbook_grey", 0),
    ] {
        candidate = with_numeric_value(candidate, name, value).unwrap();
    }
    assert!(with_numeric_value(candidate, "storage.replay_queue", 0).is_err());
    assert!(with_numeric_value(candidate, "gateway.observation_rows", 10001).is_err());
    assert!(with_numeric_value(candidate, "presentation.workbook_extra_width", 256).is_err());
    assert!(with_numeric_value(candidate, "presentation.workbook_grey", 0x1000000).is_err());
    assert!(with_numeric_value(candidate, "storage.segment_bytes", 1).is_err());
    let next = db
        .update(original.revision, candidate, actor(), TimestampMs::new(2))
        .unwrap();
    assert!(
        db.update(original.revision, candidate, actor(), TimestampMs::new(3))
            .is_err()
    );
    drop(db);
    assert_eq!(Database::read(&path).unwrap().snapshot().unwrap(), next);
    assert_ne!(
        runtime_digest(&candidate).unwrap(),
        runtime_digest(&original.policy).unwrap()
    );
    let mut display = original.policy;
    display.presentation = candidate.presentation;
    assert_eq!(
        runtime_digest(&display).unwrap(),
        runtime_digest(&original.policy).unwrap()
    );
}

#[test]
fn admission_budgets_are_reviewable_policy_and_cannot_invalidate_saved_values() {
    let seed = bootstrap_policy().unwrap();
    let wider = with_numeric_value(seed, "admission.max_capacity", 2000000).unwrap();
    assert_eq!(wider.admission.max_capacity.get(), 2000000);
    assert!(with_numeric_value(seed, "admission.max_capacity", 1).is_err());
    assert!(with_numeric_value(seed, "admission.max_timer_ms", 1).is_err());
    assert!(with_numeric_value(seed, "admission.min_database_bytes", 1073741825).is_err());
    assert!(with_numeric_value(seed, "admission.max_capacity", u64::MAX).is_err());
    assert!(with_numeric_value(seed, "admission.max_timer_ms", u64::MAX).is_err());
}
