//! The reader (ADR 0003): never beyond the durable head, every row verified,
//! damage reported and never skipped, safe alongside the writer.

// Test-only file: fixtures are valid by construction.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;
use std::time::Duration;

use kyubi_core::testing::{RecordingAlarms, sample_log, sample_records};
use kyubi_core::{
    AlarmKind, AlarmSite, ChainHead, Envelope, Limit, LogReplay, LogStore, ReadError, RowReader,
    SeqId, Severity, TimestampMs, verify,
};
use kyubi_wal::names::segment_file_name;
use kyubi_wal::testing::FaultyStorage;
use kyubi_wal::{
    LogMode, Sealing, WalConfig, WalConfigBuilder, WalError, WalReader, WalWriter, framed_len,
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
        .index_stride(4)
        .acked_every_batches(u32::MAX)
        .acked_interval(Duration::from_secs(3600))
    }

    /// Room for a header and about two batches of `per_batch` records.
    fn small_segments(&self, per_batch: u64) -> WalConfigBuilder {
        let bytes: usize = sample_records(1..per_batch + 1)
            .iter()
            .map(framed_len)
            .sum();
        self.builder()
            .max_batch_bytes(bytes + 64)
            .max_segment_bytes((81 + 2 * bytes + 64) as u64)
    }

    async fn writer(&self, builder: WalConfigBuilder) -> WalWriter<Sealing> {
        WalWriter::open(builder.build().unwrap()).await.unwrap()
    }

    fn detached(&self) -> WalReader {
        WalReader::open_detached(self.builder().build().unwrap()).unwrap()
    }

    fn segment_count(&self) -> usize {
        std::fs::read_dir(self.dir.path())
            .unwrap()
            .filter(|d| {
                d.as_ref()
                    .unwrap()
                    .file_name()
                    .to_string_lossy()
                    .ends_with(".seg")
            })
            .count()
    }
}

fn limit(n: u32) -> Limit {
    Limit::new(n).unwrap()
}

fn ids(rows: &[Envelope]) -> Vec<u64> {
    rows.iter().map(|e| e.id().get()).collect()
}

/// Pages through the reader from the start, `page` rows at a time.
async fn read_all(reader: &WalReader, page: u32) -> Vec<Envelope> {
    let mut out: Vec<Envelope> = Vec::new();
    loop {
        let since = out.last().map(Envelope::id);
        let rows = reader.rows_since(since, limit(page)).await.unwrap();
        if rows.is_empty() {
            return out;
        }
        out.extend(rows);
    }
}

#[test]
fn a_reader_is_cheap_to_clone_and_send_and_sync() {
    fn check<T: Clone + Send + Sync + 'static>() {}
    check::<WalReader>();
}

// --- Bookmarks and paging ---

#[tokio::test]
async fn rows_are_strictly_after_the_bookmark_in_order_and_paged_by_limit() {
    let e = env();
    let mut w = e.writer(e.builder()).await;
    w.append(sample_records(1..11)).await.unwrap();
    let r = w.reader();

    assert_eq!(ids(&r.rows_since(None, limit(3)).await.unwrap()), [1, 2, 3]);
    let s = |n| Some(SeqId::new(n).unwrap());
    assert_eq!(ids(&r.rows_since(s(3), limit(3)).await.unwrap()), [4, 5, 6]);
    assert_eq!(ids(&r.rows_since(s(6), limit(3)).await.unwrap()), [7, 8, 9]);
    assert_eq!(ids(&r.rows_since(s(9), limit(3)).await.unwrap()), [10]);
    assert_eq!(
        ids(&r.rows_since(s(5), limit(1)).await.unwrap()),
        [6],
        "starts mid-index"
    );
    let all = read_all(&r, 4).await;
    assert_eq!(ids(&all), (1..=10).collect::<Vec<_>>());
    assert_eq!(verify(&sample_log(), &all).unwrap(), w.head());
}

#[tokio::test]
async fn a_bookmark_at_or_beyond_the_head_returns_nothing() {
    let e = env();
    let mut w = e.writer(e.builder()).await;
    let r = w.reader();
    assert!(
        r.rows_since(None, limit(10)).await.unwrap().is_empty(),
        "empty log"
    );
    w.append(sample_records(1..6)).await.unwrap();
    let head = RowReader::head(&r).await.unwrap().unwrap();
    assert_eq!(head.id().get(), 5);
    assert!(
        r.rows_since(Some(head.id()), limit(10))
            .await
            .unwrap()
            .is_empty()
    );
    let beyond = SeqId::new(99).unwrap();
    assert!(
        r.rows_since(Some(beyond), limit(10))
            .await
            .unwrap()
            .is_empty()
    );
    let max = SeqId::new(u64::MAX).unwrap();
    assert!(r.rows_since(Some(max), limit(10)).await.unwrap().is_empty());
}

#[tokio::test]
async fn head_is_the_durable_head_with_its_hash_and_acked_head_trails_it() {
    let e = env();
    let mut w = e.writer(e.builder()).await;
    let r = w.reader();
    let envs = w.append(sample_records(1..4)).await.unwrap();
    assert_eq!(
        RowReader::head(&r).await.unwrap(),
        Some(ChainHead::of(&envs[2]))
    );
    assert_eq!(r.acked_head().unwrap(), None, "ACKED not written yet");
    w.record_acked_head().await.unwrap();
    assert_eq!(r.acked_head().unwrap(), Some(ChainHead::of(&envs[2])));
}

// --- Never beyond the durable head ---

#[tokio::test]
async fn a_written_but_unsynced_record_is_never_returned() {
    let e = env();
    let mut w = e.writer(e.builder()).await;
    w.append(sample_records(1..3)).await.unwrap();
    w.record_acked_head().await.unwrap();
    let live = w.reader();
    let detached = e.detached();
    let segment = e.dir.path().join(segment_file_name(SeqId::FIRST));
    let size_before = std::fs::metadata(&segment).unwrap().len();

    // Hold the next sync: the batch's bytes are written, but not durable.
    let gate = e.faults.pause_next_sync();
    let _release = gate.release_on_drop();
    let append = tokio::spawn(async move {
        let result = w.append(sample_records(3..6)).await;
        (w, result)
    });
    let waiting = gate.clone();
    tokio::task::spawn_blocking(move || waiting.wait_until_paused())
        .await
        .unwrap();
    assert!(
        std::fs::metadata(&segment).unwrap().len() > size_before,
        "the batch is on disk"
    );

    for reader in [&live, &detached] {
        let rows = reader.rows_since(None, limit(100)).await.unwrap();
        assert_eq!(ids(&rows), [1, 2], "{reader:?} served an unsynced record");
        assert_eq!(
            RowReader::head(reader).await.unwrap().unwrap().id().get(),
            2
        );
        let after = reader
            .rows_since(Some(SeqId::new(2).unwrap()), limit(100))
            .await
            .unwrap();
        assert!(after.is_empty(), "{reader:?}");
    }

    gate.release();
    let (w, result) = append.await.unwrap();
    result.unwrap();
    assert_eq!(
        ids(&live.rows_since(None, limit(100)).await.unwrap()),
        [1, 2, 3, 4, 5]
    );
    // A detached reader serves only what ACKED records.
    assert_eq!(
        ids(&detached.rows_since(None, limit(100)).await.unwrap()),
        [1, 2]
    );
    w.record_acked_head().await.unwrap();
    assert_eq!(
        ids(&detached.rows_since(None, limit(100)).await.unwrap()),
        [1, 2, 3, 4, 5]
    );
}

// --- Concurrency and rollover ---

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn readers_run_alongside_the_writer() {
    let e = env();
    let mut w = e.writer(e.small_segments(3)).await;
    let reader = w.reader();
    let writer = tokio::spawn(async move {
        for b in 0..40u64 {
            w.append(sample_records(b * 3 + 1..b * 3 + 4))
                .await
                .unwrap();
        }
        w
    });
    let mut readers = Vec::new();
    for page in [1u32, 2, 5, 7] {
        let r = reader.clone();
        readers.push(tokio::spawn(async move {
            let mut seen: Vec<Envelope> = Vec::new();
            while seen.len() < 120 {
                let since = seen.last().map(Envelope::id);
                let rows = r.rows_since(since, limit(page)).await.unwrap();
                if let Some(row) = rows.last() {
                    // Never beyond the durable head.
                    let head = RowReader::head(&r).await.unwrap().unwrap();
                    assert!(row.id() <= head.id());
                }
                seen.extend(rows);
                tokio::task::yield_now().await;
            }
            seen
        }));
    }
    let w = writer.await.unwrap();
    for handle in readers {
        // A reader that stops making progress fails here instead of hanging.
        let seen = tokio::time::timeout(Duration::from_secs(30), handle)
            .await
            .expect("a reader stopped making progress")
            .unwrap();
        assert_eq!(ids(&seen), (1..=120).collect::<Vec<_>>());
        assert_eq!(verify(&sample_log(), &seen).unwrap(), w.head());
    }
    assert!(e.segment_count() >= 10, "{} segments", e.segment_count());
    assert!(e.alarms.alarms().is_empty());
}

#[tokio::test]
async fn a_reader_continues_into_the_next_segment_after_rollover() {
    let e = env();
    let mut w = e.writer(e.small_segments(3)).await;
    let r = w.reader();
    w.append(sample_records(1..4)).await.unwrap();
    // The reader stops in the middle of the first segment...
    let first = r.rows_since(None, limit(2)).await.unwrap();
    assert_eq!(ids(&first), [1, 2]);
    // ...which is then filled and sealed, and a new segment begins.
    w.append(sample_records(4..7)).await.unwrap();
    w.append(sample_records(7..10)).await.unwrap();
    assert!(e.segment_count() >= 2);
    let rest = r
        .rows_since(Some(SeqId::new(2).unwrap()), limit(100))
        .await
        .unwrap();
    assert_eq!(ids(&rest), (3..=9).collect::<Vec<_>>());
    let mut all = first;
    all.extend(rest);
    assert_eq!(verify(&sample_log(), &all).unwrap(), w.head());
}

#[tokio::test]
async fn a_detached_reader_picks_up_new_segments() {
    let e = env();
    let mut w = e.writer(e.small_segments(3)).await;
    w.append(sample_records(1..4)).await.unwrap();
    w.record_acked_head().await.unwrap();
    let detached = e.detached();
    assert!(detached.sealed_ranges().unwrap().is_empty());
    for b in 1..6u64 {
        w.append(sample_records(b * 3 + 1..b * 3 + 4))
            .await
            .unwrap();
    }
    // The live reader sees rollover immediately. The detached reader must
    // wait until its acknowledgement covers the successor.
    let sealed = w.reader().sealed_ranges().unwrap();
    assert!(!sealed.is_empty());
    assert!(detached.sealed_ranges().unwrap().is_empty());
    w.record_acked_head().await.unwrap();
    assert_eq!(detached.sealed_ranges().unwrap(), sealed);
    assert!(e.segment_count() >= 3);
    let all = read_all(&detached, 4).await;
    assert_eq!(sealed.len() + 1, e.segment_count());
    assert_eq!(sealed.first().unwrap().start, all.first().unwrap().id());
    assert!(sealed.last().unwrap().end <= all.last().unwrap().id());
    assert_eq!(ids(&all), (1..=18).collect::<Vec<_>>());
    assert_eq!(verify(&sample_log(), &all).unwrap(), w.head());
}

// --- Damage ---

/// Flips one bit in the payload of the `n`th frame (1-based) of segment 1.
fn damage_frame(e: &Env, n: usize, fix_crc: bool) {
    let path = e.dir.path().join(segment_file_name(SeqId::FIRST));
    let mut bytes = std::fs::read(&path).unwrap();
    let mut at = 81;
    for _ in 1..n {
        let len = u32::from_be_bytes(bytes[at + 5..at + 9].try_into().unwrap()) as usize;
        at += 13 + len;
    }
    let len = u32::from_be_bytes(bytes[at + 5..at + 9].try_into().unwrap()) as usize;
    bytes[at + 13 + len - 40] ^= 0x01; // inside the record body
    if fix_crc {
        let crc = crc32c::crc32c_append(
            crc32c::crc32c(&bytes[at + 4..at + 9]),
            &bytes[at + 13..at + 13 + len],
        );
        bytes[at + 9..at + 13].copy_from_slice(&crc.to_be_bytes());
    }
    std::fs::write(&path, bytes).unwrap();
}

#[tokio::test]
async fn a_damaged_frame_is_an_error_with_an_alarm_and_is_never_skipped() {
    let e = env();
    let mut w = e.writer(e.builder()).await;
    w.append(sample_records(1..7)).await.unwrap();
    let r = w.reader();
    damage_frame(&e, 4, false);

    // Rows before the damage are still served.
    assert_eq!(ids(&r.rows_since(None, limit(3)).await.unwrap()), [1, 2, 3]);
    // A read that reaches it fails: nothing after it is returned instead.
    let err = r
        .rows_since(Some(SeqId::new(3).unwrap()), limit(10))
        .await
        .unwrap_err();
    match &err {
        ReadError::Storage(source) => {
            assert!(matches!(
                source.downcast_ref::<WalError>(),
                Some(WalError::Damaged { segment, .. }) if *segment == SeqId::FIRST
            ))
        }
        other => panic!("{other:?}"),
    }
    let err = r.rows_since(None, limit(10)).await;
    assert!(err.is_err(), "a read spanning the damage fails as a whole");
    let alarms = e.alarms.alarms();
    assert_eq!(alarms.len(), 2, "one alarm per failed read: {alarms:?}");
    assert!(matches!(alarms[0].kind, AlarmKind::Corruption { .. }));
    assert_eq!(alarms[0].severity(), Severity::Critical);
    assert!(
        matches!(alarms[0].location, AlarmSite::Bytes { segment, .. } if segment == SeqId::FIRST)
    );
}

#[tokio::test]
async fn a_rewritten_frame_fails_the_hash_check() {
    let e = env();
    let mut w = e.writer(e.builder()).await;
    w.append(sample_records(1..5)).await.unwrap();
    let r = w.reader();
    damage_frame(&e, 2, true);
    let err = r.rows_since(None, limit(10)).await.unwrap_err();
    assert!(matches!(err, ReadError::Corrupt(_)), "{err:?}");
    assert!(matches!(
        e.alarms.alarms()[0].kind,
        AlarmKind::Corruption { .. }
    ));
}

#[tokio::test]
async fn small_read_buffer_and_replay_queue_preserve_previously_written_evidence() {
    let env = env();
    let mut writer = env.writer(env.builder()).await;
    writer.append(sample_records(1..21)).await.unwrap();
    writer.close().await.unwrap();
    let baseline = WalReader::open_detached(env.builder().build().unwrap()).unwrap();
    let expected = baseline
        .rows_since_blocking(None, Limit::new(100).unwrap())
        .unwrap();
    let policy = kyubi_adapter_contract::configuration::StoragePolicy {
        reader_chunk_bytes: std::num::NonZeroUsize::new(1).unwrap(),
        replay_queue: std::num::NonZeroUsize::new(1).unwrap(),
        ..Default::default()
    };
    let reader = WalReader::open_detached(env.builder().policy(policy).build().unwrap()).unwrap();
    assert_eq!(
        reader.durable_head().unwrap(),
        baseline.durable_head().unwrap()
    );
    let actual = reader
        .rows_since_blocking(None, Limit::new(100).unwrap())
        .unwrap();
    assert_eq!(actual, expected);
    let mut stream = reader.replay(SeqId::FIRST);
    let mut replayed = Vec::new();
    while let Some(item) = std::future::poll_fn(|cx| stream.as_mut().poll_next(cx)).await {
        replayed.push(item.unwrap());
    }
    assert_eq!(replayed, expected);
}

#[tokio::test]
async fn captured_writer_batch_budget_refuses_excess_without_sealing_or_losing_prior_data() {
    let env = env();
    let policy = kyubi_adapter_contract::configuration::StoragePolicy {
        batch_records: std::num::NonZeroUsize::new(2).unwrap(),
        acked_every_batches: std::num::NonZeroUsize::new(1).unwrap(),
        ..Default::default()
    };
    let mut writer = env.writer(env.builder().policy(policy)).await;
    writer.append(sample_records(1..3)).await.unwrap();
    let before = writer.head();
    assert!(writer.append(sample_records(3..6)).await.is_err());
    assert_eq!(writer.head(), before);
    writer.close().await.unwrap();
    let reader = WalReader::open_detached(env.builder().build().unwrap()).unwrap();
    let rows = reader
        .rows_since_blocking(None, Limit::new(100).unwrap())
        .unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(reader.durable_head().unwrap(), before);
}

#[tokio::test]
async fn idle_and_past_head_readers_reserve_no_rows_before_finding_data() {
    let e = env();
    let mut writer = e.writer(e.builder()).await;
    let live = writer.reader();
    let empty = live.rows_since_blocking(None, limit(10000)).unwrap();
    assert!(empty.is_empty());
    assert_eq!(
        empty.capacity(),
        0,
        "idle polling must not reserve nonexistent result rows"
    );
    let envelopes = writer.append(sample_records(1..3)).await.unwrap();
    writer.close().await.unwrap();
    let detached = e.detached();
    for reader in [&live, &detached] {
        let empty = reader
            .rows_since_blocking(Some(envelopes[1].id()), limit(10000))
            .unwrap();
        assert!(empty.is_empty());
        assert_eq!(empty.capacity(), 0);
    }
}

#[tokio::test]
async fn detached_acked_refresh_rejects_oversized_metadata_before_reading() {
    use kyubi_wal::{acked::ACKED_LEN, names::ACKED_FILE};
    let e = env();
    let writer = e.writer(e.builder()).await;
    let reader = e.detached();
    let path = e.dir.path().join(ACKED_FILE);
    let malformed = vec![0; ACKED_LEN + 1];
    std::fs::write(&path, &malformed).unwrap();
    e.faults.track_reads();
    assert!(reader.acked_head().is_err());
    assert_eq!(e.faults.largest_read_for(ACKED_FILE), None);
    assert_eq!(std::fs::read(&path).unwrap(), malformed);
    drop(reader);
    drop(writer);
}

/// A quiet log is seen by a reader in another process within the acknowledgement interval,
/// without its writer ticking: the writer keeps `ACKED` itself.
#[tokio::test]
async fn a_writer_that_stops_appending_records_its_acked_head_by_itself() {
    let e = env();
    let w = e
        .writer(
            e.builder()
                .clock(Arc::new(|| {
                    TimestampMs::new(
                        i64::try_from(
                            std::time::SystemTime::now()
                                .duration_since(std::time::UNIX_EPOCH)
                                .unwrap()
                                .as_millis(),
                        )
                        .unwrap(),
                    )
                }))
                .acked_interval(Duration::from_millis(20)),
        )
        .await;
    let envs = sample_records(1..4);
    let mut w = w;
    w.append(envs.clone()).await.unwrap();
    let r = e.detached();
    // The keeper wakes every interval; the bound is many intervals, so a busy machine passes.
    let mut seen = None;
    for _ in 0..250 {
        seen = r.acked_head().unwrap();
        if seen.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(seen, Some(ChainHead::of(&envs[2])));
    // Closing stops the keeper before the lock is released: the log reopens at once.
    w.close().await.unwrap();
    let again = e.writer(e.builder()).await;
    again.close().await.unwrap();
}
