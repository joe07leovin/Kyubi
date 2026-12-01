//! Opening a WAL directory (ADR 0003): checks, verification, repair, and the
//! read-only open.

// Test-only file: fixtures are valid by construction.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};
use std::sync::Arc;

use kyubi_core::testing::{RecordingAlarms, sample_log, sealed_chain};
use kyubi_core::{
    AlarmKind, AlarmSite, ChainFault, ChainHead, Envelope, Hash32, LogId, RecordRef, SeqId,
    Severity, TimestampMs,
};
use kyubi_wal::header::SEGMENT_HEADER_LEN;
use kyubi_wal::names::{
    ACKED_TEMP_FILE, LOCK_FILE, QUARANTINE_DIR, segment_file_name, temp_segment_file_name,
};
use kyubi_wal::testing::{FaultyStorage, Op};
use kyubi_wal::{
    CorruptionKind, FormatError, LogMode, OpenError, OsStorage, Segment, Storage, WalConfig,
    encode_frame, open, open_read_only, write_acked_head,
};
use tempfile::TempDir;

use crate::common;
use common::capture;

const NOW: i64 = 1_761_739_200_123;

struct Env {
    dir: TempDir,
    faults: FaultyStorage,
    storage: Arc<dyn Storage>,
    alarms: RecordingAlarms,
    /// The source chain the log is built from.
    envelopes: Vec<Envelope>,
}

fn env() -> Env {
    // Under the target directory, not /tmp, which is tmpfs on many Linux hosts.
    let dir = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let faults = FaultyStorage::new();
    faults.set_filesystem("ext4");
    Env {
        dir,
        storage: Arc::new(faults.clone()),
        faults,
        alarms: RecordingAlarms::new(),
        envelopes: sealed_chain(&sample_log(), 12),
    }
}

impl Env {
    fn path(&self) -> &Path {
        self.dir.path()
    }

    fn builder(&self) -> kyubi_wal::WalConfigBuilder {
        WalConfig::builder(
            self.path(),
            sample_log(),
            LogMode::Sealing,
            Arc::new(self.alarms.clone()),
        )
        .plaintext("test fixture")
        .storage(self.storage.clone())
        .clock(Arc::new(|| TimestampMs::new(NOW)))
        .index_stride(2)
    }

    fn config(&self) -> WalConfig {
        self.builder().build().unwrap()
    }

    /// A log whose segments hold `sizes[i]` envelopes each, built directly
    /// with segment files. Returns nothing; inspect with the helpers.
    fn build(&self, sizes: &[usize]) {
        drop(open(self.config()).unwrap());
        let log = sample_log();
        let mut next = 0;
        for &size in sizes {
            let prev = if next == 0 {
                log.genesis()
            } else {
                *self.envelopes[next - 1].hash()
            };
            let mut segment = Segment::create(
                &self.storage,
                self.path(),
                &log,
                self.envelopes[next].id(),
                prev,
            )
            .unwrap();
            segment
                .append(&frames(&self.envelopes[next..next + size]))
                .unwrap();
            next += size;
        }
        self.faults.clear_ops();
    }

    fn segment(&self, first_id: u64) -> PathBuf {
        self.path()
            .join(segment_file_name(SeqId::new(first_id).unwrap()))
    }

    fn head_of(&self, n: usize) -> Option<ChainHead> {
        n.checked_sub(1).map(|i| ChainHead::of(&self.envelopes[i]))
    }

    fn modifying_ops(&self) -> Vec<Op> {
        self.faults.ops().into_iter().filter(Op::modifies).collect()
    }

    fn alarm_kinds(&self) -> Vec<AlarmKind> {
        self.alarms.alarms().into_iter().map(|a| a.kind).collect()
    }
}

fn frames(envelopes: &[Envelope]) -> Vec<u8> {
    let mut out = Vec::new();
    for e in envelopes {
        encode_frame(e, &mut out).unwrap();
    }
    out
}

fn append_raw(path: &Path, bytes: &[u8]) {
    use std::io::Write;
    std::fs::OpenOptions::new()
        .append(true)
        .open(path)
        .unwrap()
        .write_all(bytes)
        .unwrap();
}

fn entries(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

fn corruption(err: &OpenError) -> &CorruptionKind {
    match err {
        OpenError::Corrupt { kind, .. } => kind,
        other => panic!("expected OpenError::Corrupt, got {other:?}"),
    }
}

fn assert_one_critical_corruption(e: &Env) {
    let alarms = e.alarms.alarms();
    assert_eq!(alarms.len(), 1, "{alarms:?}");
    assert!(matches!(alarms[0].kind, AlarmKind::Corruption { .. }));
    assert_eq!(alarms[0].severity(), Severity::Critical);
    assert_eq!(alarms[0].raised_at, TimestampMs::new(NOW));
}

// --- Clean opens and the lock ---

#[test]
fn clean_open_of_a_new_directory() {
    let e = env();
    let wal = open(e.config()).unwrap();
    let report = wal.report();
    assert_eq!(report.records, 0);
    assert_eq!(report.segments, 0);
    assert_eq!(report.head, None);
    assert_eq!(report.quarantined, None);
    assert_eq!(report.log, sample_log());
    assert_eq!(report.mode, LogMode::Sealing);
    assert!(report.trusted_storage);
    assert_eq!(entries(e.path()), ["LOCK", "MANIFEST"]);
    assert!(e.alarms.alarms().is_empty());
}

#[test]
fn clean_open_of_an_existing_log_verifies_everything_and_changes_nothing() {
    let e = env();
    e.build(&[3, 3, 2]);
    let wal = open(e.config()).unwrap();
    let r = wal.recovered();
    assert_eq!(r.head, e.head_of(8));
    assert_eq!(r.records, 8);
    assert_eq!(r.segments.len(), 3);
    assert_eq!(
        r.segments
            .iter()
            .map(|s| s.last_id.unwrap().get())
            .collect::<Vec<_>>(),
        [3, 6, 8]
    );
    // Stride 2: entries at the first frame of each segment, then every second frame.
    let ids: Vec<u64> = r.index.entries().iter().map(|e| e.id.get()).collect();
    assert_eq!(ids, [1, 3, 4, 6, 7]);
    let at5 = r.index.locate(SeqId::new(5).unwrap()).unwrap();
    assert_eq!((at5.id.get(), at5.segment), (4, 1));
    assert_eq!(at5.offset, SEGMENT_HEADER_LEN as u64);
    assert!(e.modifying_ops().is_empty(), "{:?}", e.modifying_ops());
    assert!(e.alarms.alarms().is_empty());
}

#[test]
fn a_second_writer_is_refused_until_the_first_closes() {
    let e = env();
    let first = open(e.config()).unwrap();
    assert!(matches!(open(e.config()), Err(OpenError::Locked { .. })));
    drop(first);
    open(e.config()).unwrap();
}

#[test]
fn the_lock_is_taken_before_any_repair() {
    let e = env();
    e.build(&[3]);
    let temp = e
        .path()
        .join(temp_segment_file_name(SeqId::new(99).unwrap()));
    std::fs::write(&temp, b"left by a crash").unwrap();
    append_raw(&e.segment(1), &frames(&e.envelopes[3..4])[..20]);
    let before = std::fs::read(e.segment(1)).unwrap();

    // Another process holds the lock: the open must stop before repairing anything.
    let held = OsStorage.lock_exclusive(&e.path().join(LOCK_FILE)).unwrap();
    assert!(matches!(open(e.config()), Err(OpenError::Locked { .. })));
    assert!(e.modifying_ops().is_empty(), "{:?}", e.modifying_ops());
    assert!(temp.exists());
    assert_eq!(std::fs::read(e.segment(1)).unwrap(), before);
    assert!(!e.path().join(QUARANTINE_DIR).exists());
    drop(held);

    // With the lock free, the repairs happen, and only after the lock.
    let wal = open(e.config()).unwrap();
    let ops = e.faults.ops();
    let lock = ops.iter().position(|o| *o == Op::Lock).unwrap();
    let first_change = ops.iter().position(Op::modifies).unwrap();
    assert!(lock < first_change, "{ops:?}");
    assert!(!temp.exists());
    assert_eq!(wal.report().temp_files_removed, 1);
    assert!(wal.report().quarantined.is_some());
}

// --- Storage check and startup log ---

#[test]
fn untrusted_storage_is_refused_before_anything_is_written() {
    for fs in ["nfs4", "tmpfs", "fuse.sshfs", "overlay", "unknown"] {
        let e = env();
        e.faults.set_filesystem(fs);
        match open(e.config()) {
            Err(OpenError::UnsafeStorage { filesystem, .. }) => assert_eq!(filesystem, fs),
            Err(other) => panic!("{fs}: {other:?}"),
            Ok(_) => panic!("{fs}: opened"),
        }
        assert!(
            entries(e.path()).is_empty(),
            "{fs}: {:?}",
            entries(e.path())
        );
    }
}

#[test]
fn untrusted_storage_opens_with_a_warning_when_allowed() {
    let e = env();
    e.faults.set_filesystem("nfs4");
    let config = e.builder().allow_unsafe_storage(true).build().unwrap();
    let (result, events) = capture(|| open(config));
    let wal = result.unwrap();
    assert_eq!(wal.report().filesystem, "nfs4");
    assert!(!wal.report().trusted_storage);
    assert!(
        events
            .iter()
            .any(|ev| ev.level == tracing::Level::WARN && ev.fields["filesystem"] == "nfs4"),
        "{events:?}"
    );
}

#[test]
fn the_real_file_system_is_probed_and_reported() {
    let dir = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let config = WalConfig::builder(
        dir.path(),
        sample_log(),
        LogMode::Sealing,
        Arc::new(RecordingAlarms::new()),
    )
    .allow_unsafe_storage(true)
    .plaintext("test fixture")
    .build()
    .unwrap();
    let wal = open(config).unwrap();
    assert_eq!(
        wal.report().filesystem,
        kyubi_wal::fs_kind::probe(dir.path()).unwrap()
    );
}

#[test]
fn the_startup_log_names_path_file_system_mode_duration_and_records() {
    let e = env();
    e.build(&[2, 3]);
    let (result, events) = capture(|| open(e.config()));
    result.unwrap();
    let opened = events
        .iter()
        .find(|ev| ev.message == "WAL opened")
        .expect("startup log");
    assert_eq!(opened.level, tracing::Level::INFO);
    assert_eq!(opened.fields["dir"], e.path().display().to_string());
    assert_eq!(opened.fields["filesystem"], "ext4");
    assert_eq!(opened.fields["mode"], "Sealing");
    assert_eq!(opened.fields["log"], "pbg-salts-edge01/raw");
    assert_eq!(opened.fields["records"], "5");
    assert!(opened.fields.contains_key("duration_ms"));
}

// --- Torn tails ---

#[test]
fn a_torn_tail_in_the_last_segment_is_quarantined_then_truncated() {
    let e = env();
    e.build(&[3, 3]);
    let durable = std::fs::metadata(e.segment(4)).unwrap().len();
    // Envelope 7's frame, cut 7 bytes short.
    let torn = frames(&e.envelopes[6..7]);
    let torn = &torn[..torn.len() - 7];
    append_raw(&e.segment(4), torn);

    let wal = open(e.config()).unwrap();
    let q = wal.report().quarantined.clone().unwrap();
    assert_eq!(
        (q.segment.get(), q.offset, q.bytes),
        (4, durable, torn.len() as u64)
    );
    assert_eq!(
        std::fs::read(&q.file).unwrap(),
        torn,
        "the torn bytes are kept"
    );
    assert_eq!(
        q.file.file_name().unwrap().to_str().unwrap(),
        "20251029T120000.123Z-00000000000000000004.torn"
    );
    assert_eq!(std::fs::metadata(e.segment(4)).unwrap().len(), durable);
    assert_eq!(wal.recovered().head, e.head_of(6));
    // Quarantine is durable before the segment is truncated.
    let ops = e.faults.ops();
    let truncate = ops.iter().position(|o| matches!(o, Op::SetLen(_))).unwrap();
    let copy_synced = ops.iter().rposition(|o| *o == Op::Sync).unwrap();
    assert!(ops[..truncate].contains(&Op::Sync), "{ops:?}");
    assert!(
        copy_synced > truncate,
        "the truncation itself is synced too: {ops:?}"
    );

    let alarms = e.alarms.alarms();
    assert_eq!(alarms.len(), 1);
    assert!(
        matches!(alarms[0].kind, AlarmKind::TornTailQuarantined { bytes, .. } if bytes == torn.len() as u64)
    );
    assert_eq!(alarms[0].severity(), Severity::Warning);
    assert_eq!(
        alarms[0].location,
        AlarmSite::Bytes {
            log: sample_log(),
            segment: SeqId::new(4).unwrap(),
            offset: durable
        }
    );

    drop(wal);
    let again = open(e.config()).unwrap();
    assert_eq!(
        again.report().quarantined,
        None,
        "a second open finds nothing to repair"
    );
}

#[test]
fn a_cut_anywhere_in_the_last_batch_keeps_exactly_the_whole_frames() {
    let base = env();
    let batch = frames(&base.envelopes[3..6]);
    let ends: Vec<usize> = (3..6)
        .scan(0, |end, i| {
            *end += frames(&base.envelopes[i..i + 1]).len();
            Some(*end)
        })
        .collect();
    // Every byte next to a frame boundary, and every fifth byte in between.
    let cuts = (1..batch.len()).filter(|c| c % 5 == 0 || ends.iter().any(|e| c.abs_diff(*e) <= 1));
    for cut in cuts {
        let e = env();
        e.build(&[3]);
        append_raw(&e.segment(1), &batch[..cut]);
        let wal = open(e.config()).unwrap();
        let whole = ends.iter().filter(|&&end| end <= cut).count();
        assert_eq!(wal.recovered().head, e.head_of(3 + whole), "cut at {cut}");
        let torn = cut - ends.get(whole.wrapping_sub(1)).copied().unwrap_or(0);
        let torn = if whole == 0 { cut } else { torn };
        assert_eq!(
            wal.report().quarantined.as_ref().map(|q| q.bytes),
            (torn > 0).then_some(torn as u64),
            "cut at {cut}"
        );
    }
}

#[test]
fn damage_followed_by_later_whole_frames_in_the_last_segment_is_not_a_torn_tail() {
    let e = env();
    e.build(&[3]);
    let mut damaged = frames(&e.envelopes[3..4]);
    let last = damaged.len() - 1;
    damaged[last] ^= 1;
    append_raw(&e.segment(1), &damaged);
    // Two later batches, whole and chained, sealed after the damaged frame.
    append_raw(&e.segment(1), &frames(&e.envelopes[4..5]));
    append_raw(&e.segment(1), &frames(&e.envelopes[5..6]));
    let err = open(e.config()).err().unwrap();
    assert!(
        matches!(
            corruption(&err),
            CorruptionKind::Frame(FormatError::CrcMismatch { .. })
        ),
        "{err:?}"
    );
    assert_one_critical_corruption(&e);
    assert!(
        e.modifying_ops().is_empty(),
        "nothing is quarantined or cut"
    );
}

#[test]
fn damage_in_an_earlier_segment_is_fatal() {
    // A torn-looking end of a sealed segment.
    let e = env();
    e.build(&[3, 3]);
    append_raw(&e.segment(1), &frames(&e.envelopes[3..4])[..10]);
    let err = open(e.config()).err().unwrap();
    assert!(
        matches!(corruption(&err), CorruptionKind::Frame(_)),
        "{err:?}"
    );
    assert_one_critical_corruption(&e);
    assert!(e.modifying_ops().is_empty());

    // A flipped bit inside a sealed segment.
    let e = env();
    e.build(&[3, 3]);
    let mut bytes = std::fs::read(e.segment(1)).unwrap();
    let last = bytes.len() - 1;
    bytes[last] ^= 1;
    std::fs::write(e.segment(1), &bytes).unwrap();
    let err = open(e.config()).err().unwrap();
    assert!(matches!(
        corruption(&err),
        CorruptionKind::Frame(FormatError::CrcMismatch { .. })
    ));
    assert_one_critical_corruption(&e);
}

#[test]
fn a_rewritten_frame_in_the_last_segment_is_not_a_torn_tail() {
    let e = env();
    e.build(&[3]);
    let mut bytes = std::fs::read(e.segment(1)).unwrap();
    let last = bytes.len() - 1;
    bytes[last] ^= 1;
    // Fix the frame's CRC, as a deliberate rewrite would.
    let start = bytes.len() - frames(&e.envelopes[2..3]).len();
    let crc = crc32c::crc32c_append(
        crc32c::crc32c(&bytes[start + 4..start + 9]),
        &bytes[start + 13..],
    );
    bytes[start + 9..start + 13].copy_from_slice(&crc.to_be_bytes());
    std::fs::write(e.segment(1), &bytes).unwrap();
    let err = open(e.config()).err().unwrap();
    assert!(
        matches!(
            corruption(&err),
            CorruptionKind::Frame(FormatError::Envelope(_))
        ),
        "{err:?}"
    );
    assert_one_critical_corruption(&e);
    assert!(e.modifying_ops().is_empty());
}

#[test]
fn a_tail_above_the_current_batch_allowance_is_preserved_as_a_budget_refusal() {
    let e = env();
    e.build(&[3]);
    append_raw(&e.segment(1), &vec![0xAB; 300]);
    let config = e
        .builder()
        .max_batch_bytes(200)
        .max_segment_bytes(1 << 20)
        .build()
        .unwrap();
    let err = open(config).err().unwrap();
    assert!(matches!(
        err,
        OpenError::RecoveryBudget {
            bytes: 300,
            max: 200,
            ..
        }
    ));
    assert!(e.alarms.alarms().is_empty());
    assert!(e.modifying_ops().is_empty());
}

// --- The acknowledged head ---

fn write_acked(e: &Env, n: usize) {
    write_acked_head(&e.storage, e.path(), &sample_log(), e.head_of(n).unwrap()).unwrap();
    e.faults.clear_ops();
}

#[test]
fn an_acknowledged_head_inside_the_log_opens_normally() {
    let e = env();
    e.build(&[3, 3]);
    write_acked(&e, 5);
    let wal = open(e.config()).unwrap();
    assert_eq!(wal.recovered().head, e.head_of(6));
    assert!(e.alarms.alarms().is_empty());
}

#[test]
fn truncation_never_goes_below_the_acknowledged_head() {
    let e = env();
    e.build(&[3]);
    // Envelope 4 was acknowledged, but its frame is now cut short.
    append_raw(&e.segment(1), &frames(&e.envelopes[3..4])[..30]);
    write_acked_head(&e.storage, e.path(), &sample_log(), e.head_of(4).unwrap()).unwrap();
    e.faults.clear_ops();
    let before = std::fs::read(e.segment(1)).unwrap();

    match open(e.config()) {
        Err(OpenError::AcknowledgedDataLost {
            acknowledged,
            recovered,
            ..
        }) => assert_eq!(
            (acknowledged.get(), recovered.map(SeqId::get)),
            (4, Some(3))
        ),
        other => panic!("{:?}", other.err()),
    }
    assert!(
        e.modifying_ops().is_empty(),
        "nothing is truncated: {:?}",
        e.modifying_ops()
    );
    assert_eq!(std::fs::read(e.segment(1)).unwrap(), before);
    assert!(!e.path().join(QUARANTINE_DIR).exists());
    let alarms = e.alarms.alarms();
    assert_eq!(alarms.len(), 1);
    assert_eq!(alarms[0].severity(), Severity::Critical);
    assert_eq!(
        alarms[0].kind,
        AlarmKind::AcknowledgedDataLost {
            acknowledged: SeqId::new(4).unwrap(),
            recovered: Some(SeqId::new(3).unwrap())
        }
    );
}

#[test]
fn a_lost_last_segment_below_the_acknowledged_head_is_refused() {
    let e = env();
    e.build(&[3, 3]);
    write_acked(&e, 6);
    std::fs::remove_file(e.segment(4)).unwrap();
    assert!(matches!(
        open(e.config()),
        Err(OpenError::AcknowledgedDataLost { .. })
    ));
}

#[test]
fn a_rewritten_tail_that_does_not_match_the_acknowledged_hash_is_refused() {
    let e = env();
    e.build(&[3]);
    write_acked(&e, 3);
    // Replace envelope 3 with a different, validly chained envelope.
    let forged = Envelope::seal(
        e.envelopes[2].id(),
        *e.envelopes[1].hash(),
        e.envelopes[0].record().clone(),
    );
    let bytes = std::fs::read(e.segment(1)).unwrap();
    let keep = bytes.len() - frames(&e.envelopes[2..3]).len();
    let mut rewritten = bytes[..keep].to_vec();
    rewritten.extend(frames(&[forged]));
    std::fs::write(e.segment(1), rewritten).unwrap();
    assert!(matches!(
        open(e.config()),
        Err(OpenError::AcknowledgedDataLost { .. })
    ));
    assert_eq!(e.alarm_kinds().len(), 1);
}

// --- Other damage ---

#[test]
fn a_broken_chain_is_fatal_with_its_place() {
    let e = env();
    drop(open(e.config()).unwrap());
    let log = sample_log();
    let mut segment =
        Segment::create(&e.storage, e.path(), &log, SeqId::FIRST, log.genesis()).unwrap();
    // Envelope 2 is resealed with a wrong link, so its own hash is valid.
    let bad = Envelope::seal(
        e.envelopes[1].id(),
        Hash32::from_bytes([9; 32]),
        e.envelopes[1].record().clone(),
    );
    segment
        .append(&frames(&[e.envelopes[0].clone(), bad]))
        .unwrap();
    let err = open(e.config()).err().unwrap();
    match &err {
        OpenError::Chain { error, .. } => {
            assert_eq!((error.index, error.id.get()), (1, 2));
            assert!(matches!(error.fault, ChainFault::BrokenLink { .. }));
        }
        other => panic!("{other:?}"),
    }
    let alarms = e.alarms.alarms();
    assert_eq!(alarms.len(), 1);
    assert!(matches!(alarms[0].kind, AlarmKind::ChainBroken { .. }));
    assert_eq!(
        alarms[0].location,
        AlarmSite::Record(RecordRef {
            log,
            seq: SeqId::new(2).unwrap()
        })
    );
}

#[test]
fn a_missing_middle_segment_is_fatal() {
    let e = env();
    e.build(&[3, 3, 3]);
    std::fs::remove_file(e.segment(4)).unwrap();
    let err = open(e.config()).err().unwrap();
    assert!(
        matches!(corruption(&err), CorruptionKind::SegmentGap { .. }),
        "{err:?}"
    );
    assert_one_critical_corruption(&e);
}

#[test]
fn a_segment_from_another_log_is_fatal() {
    let e = env();
    e.build(&[3]);
    let other = LogId::derived(sample_log().edge);
    std::fs::remove_file(e.segment(1)).unwrap();
    Segment::create(&e.storage, e.path(), &other, SeqId::FIRST, other.genesis()).unwrap();
    let err = open(e.config()).err().unwrap();
    assert_eq!(corruption(&err), &CorruptionKind::ForeignSegment);
    assert_one_critical_corruption(&e);
}

#[test]
fn segments_without_a_manifest_are_fatal() {
    let e = env();
    e.build(&[2]);
    std::fs::remove_file(e.path().join("MANIFEST")).unwrap();
    let err = open(e.config()).err().unwrap();
    assert_eq!(corruption(&err), &CorruptionKind::MissingManifest);
}

#[test]
fn the_wrong_log_or_mode_is_refused_without_an_alarm() {
    let e = env();
    e.build(&[2]);
    let import = WalConfig::builder(
        e.path(),
        sample_log(),
        LogMode::Import,
        Arc::new(e.alarms.clone()),
    )
    .storage(e.storage.clone())
    .plaintext("test fixture")
    .build()
    .unwrap();
    assert!(matches!(
        open(import),
        Err(OpenError::ManifestMismatch { .. })
    ));
    let other = WalConfig::builder(
        e.path(),
        LogId::derived(sample_log().edge),
        LogMode::Sealing,
        Arc::new(e.alarms.clone()),
    )
    .storage(e.storage.clone())
    .plaintext("test fixture")
    .build()
    .unwrap();
    assert!(matches!(
        open(other),
        Err(OpenError::ManifestMismatch { .. })
    ));
    assert!(
        e.alarms.alarms().is_empty(),
        "a configuration error, not damage"
    );
}

#[test]
fn leftover_temporary_files_are_removed_and_the_directory_synced() {
    let e = env();
    e.build(&[2]);
    for name in [
        temp_segment_file_name(SeqId::new(3).unwrap()),
        ACKED_TEMP_FILE.to_string(),
    ] {
        std::fs::write(e.path().join(name), b"partial").unwrap();
    }
    let wal = open(e.config()).unwrap();
    assert_eq!(wal.report().temp_files_removed, 2);
    assert_eq!(
        entries(e.path()),
        ["00000000000000000001.seg", "LOCK", "MANIFEST"]
    );
    let ops = e.faults.ops();
    let last_remove = ops.iter().rposition(|o| *o == Op::Remove).unwrap();
    assert!(ops[last_remove..].contains(&Op::SyncDir), "{ops:?}");
}

// --- The read-only open ---

#[test]
fn a_reader_opens_while_the_writer_holds_the_lock() {
    let e = env();
    e.build(&[3, 2]);
    let writer = open(e.config()).unwrap();
    let reader = open_read_only(&e.config()).unwrap();
    assert_eq!(reader.recovered.head, writer.recovered().head);
    assert_eq!(reader.recovered, *writer.recovered());
}

#[test]
fn a_reader_reports_the_acknowledged_head() {
    let e = env();
    e.build(&[3]);
    write_acked(&e, 3);
    let reader = open_read_only(&e.config()).unwrap();
    assert_eq!(reader.recovered.acked, e.head_of(3));
    assert_eq!(reader.recovered.acked, reader.recovered.head);
}

#[test]
fn a_reader_refuses_an_acknowledged_head_the_log_lost() {
    let e = env();
    e.build(&[3]);
    append_raw(&e.segment(1), &frames(&e.envelopes[3..4])[..30]);
    write_acked_head(&e.storage, e.path(), &sample_log(), e.head_of(4).unwrap()).unwrap();
    assert!(matches!(
        open_read_only(&e.config()),
        Err(OpenError::AcknowledgedDataLost { .. })
    ));
    assert!(e.alarms.alarms().is_empty(), "alarms are the writer's job");
}

#[test]
fn a_reader_leaves_a_torn_tail_alone() {
    let e = env();
    e.build(&[3]);
    append_raw(&e.segment(1), &frames(&e.envelopes[3..4])[..25]);
    let before = std::fs::read(e.segment(1)).unwrap();
    let reader = open_read_only(&e.config()).unwrap();
    assert_eq!(reader.recovered.head, e.head_of(3));
    assert!(e.modifying_ops().is_empty(), "{:?}", e.modifying_ops());
    assert!(!e.faults.ops().contains(&Op::Lock));
    assert_eq!(std::fs::read(e.segment(1)).unwrap(), before);
    assert!(e.alarms.alarms().is_empty(), "alarms are the writer's job");
}

#[test]
fn a_reader_reports_damage_without_raising_alarms() {
    let e = env();
    e.build(&[3, 3, 3]);
    std::fs::remove_file(e.segment(4)).unwrap();
    assert!(matches!(
        open_read_only(&e.config()),
        Err(OpenError::Corrupt { .. })
    ));
    assert!(e.alarms.alarms().is_empty());
}

#[test]
fn a_reader_needs_an_initialized_wal() {
    let e = env();
    assert!(matches!(
        open_read_only(&e.config()),
        Err(OpenError::NotInitialized { .. })
    ));
    let config = e.config();
    drop(e.dir);
    assert!(matches!(
        open_read_only(&config),
        Err(OpenError::NotInitialized { .. })
    ));
}

#[cfg(windows)]
#[test]
fn an_unpublished_quarantine_copy_is_rebuilt_from_the_original_tail() {
    let e = env();
    e.build(&[3, 3]);
    let torn = frames(&e.envelopes[6..7]);
    let torn = &torn[..torn.len() - 7];
    append_raw(&e.segment(4), torn);
    let qdir = e.path().join(QUARANTINE_DIR);
    std::fs::create_dir_all(&qdir).unwrap();
    let staged = qdir.join("20251029T120000.123Z-00000000000000000004.torn.tmp");
    std::fs::write(&staged, b"interrupted copy").unwrap();
    let wal = open(e.config()).unwrap();
    let q = wal.report().quarantined.as_ref().unwrap();
    assert_eq!(std::fs::read(&q.file).unwrap(), torn);
    assert!(!staged.exists());
    assert_eq!(wal.recovered().head, e.head_of(6));
}

#[test]
fn a_lowered_batch_allowance_cannot_relabel_an_older_partial_batch_as_corruption() {
    let e = env();
    e.build(&[3]);
    let next = frames(&e.envelopes[3..4]);
    let partial = &next[..next.len() - 1];
    append_raw(&e.segment(1), partial);
    let before = std::fs::read(e.segment(1)).unwrap();
    let low = e
        .builder()
        .max_batch_bytes(partial.len() - 1)
        .build()
        .unwrap();
    assert!(matches!(open(low), Err(OpenError::RecoveryBudget { .. })));
    assert_eq!(std::fs::read(e.segment(1)).unwrap(), before);
    assert!(e.alarms.alarms().is_empty());
    assert!(e.modifying_ops().is_empty());
    // Explicitly restoring the prior allowance permits the existing recovery path.
    let sufficient = e.builder().max_batch_bytes(next.len()).build().unwrap();
    let reopened = open(sufficient).unwrap();
    assert_eq!(reopened.recovered().head, e.head_of(3));
}

#[test]
fn startup_uses_captured_frame_buffer_instead_of_allocating_the_segment() {
    let e = env();
    e.build(&[12]);
    let maximum = e
        .envelopes
        .iter()
        .map(|envelope| frames(std::slice::from_ref(envelope)).len())
        .max()
        .unwrap()
        .max(SEGMENT_HEADER_LEN);
    let policy = kyubi_adapter_contract::configuration::StoragePolicy {
        reader_chunk_bytes: std::num::NonZeroUsize::new(1).unwrap(),
        ..Default::default()
    };
    e.faults.track_reads();
    let opened = open_read_only(&e.builder().policy(policy).build().unwrap()).unwrap();
    assert_eq!(opened.recovered.records, 12);
    assert_eq!(opened.recovered.head, e.head_of(12));
    let actual = e
        .faults
        .largest_read_for(&segment_file_name(SeqId::FIRST))
        .unwrap();
    assert!(
        actual <= maximum,
        "startup requested {actual} bytes; frame/header budget is {maximum}"
    );
}

#[test]
fn oversized_metadata_is_rejected_before_reading_and_never_repaired() {
    use kyubi_wal::{
        acked::ACKED_LEN,
        manifest::MAX_MANIFEST_LEN,
        names::{ACKED_FILE, MANIFEST_FILE},
    };
    for (name, maximum) in [(ACKED_FILE, ACKED_LEN), (MANIFEST_FILE, MAX_MANIFEST_LEN)] {
        let e = env();
        e.build(&[3]);
        let path = e.path().join(name);
        let malformed = vec![0; maximum + 1];
        std::fs::write(&path, &malformed).unwrap();
        e.faults.track_reads();
        let error = open_read_only(&e.config()).unwrap_err();
        assert!(matches!(
            corruption(&error),
            CorruptionKind::AckedHead(_) | CorruptionKind::Manifest(_)
        ));
        assert_eq!(e.faults.largest_read_for(name), None);
        assert_eq!(std::fs::read(&path).unwrap(), malformed);
        assert!(e.modifying_ops().is_empty());
    }
}
