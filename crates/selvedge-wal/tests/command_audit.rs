//! Real WAL persistence of typed command audit, including failed durable approval.
#![allow(clippy::unwrap_used)]
use selvedge_core::testing::{RecordingAlarms, command as f};
use selvedge_core::{Limit, LogReplay, LogStore, Record, RowReader, verify};
use selvedge_wal::testing::{Fault, FaultyStorage};
use selvedge_wal::{LogMode, Sealing, WalConfig, WalReader, WalWriter};
use std::sync::Arc;
fn config(path: &std::path::Path, storage: &FaultyStorage) -> WalConfig {
    WalConfig::builder(
        path,
        f::log(),
        LogMode::Sealing,
        Arc::new(RecordingAlarms::new()),
    )
    .storage(Arc::new(storage.clone()))
    .build()
    .unwrap()
}
#[tokio::test]
async fn request_approval_and_refusal_survive_reopen_and_verify() {
    let dir = tempfile::tempdir().unwrap();
    let storage = FaultyStorage::new();
    storage.set_filesystem("ext4");
    let mut writer = WalWriter::<Sealing>::open(config(dir.path(), &storage))
        .await
        .unwrap();
    let expected = f::records();
    let mut sealed = Vec::new();
    for record in expected.clone() {
        sealed.extend(writer.append(vec![record]).await.unwrap());
    }
    writer.close().await.unwrap();
    let reader = WalReader::open_detached(config(dir.path(), &storage)).unwrap();
    let recovered = reader
        .rows_since(None, Limit::new(10).unwrap())
        .await
        .unwrap();
    assert_eq!(recovered, sealed);
    assert_eq!(
        recovered
            .iter()
            .map(|e| e.record().clone())
            .collect::<Vec<_>>(),
        expected
    );
    assert!(verify(&f::log(), recovered.clone()).unwrap().is_some());
    assert!(verify(&selvedge_core::LogId::raw(f::log().edge), recovered).is_err());
}
#[tokio::test]
async fn a_failed_approval_flush_never_publishes_approval_and_poison_stops_further_audit() {
    let dir = tempfile::tempdir().unwrap();
    let storage = FaultyStorage::new();
    storage.set_filesystem("ext4");
    let mut writer = WalWriter::<Sealing>::open(config(dir.path(), &storage))
        .await
        .unwrap();
    // Create the first segment before injecting the approval's data flush fault.
    let records = f::records();
    writer.append(vec![records[0].clone()]).await.unwrap();
    let head = writer.head();
    storage.inject(Fault::SyncFail);
    assert!(writer.append(vec![records[1].clone()]).await.is_err());
    assert_eq!(writer.head(), head);
    let visible = writer
        .reader()
        .rows_since(None, Limit::new(10).unwrap())
        .await
        .unwrap();
    assert_eq!(visible.len(), 1);
    assert!(matches!(visible[0].record(),Record::CommandAudit(a) if !a.is_approved()));
    assert!(writer.append(vec![records[2].clone()]).await.is_err());
    // Bytes of an unacknowledged approval may survive recovery; they are never
    // proof of device execution. The gateway must reconcile, not replay writes.
}
