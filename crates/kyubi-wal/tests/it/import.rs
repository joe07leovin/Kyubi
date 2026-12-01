//! The import writer (ADR 0004): the `LogImport` contract, forks, and the
//! rule that a receipt is never returned before `ACKED` is synced.

// Test-only file: fixtures are valid by construction.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use kyubi_core::testing::{
    RecordingAlarms, log_import_contract, replay_all, sample_log, sealed_chain,
};
use kyubi_core::{
    AlarmKind, AlarmSite, ChainHead, Envelope, ImportError, ImportReceipt, LogImport, LogReplay,
    RecordRef, SeqId, Severity, TimestampMs, verify,
};
use kyubi_wal::names::{ACKED_FILE, ACKED_TEMP_FILE};
use kyubi_wal::testing::{Fault, FaultyStorage, Op, WalImportFixture};
use kyubi_wal::{
    AckedHead, Importing, LogMode, OpenError, Sealing, WalConfig, WalConfigBuilder, WalError,
    WalWriter, framed_len,
};
use tempfile::TempDir;

use crate::common;
use common::global_events;

struct Env {
    dir: TempDir,
    faults: FaultyStorage,
    alarms: RecordingAlarms,
    /// The edge's chain being imported.
    source: Vec<Envelope>,
}

fn env() -> Env {
    let faults = FaultyStorage::new();
    faults.set_filesystem("ext4");
    Env {
        dir: tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap(),
        faults,
        alarms: RecordingAlarms::new(),
        source: sealed_chain(&sample_log(), 12),
    }
}

impl Env {
    fn builder(&self) -> WalConfigBuilder {
        WalConfig::builder(
            self.dir.path(),
            sample_log(),
            LogMode::Import,
            Arc::new(self.alarms.clone()),
        )
        .plaintext("test fixture")
        .storage(Arc::new(self.faults.clone()))
        .clock(Arc::new(|| TimestampMs::new(1_761_739_200_000)))
    }

    async fn writer(&self) -> WalWriter<Importing> {
        self.writer_with(self.builder()).await
    }

    async fn writer_with(&self, builder: WalConfigBuilder) -> WalWriter<Importing> {
        WalWriter::open(builder.build().unwrap()).await.unwrap()
    }

    /// Envelopes `from..=to` of the source (1-based ids).
    fn ids(&self, from: usize, to: usize) -> Vec<Envelope> {
        self.source[from - 1..to].to_vec()
    }

    fn head(&self, n: usize) -> ChainHead {
        ChainHead::of(&self.source[n - 1])
    }

    fn acked(&self) -> Option<AckedHead> {
        let bytes = std::fs::read(self.dir.path().join(ACKED_FILE)).ok()?;
        Some(AckedHead::decode(&bytes).unwrap())
    }

    fn acked_is(&self, n: usize) -> bool {
        self.acked() == Some(AckedHead::new(&sample_log(), self.head(n)))
    }
}

fn wal_error(e: &ImportError) -> &WalError {
    match e {
        ImportError::Storage(source) => source.downcast_ref::<WalError>().expect("a WalError"),
        other => panic!("expected a storage error, got {other:?}"),
    }
}

// --- The contract ---

#[tokio::test]
async fn the_import_writer_meets_the_log_import_contract() {
    let base = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    log_import_contract(WalImportFixture::new(base.path())).await;
}

// --- Normal operation ---

#[tokio::test]
async fn a_receipt_reports_the_head_recorded_in_acked() {
    let e = env();
    let mut w = e.writer().await;
    let receipt = w.import(e.ids(1, 3)).await.unwrap();
    assert_eq!(
        receipt,
        ImportReceipt {
            imported: 3,
            already_present: 0,
            head: Some(e.head(3))
        }
    );
    assert!(e.acked_is(3), "ACKED holds the head the receipt reports");
}

#[tokio::test]
async fn imports_roll_over_and_re_sends_are_checked_against_disk_after_reopening() {
    let e = env();
    let bytes: usize = e.ids(1, 2).iter().map(|e| framed_len(e.record())).sum();
    let builder = || {
        e.builder()
            .max_batch_bytes(bytes + 64)
            .max_segment_bytes((81 + bytes + 64) as u64)
    };
    let mut w = e.writer_with(builder()).await;
    for n in (1..=11).step_by(2) {
        w.import(e.ids(n, n + 1)).await.unwrap();
    }
    w.close().await.unwrap();
    let segments = std::fs::read_dir(e.dir.path())
        .unwrap()
        .filter(|d| {
            d.as_ref()
                .unwrap()
                .file_name()
                .to_string_lossy()
                .ends_with(".seg")
        })
        .count();
    assert!(segments >= 3, "{segments} segments");

    // After reopening, stored hashes come from disk, across segments.
    let mut w = e.writer_with(builder()).await;
    for n in (1..=11).step_by(2) {
        let receipt = w.import(e.ids(n, n + 1)).await.unwrap();
        assert_eq!((receipt.imported, receipt.already_present), (0, 2));
    }
    let all = replay_all(&w, SeqId::FIRST).await;
    assert_eq!(all, e.source);
    assert_eq!(verify(&sample_log(), &all).unwrap(), w.head());
}

// --- Forks ---

#[tokio::test]
async fn a_fork_is_rejected_with_an_error_log_and_a_critical_alarm_and_changes_nothing() {
    let e = env();
    let mut w = e.writer().await;
    w.import(e.ids(1, 4)).await.unwrap();
    let forged = Envelope::seal(
        e.source[2].id(),
        *e.source[1].hash(),
        e.source[0].record().clone(),
    );
    let mut batch = vec![forged.clone()];
    batch.extend(e.ids(4, 6));
    e.faults.clear_ops();

    let events = global_events();
    let result = w.import(batch).await;
    match result {
        Err(ImportError::Fork {
            log,
            id,
            stored,
            received,
        }) => {
            assert_eq!(log, sample_log());
            assert_eq!(id.get(), 3);
            assert_eq!(&stored, e.source[2].hash());
            assert_eq!(&received, forged.hash());
        }
        other => panic!("expected a fork, got {other:?}"),
    }
    let dir = e.dir.path().display().to_string();
    let events = events.lock().unwrap();
    let error = events
        .iter()
        .find(|ev| ev.level == tracing::Level::ERROR && ev.fields.get("dir") == Some(&dir))
        .expect("an error-level log for this WAL");
    assert!(error.message.contains("fork"), "{error:?}");
    assert_eq!(error.fields["id"], "3");
    drop(events);

    let alarms = e.alarms.alarms();
    assert_eq!(alarms.len(), 1);
    assert_eq!(alarms[0].severity(), Severity::Critical);
    assert_eq!(
        alarms[0].location,
        AlarmSite::Record(RecordRef {
            log: sample_log(),
            seq: SeqId::new(3).unwrap()
        })
    );
    assert!(matches!(alarms[0].kind, AlarmKind::Fork { .. }));
    assert!(
        e.faults.ops().iter().all(|o| !o.modifies()),
        "nothing written: {:?}",
        e.faults.ops()
    );
    assert_eq!(w.head(), Some(e.head(4)));
    assert!(!w.is_poisoned(), "a fork is the sender's problem, not ours");
}

// --- (1) A crash between the frames' sync and ACKED ---

#[tokio::test]
async fn after_a_crash_between_frames_and_acked_a_re_send_is_a_no_op() {
    for fault in [
        Fault::RenameFail,
        Fault::SyncFailFor {
            file: ACKED_TEMP_FILE,
        },
    ] {
        let e = env();
        let mut w = e.writer().await;
        w.import(e.ids(1, 3)).await.unwrap();

        // The frames of 4..=6 are synced; recording ACKED fails, so there
        // is no receipt. Dropping the writer without closing is the crash.
        e.faults.inject(fault);
        let err = w.import(e.ids(4, 6)).await.unwrap_err();
        assert!(
            matches!(wal_error(&err), WalError::Segment(_)),
            "{fault:?}: {err:?}"
        );
        drop(w);
        assert!(
            e.acked_is(3),
            "{fault:?}: ACKED is behind the synced frames"
        );

        // Restart: recovery keeps the synced frames; ACKED is behind, not ahead.
        let mut w = e.writer().await;
        assert_eq!(w.head(), Some(e.head(6)), "{fault:?}");

        // The edge never got a receipt, so it re-sends: a no-op that still
        // records ACKED before answering.
        let receipt = w.import(e.ids(4, 6)).await.unwrap();
        assert_eq!(
            receipt,
            ImportReceipt {
                imported: 0,
                already_present: 3,
                head: Some(e.head(6))
            },
            "{fault:?}"
        );
        assert!(e.acked_is(6), "{fault:?}");
        let all = replay_all(&w, SeqId::FIRST).await;
        assert_eq!(all, e.ids(1, 6), "{fault:?}: nothing duplicated");
    }
}

// --- (2) No receipt before ACKED is synced ---

#[tokio::test]
async fn acked_is_synced_and_renamed_before_the_receipt_is_returned() {
    let e = env();
    let mut w = e.writer().await;
    w.import(e.ids(1, 2)).await.unwrap();
    e.faults.clear_ops();
    let receipt = w.import(e.ids(3, 4)).await.unwrap();
    let ops = e.faults.ops();
    // Frames: one write and one sync; then ACKED: create, write, sync,
    // rename, directory sync. All of it before import returned.
    let frames_sync = ops.iter().position(|o| *o == Op::Sync).unwrap();
    let tail = &ops[frames_sync + 1..];
    assert_eq!(
        tail,
        [
            Op::Remove,
            Op::Create,
            Op::Write(kyubi_wal::acked::ACKED_LEN),
            Op::Sync,
            Op::Rename,
            Op::SyncDir
        ],
        "{ops:?}"
    );
    assert_eq!(receipt.head, Some(e.head(4)));
    assert!(e.acked_is(4));
}

#[tokio::test]
async fn no_receipt_when_acked_cannot_be_recorded() {
    // A failed ACKED sync: no receipt, writes stop, one critical alarm.
    let e = env();
    let mut w = e.writer().await;
    w.import(e.ids(1, 2)).await.unwrap();
    e.faults.inject(Fault::SyncFailFor {
        file: ACKED_TEMP_FILE,
    });
    let err = w.import(e.ids(3, 4)).await.unwrap_err();
    assert!(matches!(wal_error(&err), WalError::Segment(s) if s.is_fatal()));
    assert!(w.is_poisoned());
    let alarms = e.alarms.alarms();
    assert_eq!(alarms.len(), 1);
    assert!(matches!(alarms[0].kind, AlarmKind::DurabilityLost { .. }));
    assert!(matches!(
        wal_error(&w.import(e.ids(3, 4)).await.unwrap_err()),
        WalError::Poisoned { .. }
    ));

    // A failed directory sync after renaming ACKED: no receipt, fatal.
    let e = env();
    let mut w = e.writer().await;
    w.import(e.ids(1, 2)).await.unwrap();
    e.faults.inject(Fault::DirSyncFail);
    let err = w.import(e.ids(3, 4)).await.unwrap_err();
    assert!(matches!(wal_error(&err), WalError::Segment(s) if s.is_fatal()));
    assert!(w.is_poisoned());

    // A failed ACKED rename: no receipt, but not fatal; the retry answers.
    let e = env();
    let mut w = e.writer().await;
    w.import(e.ids(1, 2)).await.unwrap();
    e.faults.inject(Fault::RenameFail);
    assert!(w.import(e.ids(3, 4)).await.is_err());
    assert!(!w.is_poisoned());
    let receipt = w.import(e.ids(3, 4)).await.unwrap();
    assert_eq!((receipt.imported, receipt.already_present), (0, 2));
    assert!(e.acked_is(4));
}

#[tokio::test]
async fn an_empty_batch_and_a_pure_re_send_still_answer_only_with_acked_recorded() {
    let e = env();
    let mut w = e.writer().await;
    let empty = w.import(Vec::new()).await.unwrap();
    assert_eq!(empty.head, None);
    assert_eq!(e.acked(), None, "no head, nothing to record");
    w.import(e.ids(1, 2)).await.unwrap();
    e.faults.clear_ops();
    let receipt = w.import(e.ids(1, 2)).await.unwrap();
    assert_eq!(receipt.head, Some(e.head(2)));
    assert!(
        e.faults.ops().iter().all(|o| !o.modifies()),
        "ACKED already holds this head: nothing to write"
    );
}

// --- Modes ---

#[tokio::test]
async fn an_import_writer_needs_an_import_log() {
    let e = env();
    // A sealing directory cannot be opened for import.
    let sealing = WalConfig::builder(
        e.dir.path(),
        sample_log(),
        LogMode::Sealing,
        Arc::new(e.alarms.clone()),
    )
    .storage(Arc::new(e.faults.clone()))
    .plaintext("test fixture")
    .build()
    .unwrap();
    WalWriter::<Sealing>::open(sealing)
        .await
        .unwrap()
        .close()
        .await
        .unwrap();
    match WalWriter::<Importing>::open(e.builder().build().unwrap()).await {
        Err(WalError::Open(open)) => {
            assert!(matches!(*open, OpenError::ManifestMismatch { .. }))
        }
        Err(other) => panic!("{other:?}"),
        Ok(_) => panic!("opened a sealing log for import"),
    }
    // And an import writer needs an import configuration.
    let e = env();
    let config = e.builder().build().unwrap();
    assert!(matches!(
        WalWriter::<Sealing>::open(config).await.err(),
        Some(WalError::WrongMode { .. })
    ));
}
