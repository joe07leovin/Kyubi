//! A log opened again in the same process verifies only what was sealed since this process last
//! verified it (audit N11); a file that no longer matches is verified in full again.

// Test-only file: fixtures are valid by construction.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use kyubi_core::LogStore;
use kyubi_core::testing::{RecordingAlarms, sample_log, sample_records};
use kyubi_wal::{LogMode, Verified, WalConfig, WalConfigBuilder, WalWriter, open};

/// One process's memory of what it verified, as the composition root gives it to every log.
fn builder(dir: &std::path::Path, verified: &Arc<Verified>) -> WalConfigBuilder {
    WalConfig::builder(
        dir,
        sample_log(),
        LogMode::Sealing,
        Arc::new(RecordingAlarms::new()),
    )
    .plaintext("test fixture")
    .verified(verified.clone())
    .allow_unsafe_storage(true)
    // Several segments, so a prefix spans sealed ones and the open one.
    .max_batch_bytes(2048)
    .max_segment_bytes(4096)
}

async fn seal(dir: &std::path::Path, verified: &Arc<Verified>, from: u64, to: u64) {
    let mut w = WalWriter::open(builder(dir, verified).build().unwrap())
        .await
        .unwrap();
    for at in (from..to).step_by(10) {
        w.append(sample_records(at..(at + 10).min(to)))
            .await
            .unwrap();
    }
    w.close().await.unwrap();
}

#[tokio::test]
async fn a_second_open_verifies_only_what_was_sealed_since_the_first() {
    let dir = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let verified = Arc::new(Verified::default());
    seal(dir.path(), &verified, 1, 201).await;
    let first = open(builder(dir.path(), &verified).build().unwrap()).unwrap();
    assert_eq!(
        (first.report().records, first.report().verified),
        (200, 200)
    );
    assert!(first.report().segments > 2, "{}", first.report().segments);
    drop(first);

    seal(dir.path(), &verified, 201, 211).await;
    let second = open(builder(dir.path(), &verified).build().unwrap()).unwrap();
    assert_eq!(
        (second.report().records, second.report().verified),
        (210, 10)
    );
    let head = second.report().head;
    drop(second);

    // Nothing new: nothing to verify, the same head.
    let third = open(builder(dir.path(), &verified).build().unwrap()).unwrap();
    assert_eq!((third.report().records, third.report().verified), (210, 0));
    assert_eq!(third.report().head, head);
    drop(third);

    // A sealed segment that is no longer its verified length: everything is verified again,
    // and the damage is found.
    let mut segments: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "seg"))
        .collect();
    segments.sort();
    let sealed = &segments[0];
    let len = std::fs::metadata(sealed).unwrap().len();
    std::fs::OpenOptions::new()
        .write(true)
        .open(sealed)
        .unwrap()
        .set_len(len - 1)
        .unwrap();
    assert!(open(builder(dir.path(), &verified).build().unwrap()).is_err());
}

#[tokio::test]
async fn without_the_process_memory_every_open_verifies_everything() {
    let dir = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let first = Arc::new(Verified::default());
    seal(dir.path(), &first, 1, 51).await;
    assert_eq!(
        open(builder(dir.path(), &first).build().unwrap())
            .unwrap()
            .report()
            .verified,
        50
    );
    // Another process (another memory) verifies the whole log again.
    let other = Arc::new(Verified::default());
    assert_eq!(
        open(builder(dir.path(), &other).build().unwrap())
            .unwrap()
            .report()
            .verified,
        50
    );
}
