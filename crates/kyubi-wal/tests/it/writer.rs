//! The sealing writer (ADR 0003): the `LogStore` contract, rollover, limits,
//! the acknowledged head, and every failure's outcome.

// Test-only file: fixtures are valid by construction.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::Duration;

use kyubi_core::testing::{
    RecordingAlarms, log_store_contract, replay_all, sample_log, sample_records,
};
use kyubi_core::{
    AlarmKind, AlarmSite, ChainHead, LogReplay, LogStore, LogStoreError, SeqId, Severity,
    TimestampMs, verify,
};
use kyubi_wal::names::{ACKED_FILE, ACKED_TEMP_FILE};
use kyubi_wal::testing::{Fault, FaultyStorage, WalSealingFixture};
use kyubi_wal::{
    AckedHead, LogMode, Sealing, WalConfig, WalConfigBuilder, WalError, WalWriter, framed_len, open,
};
use tempfile::TempDir;

struct Env {
    dir: TempDir,
    faults: FaultyStorage,
    alarms: RecordingAlarms,
}

fn env() -> Env {
    let faults = FaultyStorage::new();
    faults.set_filesystem("ext4");
    Env {
        dir: tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap(),
        faults,
        alarms: RecordingAlarms::new(),
    }
}

impl Env {
    fn builder(&self) -> WalConfigBuilder {
        WalConfig::builder(
            self.dir.path(),
            sample_log(),
            LogMode::Sealing,
            Arc::new(self.alarms.clone()),
        )
        .plaintext("test fixture")
        .storage(Arc::new(self.faults.clone()))
        .clock(Arc::new(|| TimestampMs::new(1_761_739_200_000)))
        // ACKED only when a test asks for it.
        .acked_every_batches(u32::MAX)
        .acked_interval(Duration::from_secs(3600))
    }

    async fn writer(&self, builder: WalConfigBuilder) -> WalWriter<Sealing> {
        WalWriter::open(builder.build().unwrap()).await.unwrap()
    }

    fn acked(&self) -> Option<AckedHead> {
        let bytes = std::fs::read(self.dir.path().join(ACKED_FILE)).ok()?;
        Some(AckedHead::decode(&bytes).unwrap())
    }

    fn segments(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(self.dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .filter(|n| n.ends_with(".seg"))
            .collect();
        names.sort();
        names
    }
}

fn wal_error(e: &LogStoreError) -> &WalError {
    match e {
        LogStoreError::Storage(source) => source.downcast_ref::<WalError>().expect("a WalError"),
        other => panic!("expected a storage error, got {other:?}"),
    }
}

fn acked_head(head: Option<ChainHead>) -> AckedHead {
    AckedHead::new(&sample_log(), head.unwrap())
}

// --- The contract ---

#[tokio::test]
async fn the_sealing_writer_meets_the_log_store_contract() {
    let base = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let fixture = WalSealingFixture::new(base.path());
    let alarms = fixture.alarms().clone();
    log_store_contract(fixture).await;
    assert!(alarms.alarms().is_empty(), "{:?}", alarms.alarms());
}

// --- Normal operation ---

#[tokio::test]
async fn a_reopened_writer_continues_where_it_stopped() {
    let e = env();
    let mut w = e.writer(e.builder()).await;
    w.append(sample_records(1..4)).await.unwrap();
    let head = w.head();
    w.close().await.unwrap();

    let mut w = e.writer(e.builder()).await;
    assert_eq!(w.head(), head);
    let next = w.append(sample_records(4..6)).await.unwrap();
    assert_eq!(next[0].id().get(), 4);
    assert_eq!(
        e.segments().len(),
        1,
        "appends continue in the last segment"
    );
    let all = replay_all(&w, SeqId::FIRST).await;
    assert_eq!(all.len(), 5);
    assert_eq!(verify(&sample_log(), &all).unwrap(), w.head());
}

#[tokio::test]
async fn a_clean_close_leaves_acked_equal_to_the_head_a_reader_sees() {
    let e = env();
    let mut w = e.writer(e.builder()).await;
    w.append(sample_records(1..4)).await.unwrap();
    let head = w.head();
    assert!(e.acked().is_none(), "one batch is under both thresholds");
    w.close().await.unwrap();

    let reader = kyubi_wal::open_read_only(&e.builder().build().unwrap()).unwrap();
    assert!(head.is_some());
    assert_eq!(reader.recovered.head, head);
    assert_eq!(reader.recovered.acked, head);
}

#[tokio::test]
async fn segments_roll_over_and_a_batch_never_spans_two() {
    let e = env();
    let batch = sample_records(1..4);
    let batch_bytes: usize = batch.iter().map(framed_len).sum();
    // Room for a header and about two batches per segment.
    let builder = e
        .builder()
        .max_batch_bytes(batch_bytes + 64)
        .max_segment_bytes((81 + 2 * batch_bytes + 64) as u64);
    let mut w = e.writer(builder).await;
    let mut firsts = Vec::new();
    for b in 0..6u64 {
        let envs = w
            .append(sample_records(b * 3 + 1..b * 3 + 4))
            .await
            .unwrap();
        firsts.push(envs[0].id().get());
    }
    let segments = e.segments();
    assert!(segments.len() >= 3, "{segments:?}");
    for name in &segments {
        let first: u64 = name.trim_end_matches(".seg").parse().unwrap();
        assert!(
            firsts.contains(&first),
            "segment {name} does not start at a batch"
        );
    }
    let published = w.published();
    let expected = published
        .segments
        .iter()
        .map(|segment| segment.len)
        .sum::<u64>();
    assert_eq!(w.reader().live_segment_bytes(), Some(expected));
    assert_eq!(published.segment_bytes, Some(expected));
    assert_eq!(w.reader().directory(), e.dir.path());
    let all = replay_all(&w, SeqId::new(2).unwrap()).await;
    assert_eq!(all.len(), 17, "replay from the middle crosses segments");
    drop(w);
    let reopened = open(e.builder().build().unwrap()).unwrap();
    assert_eq!(reopened.recovered().records, 18);
    assert_eq!(reopened.recovered().segments.len(), segments.len());
}

#[tokio::test]
async fn replay_beyond_the_head_is_empty() {
    let e = env();
    let mut w = e.writer(e.builder()).await;
    w.append(sample_records(1..3)).await.unwrap();
    assert!(replay_all(&w, SeqId::new(3).unwrap()).await.is_empty());
}

// --- Limits ---

#[tokio::test]
async fn batches_over_the_limits_are_refused_and_nothing_is_written() {
    let e = env();
    let mut w = e.writer(e.builder().max_batch_records(2)).await;
    w.append(sample_records(1..2)).await.unwrap();
    e.faults.clear_ops();
    let err = w.append(sample_records(2..5)).await.unwrap_err();
    assert!(matches!(
        wal_error(&err),
        WalError::TooManyRecords { records: 3, max: 2 }
    ));

    let mut w2 = {
        drop(w);
        e.writer(e.builder().max_batch_bytes(300)).await
    };
    e.faults.clear_ops();
    let err = w2.append(sample_records(2..12)).await.unwrap_err();
    assert!(matches!(
        wal_error(&err),
        WalError::TooManyBytes { max: 300, .. }
    ));
    assert!(
        e.faults.ops().iter().all(|o| !o.modifies()),
        "{:?}",
        e.faults.ops()
    );
    assert_eq!(w2.head().unwrap().id().get(), 1);
}

// --- Failures ---

#[tokio::test]
async fn a_failed_sync_stops_writes_raises_one_critical_alarm_and_acknowledges_nothing() {
    let e = env();
    let mut w = e.writer(e.builder().acked_every_batches(1)).await;
    w.append(sample_records(1..3)).await.unwrap();
    let head = w.head();
    let published = w.published();

    e.faults.inject(Fault::SyncFail);
    let err = w.append(sample_records(3..5)).await.unwrap_err();
    assert!(matches!(wal_error(&err), WalError::Segment(s) if s.is_fatal()));
    assert!(w.is_poisoned());
    assert_eq!(w.head(), head, "the batch is never acknowledged");
    assert_eq!(w.published(), published, "readers never see it");
    assert_eq!(
        e.acked(),
        Some(acked_head(head)),
        "ACKED is never ahead of synced data"
    );

    let alarms = e.alarms.alarms();
    assert_eq!(alarms.len(), 1, "{alarms:?}");
    assert!(matches!(alarms[0].kind, AlarmKind::DurabilityLost { .. }));
    assert_eq!(alarms[0].severity(), Severity::Critical);
    assert!(
        matches!(alarms[0].location, AlarmSite::Bytes { segment, .. } if segment == SeqId::FIRST)
    );

    e.faults.clear_ops();
    let err = w.append(sample_records(3..4)).await.unwrap_err();
    assert!(matches!(wal_error(&err), WalError::Poisoned { .. }));
    assert!(
        e.faults.ops().is_empty(),
        "no file is touched after a fatal error"
    );
    assert_eq!(e.alarms.alarms().len(), 1, "the alarm is raised once");

    // Recovery is only by reopening, which verifies everything.
    drop(w);
    let mut w = e.writer(e.builder()).await;
    let all = replay_all(&w, SeqId::FIRST).await;
    assert!(all.len() >= 2, "everything acknowledged is still there");
    assert_eq!(verify(&sample_log(), &all).unwrap(), w.head());
    w.append(sample_records(9..10)).await.unwrap();
}

#[tokio::test]
async fn disk_full_is_back_pressure_not_fatal() {
    let e = env();
    let mut w = e.writer(e.builder()).await;
    w.append(sample_records(1..2)).await.unwrap();
    e.faults.inject(Fault::DiskFull { written: 30 });
    let err = w.append(sample_records(2..4)).await.unwrap_err();
    assert!(matches!(wal_error(&err), WalError::Segment(s) if s.is_disk_full()));
    assert!(!w.is_poisoned());
    assert!(e.alarms.alarms().is_empty());
    let envs = w.append(sample_records(2..4)).await.unwrap();
    assert_eq!(
        envs[0].id().get(),
        2,
        "ids continue as if the failed batch never happened"
    );
}

fn small_segments(e: &Env) -> WalConfigBuilder {
    let bytes: usize = sample_records(1..3).iter().map(framed_len).sum();
    e.builder()
        .max_batch_bytes(bytes + 64)
        .max_segment_bytes((81 + bytes + 64) as u64)
}

#[tokio::test]
async fn a_failed_rename_during_rollover_is_retried_on_the_next_batch() {
    let e = env();
    let mut w = e.writer(small_segments(&e)).await;
    w.append(sample_records(1..3)).await.unwrap();
    e.faults.inject(Fault::RenameFail);
    let err = w.append(sample_records(3..5)).await.unwrap_err();
    assert!(matches!(wal_error(&err), WalError::Segment(s) if !s.is_fatal()));
    assert!(!w.is_poisoned());
    assert_eq!(e.segments().len(), 1);
    w.append(sample_records(3..5)).await.unwrap();
    assert_eq!(e.segments().len(), 2);
}

#[tokio::test]
async fn a_failed_directory_sync_during_rollover_is_fatal() {
    let e = env();
    let mut w = e.writer(small_segments(&e)).await;
    w.append(sample_records(1..3)).await.unwrap();
    e.faults.inject(Fault::DirSyncFail);
    assert!(w.append(sample_records(3..5)).await.is_err());
    assert!(w.is_poisoned());
    assert!(matches!(
        e.alarms.alarms()[0].kind,
        AlarmKind::DurabilityLost { .. }
    ));
}

// --- The acknowledged head ---

#[tokio::test]
async fn acked_is_written_every_n_batches() {
    let e = env();
    let mut w = e.writer(e.builder().acked_every_batches(3)).await;
    w.append(sample_records(1..2)).await.unwrap();
    w.append(sample_records(2..3)).await.unwrap();
    assert_eq!(e.acked(), None);
    w.append(sample_records(3..4)).await.unwrap();
    assert_eq!(e.acked(), Some(acked_head(w.head())));
    let third = w.head();
    w.append(sample_records(4..5)).await.unwrap();
    assert_eq!(e.acked(), Some(acked_head(third)));
}

/// A clock the test moves by hand.
fn manual_clock() -> (Arc<AtomicI64>, kyubi_wal::Clock) {
    let now = Arc::new(AtomicI64::new(1_761_739_200_000));
    let read = now.clone();
    (
        now,
        Arc::new(move || TimestampMs::new(read.load(Ordering::SeqCst))),
    )
}

#[tokio::test]
async fn checked_tick_retains_the_real_checkpoint_outcome_without_changing_its_policy() {
    let e = env();
    let (now, clock) = manual_clock();
    let mut writer = e
        .writer(
            e.builder()
                .clock(clock)
                .acked_interval(Duration::from_secs(1)),
        )
        .await;
    let sealed = writer.append(sample_records(1..3)).await.unwrap();
    let head = writer.head();
    assert!(
        !writer.tick_checked().await.unwrap(),
        "no checkpoint is due yet"
    );
    assert_eq!(e.acked(), None);
    now.fetch_add(1000, Ordering::SeqCst);
    e.faults.inject(Fault::RenameFail);
    assert!(
        writer.tick_checked().await.is_err(),
        "a current failure cannot look healthy"
    );
    assert!(!writer.is_poisoned());
    assert_eq!(writer.head(), head);
    assert_eq!(replay_all(&writer, SeqId::FIRST).await, sealed);
    assert!(
        writer.tick_checked().await.unwrap(),
        "the same due checkpoint succeeds after recovery"
    );
    assert_eq!(e.acked(), Some(acked_head(head)));
    e.faults.clear_ops();
    assert!(!writer.tick_checked().await.unwrap());
    assert!(e.faults.ops().iter().all(|op| !op.modifies()));
    writer.close().await.unwrap();
}

#[tokio::test]
async fn checked_tick_surfaces_full_sync_and_directory_failures_with_sealed_data_unchanged() {
    for fault in [
        Fault::DiskFull { written: 0 },
        Fault::SyncFailFor {
            file: ACKED_TEMP_FILE,
        },
        Fault::DirSyncFail,
    ] {
        let e = env();
        let (now, clock) = manual_clock();
        let mut writer = e
            .writer(
                e.builder()
                    .clock(clock)
                    .acked_interval(Duration::from_secs(1)),
            )
            .await;
        let sealed = writer.append(sample_records(1..3)).await.unwrap();
        let head = writer.head();
        now.fetch_add(1000, Ordering::SeqCst);
        e.faults.inject(fault);
        assert!(writer.tick_checked().await.is_err());
        assert_eq!(writer.head(), head);
        assert_eq!(replay_all(&writer, SeqId::FIRST).await, sealed);
        assert_eq!(verify(&sample_log(), &sealed).unwrap(), head);
        // A rename followed by failed directory sync may already be visible; the returned
        // error stays authoritative. Do not turn a readable ACKED into proof of success.
    }
}

#[tokio::test]
async fn acked_is_written_after_the_interval_and_by_tick() {
    let e = env();
    let mut w = e.writer(e.builder().acked_interval(Duration::ZERO)).await;
    w.append(sample_records(1..2)).await.unwrap();
    assert_eq!(
        e.acked(),
        Some(acked_head(w.head())),
        "interval elapsed: written on append"
    );

    let e = env();
    let (now, clock) = manual_clock();
    let mut w = e
        .writer(
            e.builder()
                .clock(clock)
                .acked_interval(Duration::from_secs(1)),
        )
        .await;
    w.append(sample_records(1..2)).await.unwrap();
    now.fetch_add(999, Ordering::SeqCst);
    w.tick().await;
    assert_eq!(e.acked(), None, "999 ms: the interval has not passed yet");
    now.fetch_add(1, Ordering::SeqCst);
    w.tick().await;
    let first = w.head();
    assert_eq!(e.acked(), Some(acked_head(first)), "1 s: tick writes it");

    // The interval restarts at each write, and also triggers on an append.
    w.append(sample_records(2..3)).await.unwrap();
    assert_eq!(
        e.acked(),
        Some(acked_head(first)),
        "too soon after the last write"
    );
    now.fetch_add(1000, Ordering::SeqCst);
    w.append(sample_records(3..4)).await.unwrap();
    assert_eq!(
        e.acked(),
        Some(acked_head(w.head())),
        "written by the append after 1 s"
    );
}

#[tokio::test]
async fn a_clock_going_backwards_writes_acked_early_never_late() {
    let e = env();
    let (now, clock) = manual_clock();
    let mut w = e
        .writer(
            e.builder()
                .clock(clock)
                .acked_interval(Duration::from_secs(3600)),
        )
        .await;
    w.append(sample_records(1..2)).await.unwrap();
    assert_eq!(e.acked(), None);
    now.fetch_sub(60_000, Ordering::SeqCst);
    w.tick().await;
    assert_eq!(e.acked(), Some(acked_head(w.head())));
}

#[tokio::test]
async fn acked_is_written_on_close_and_on_request() {
    let e = env();
    let mut w = e.writer(e.builder()).await;
    w.append(sample_records(1..3)).await.unwrap();
    w.record_acked_head().await.unwrap();
    assert_eq!(e.acked(), Some(acked_head(w.head())));
    w.append(sample_records(3..4)).await.unwrap();
    let head = w.head();
    w.close().await.unwrap();
    assert_eq!(e.acked(), Some(acked_head(head)));
}

#[tokio::test]
async fn acked_is_not_rewritten_when_the_head_has_not_moved() {
    let e = env();
    let mut w = e.writer(e.builder()).await;
    w.append(sample_records(1..2)).await.unwrap();
    w.record_acked_head().await.unwrap();
    e.faults.clear_ops();
    w.record_acked_head().await.unwrap();
    assert!(e.faults.ops().is_empty(), "{:?}", e.faults.ops());
}

#[tokio::test]
async fn a_failed_acked_rename_is_not_fatal_and_is_retried() {
    let e = env();
    let mut w = e.writer(e.builder().acked_every_batches(1)).await;
    // The first append creates the segment and writes ACKED.
    w.append(sample_records(1..2)).await.unwrap();
    let first = w.head();
    e.faults.inject(Fault::RenameFail);
    w.append(sample_records(2..3)).await.unwrap();
    assert_eq!(e.acked(), Some(acked_head(first)), "the old ACKED stays");
    assert!(!w.is_poisoned());
    w.append(sample_records(3..4)).await.unwrap();
    assert_eq!(
        e.acked(),
        Some(acked_head(w.head())),
        "retried on the next batch"
    );
}

#[tokio::test]
async fn a_failed_acked_sync_keeps_the_durable_batch_but_stops_writes() {
    let e = env();
    let mut w = e.writer(e.builder().acked_every_batches(1)).await;
    e.faults.inject(Fault::SyncFailFor {
        file: ACKED_TEMP_FILE,
    });
    // The batch's own sync succeeded, so it is durable and acknowledged.
    let envs = w.append(sample_records(1..3)).await.unwrap();
    assert_eq!(w.head(), Some(ChainHead::of(&envs[1])));
    assert_eq!(e.acked(), None);
    // But a failed sync means storage can no longer be trusted.
    assert!(w.is_poisoned());
    let alarms = e.alarms.alarms();
    assert_eq!(alarms.len(), 1);
    assert!(matches!(alarms[0].kind, AlarmKind::DurabilityLost { .. }));
    let err = w.append(sample_records(3..4)).await.unwrap_err();
    assert!(matches!(wal_error(&err), WalError::Poisoned { .. }));
}

#[tokio::test]
async fn close_reports_a_failed_final_checkpoint() {
    // The head of one small batch is under the ACKED thresholds, so close()
    // performs the final ACKED write. A write, sync, rename or directory-sync
    // failure there must surface through close(), not be swallowed, so the
    // process can exit non-zero rather than finish as if the acknowledged head
    // were durable.
    for fault in [
        Fault::DiskFull { written: 0 },
        Fault::SyncFailFor {
            file: ACKED_TEMP_FILE,
        },
        Fault::RenameFail,
        Fault::DirSyncFail,
    ] {
        let label = format!("{fault:?}");
        let e = env();
        let mut w = e.writer(e.builder()).await;
        w.append(sample_records(1..3)).await.unwrap();
        assert_eq!(e.acked(), None, "{label}: nothing acked before close");
        e.faults.inject(fault);
        assert!(
            w.close().await.is_err(),
            "{label}: close hid the ACKED failure"
        );
    }
}

#[tokio::test]
async fn a_fatal_final_checkpoint_failure_alarms() {
    let e = env();
    let mut w = e.writer(e.builder()).await;
    w.append(sample_records(1..3)).await.unwrap();
    // A failed sync of the ACKED write is fatal: close reports it and raises a
    // DurabilityLost alarm (the alarm the pipeline keeps its sink alive for).
    e.faults.inject(Fault::SyncFailFor {
        file: ACKED_TEMP_FILE,
    });
    assert!(w.close().await.is_err());
    let alarms = e.alarms.alarms();
    assert_eq!(alarms.len(), 1, "{:?}", alarms);
    assert!(matches!(alarms[0].kind, AlarmKind::DurabilityLost { .. }));
    assert_eq!(alarms[0].severity(), Severity::Critical);
}

#[tokio::test]
async fn a_writer_needs_a_sealing_log() {
    let e = env();
    let config = WalConfig::builder(
        e.dir.path(),
        sample_log(),
        LogMode::Import,
        Arc::new(e.alarms.clone()),
    )
    .plaintext("test fixture")
    .build()
    .unwrap();
    assert!(matches!(
        WalWriter::<Sealing>::open(config).await.err(),
        Some(WalError::WrongMode { .. })
    ));
}

#[tokio::test]
async fn enrolled_site_survives_restart_without_rewriting_earlier_records() {
    let e = env();
    let mut writer = e.writer(e.builder()).await;
    let old = writer.append(sample_records(0..3)).await.unwrap();
    writer.close().await.unwrap();
    let site = kyubi_core::EdgeId::new("plant-one").unwrap();
    let mut writer = e.writer(e.builder().site(Some(site.clone()))).await;
    let new = writer.append(sample_records(0..3)).await.unwrap();
    writer.close().await.unwrap();
    let writer = e.writer(e.builder().site(Some(site.clone()))).await;
    let replay = replay_all(&writer, SeqId::FIRST).await;
    assert_eq!(&replay[..old.len()], &old);
    assert_eq!(&replay[old.len()..], &new);
    assert!(
        old.iter()
            .all(|r| r.site(&sample_log()) == Ok(&sample_log().edge))
    );
    assert!(new.iter().all(|r| r.site(&sample_log()) == Ok(&site)));
    verify(&sample_log(), &replay).unwrap();
    writer.close().await.unwrap();
}

/// Audit N09: a reader's copy of what it may serve does not grow with the retained history. A
/// page read on a short log and on one ten times as long copies the same small part (the open
/// segment's index entries and the open segment), every reader's copy shares the closed
/// segments with the writer, and the page is the same rows either way, live, after a reopen and
/// for a detached reader.
#[tokio::test]
async fn a_readers_copy_does_not_grow_with_the_retained_history() {
    let e = env();
    let batch = sample_records(1..4);
    let batch_bytes: usize = batch.iter().map(framed_len).sum();
    // About two batches a segment, and an index entry for every frame (the most entries).
    let builder = || {
        e.builder()
            .max_batch_bytes(batch_bytes + 64)
            .max_segment_bytes((81 + 2 * batch_bytes + 64) as u64)
            .index_stride(1)
            // A detached reader serves up to the acknowledged head: acknowledge every batch.
            .acked_every_batches(1)
    };
    let mut w = e.writer(builder()).await;
    let page = |reader: &kyubi_wal::WalReader| -> Vec<u64> {
        reader
            .rows_since_blocking(
                Some(SeqId::new(2).unwrap()),
                kyubi_core::Limit::new(5).unwrap(),
            )
            .unwrap()
            .iter()
            .map(|r| r.id().get())
            .collect()
    };
    let mut next = 1u64;
    let mut own = Vec::new();
    for batches in [10u64, 100] {
        for _ in 0..batches {
            w.append(sample_records(next..next + 3)).await.unwrap();
            next += 3;
        }
        let published = w.published();
        assert!(published.segments.len() > 4, "{}", published.segments.len());
        // What a copy copies: the open segment and its entries, never the closed ones.
        assert_eq!(published.segments.own_len(), 1);
        own.push(published.index.own_len());
        // Several readers: each copy shares the closed part with the writer's.
        let readers: Vec<_> = (0..4).map(|_| w.published()).collect();
        for copy in &readers {
            assert!(copy.segments.shares_with(&published.segments));
            assert!(copy.index.shares_with(&published.index));
        }
        assert_eq!(page(&w.reader()), [3, 4, 5, 6, 7]);
    }
    // Ten times the history, the same copy (at most one segment's entries).
    let per_segment = 2 * 3 + 1;
    assert!(own.iter().all(|n| *n <= per_segment), "{own:?}");
    drop(w);
    // Reopened, and a detached reader: the same bound and the same page.
    let w = e.writer(builder()).await;
    let reopened = w.published();
    assert_eq!(reopened.segments.own_len(), 1);
    assert!(reopened.index.own_len() <= per_segment);
    assert_eq!(page(&w.reader()), [3, 4, 5, 6, 7]);
    drop(w);
    let detached = kyubi_wal::WalReader::open_detached(builder().build().unwrap()).unwrap();
    assert_eq!(page(&detached), [3, 4, 5, 6, 7]);
    // The index still finds an old row and the newest one.
    assert_eq!(
        reopened
            .index
            .locate(SeqId::new(2).unwrap())
            .unwrap()
            .id
            .get(),
        2
    );
    let last = SeqId::new(next - 1).unwrap();
    assert_eq!(reopened.index.locate(last).unwrap().id, last);
}
