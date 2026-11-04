//! Segment files under injected faults (ADR 0003): each failure has one
//! expected outcome, checked against the bytes on disk and the operations
//! attempted.

// Test-only file: fixtures are valid by construction.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::Path;
use std::sync::Arc;

use selvedge_core::testing::{sample_log, sealed_chain};
use selvedge_core::{Envelope, SeqId};
use selvedge_wal::header::SEGMENT_HEADER_LEN;
use selvedge_wal::names::{segment_file_name, temp_segment_file_name};
use selvedge_wal::testing::{Fault, FaultyStorage, Op};
use selvedge_wal::{
    FrameRead, IoOp, OsStorage, Segment, SegmentError, SegmentHeader, Storage, encode_frame,
    read_frame,
};
use tempfile::TempDir;

const HEADER: u64 = SEGMENT_HEADER_LEN as u64;

struct Fixture {
    dir: TempDir,
    faults: FaultyStorage,
    storage: Arc<dyn Storage>,
    envelopes: Vec<Envelope>,
}

fn fixture() -> Fixture {
    let faults = FaultyStorage::new();
    Fixture {
        dir: tempfile::tempdir().unwrap(),
        storage: Arc::new(faults.clone()),
        faults,
        envelopes: sealed_chain(&sample_log(), 6),
    }
}

impl Fixture {
    fn create(&self) -> Result<Segment<selvedge_wal::Open>, SegmentError> {
        let log = sample_log();
        Segment::create(
            &self.storage,
            self.dir.path(),
            &log,
            SeqId::FIRST,
            log.genesis(),
        )
    }

    /// Frames for envelopes `range` (0-based), back to back.
    fn frames(&self, range: std::ops::Range<usize>) -> Vec<u8> {
        let mut out = Vec::new();
        for e in &self.envelopes[range] {
            encode_frame(e, &mut out).unwrap();
        }
        out
    }

    fn segment_bytes(&self) -> Vec<u8> {
        std::fs::read(self.dir.path().join(segment_file_name(SeqId::FIRST))).unwrap()
    }

    /// The envelopes on disk after the header, read frame by frame.
    fn envelopes_on_disk(&self) -> Vec<Envelope> {
        let bytes = self.segment_bytes();
        let mut buf = &bytes[SEGMENT_HEADER_LEN..];
        let mut out = Vec::new();
        while let Ok(FrameRead::Complete { envelope, len }) = read_frame(buf) {
            out.push(envelope);
            buf = &buf[len..];
        }
        assert!(
            buf.is_empty(),
            "{} stray bytes after the last frame",
            buf.len()
        );
        out
    }
}

fn entries(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

// --- Normal operation ---

#[test]
fn create_is_atomic_and_durable() {
    let f = fixture();
    let segment = f.create().unwrap();
    assert_eq!(
        f.faults.ops(),
        [
            Op::Create,
            Op::Write(SEGMENT_HEADER_LEN),
            Op::Sync,
            Op::Rename,
            Op::SyncDir
        ],
        "write and sync under a temporary name, rename, then sync the directory"
    );
    assert_eq!(entries(f.dir.path()), [segment_file_name(SeqId::FIRST)]);
    assert_eq!(segment.len(), HEADER);
    assert!(segment.is_empty());
    let header = SegmentHeader::decode(&f.segment_bytes()).unwrap();
    assert_eq!(&header, segment.header());
    assert!(header.belongs_to(&sample_log()));
}

#[test]
fn append_writes_once_and_syncs_once() {
    let f = fixture();
    let mut segment = f.create().unwrap();
    f.faults.clear_ops();
    let frames = f.frames(0..3);
    segment.append(&frames).unwrap();
    assert_eq!(f.faults.ops(), [Op::Write(frames.len()), Op::Sync]);
    assert_eq!(segment.len(), HEADER + frames.len() as u64);
    assert_eq!(f.envelopes_on_disk(), f.envelopes[0..3]);
}

#[test]
fn sealed_segment_keeps_its_contents_and_reads_back() {
    let f = fixture();
    let mut segment = f.create().unwrap();
    segment.append(&f.frames(0..2)).unwrap();
    let sealed = segment.seal();
    let mut header = [0u8; SEGMENT_HEADER_LEN];
    sealed.read_exact_at(&mut header, 0).unwrap();
    assert_eq!(SegmentHeader::decode(&header).as_ref(), Ok(sealed.header()));
    assert_eq!(f.envelopes_on_disk(), f.envelopes[0..2]);
}

#[test]
fn real_file_system_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let storage: Arc<dyn Storage> = Arc::new(OsStorage);
    let log = sample_log();
    let mut segment =
        Segment::create(&storage, dir.path(), &log, SeqId::FIRST, log.genesis()).unwrap();
    let envelopes = sealed_chain(&log, 2);
    let mut frames = Vec::new();
    for e in &envelopes {
        encode_frame(e, &mut frames).unwrap();
    }
    segment.append(&frames).unwrap();
    let bytes = std::fs::read(segment.path()).unwrap();
    assert_eq!(bytes.len() as u64, segment.len());
}

// --- Write failures: undone, not fatal ---

#[test]
fn partial_write_is_truncated_back_and_the_segment_stays_usable() {
    let f = fixture();
    let mut segment = f.create().unwrap();
    segment.append(&f.frames(0..1)).unwrap();
    let durable = segment.len();
    f.faults.clear_ops();

    f.faults.inject(Fault::PartialWrite { written: 10 });
    let err = segment.append(&f.frames(1..3)).unwrap_err();
    assert!(
        matches!(
            err,
            SegmentError::Io {
                op: IoOp::Write,
                ..
            }
        ),
        "{err:?}"
    );
    assert!(!err.is_fatal());
    assert_eq!(
        f.faults.ops()[1..],
        [Op::SetLen(durable)],
        "undo the partial write"
    );
    assert_eq!(segment.len(), durable);
    assert_eq!(
        f.segment_bytes().len() as u64,
        durable,
        "no partial bytes left"
    );

    segment.append(&f.frames(1..3)).unwrap();
    assert_eq!(f.envelopes_on_disk(), f.envelopes[0..3]);
}

#[test]
fn disk_full_is_reported_as_back_pressure_and_recovers_when_space_returns() {
    let f = fixture();
    let mut segment = f.create().unwrap();
    let durable = segment.len();

    f.faults.inject(Fault::DiskFull { written: 5 });
    let err = segment.append(&f.frames(0..2)).unwrap_err();
    assert!(err.is_disk_full(), "{err:?}");
    assert!(!err.is_fatal());
    assert_eq!(f.segment_bytes().len() as u64, durable);

    segment.append(&f.frames(0..2)).unwrap();
    assert_eq!(f.envelopes_on_disk(), f.envelopes[0..2]);
}

#[test]
fn failure_to_undo_a_partial_write_is_fatal() {
    let f = fixture();
    let mut segment = f.create().unwrap();
    f.faults.inject(Fault::PartialWrite { written: 10 });
    f.faults.inject(Fault::TruncateFail);
    let err = segment.append(&f.frames(0..2)).unwrap_err();
    assert!(
        matches!(
            err,
            SegmentError::Fatal {
                op: IoOp::Truncate,
                ..
            }
        ),
        "{err:?}"
    );
    assert!(segment.is_poisoned());

    f.faults.clear_ops();
    assert!(matches!(
        segment.append(&f.frames(0..1)),
        Err(SegmentError::Poisoned)
    ));
    assert!(
        f.faults.ops().is_empty(),
        "a poisoned segment touches nothing"
    );
}

// --- Sync failures: fatal, never retried ---

#[test]
fn failed_sync_is_fatal_never_retried_and_poisons_the_segment() {
    let f = fixture();
    let mut segment = f.create().unwrap();
    segment.append(&f.frames(0..1)).unwrap();
    let durable = segment.len();
    f.faults.clear_ops();

    f.faults.inject(Fault::SyncFail);
    let frames = f.frames(1..3);
    let err = segment.append(&frames).unwrap_err();
    assert!(
        matches!(
            err,
            SegmentError::Fatal {
                op: IoOp::SyncFile,
                ..
            }
        ),
        "{err:?}"
    );
    assert!(err.is_fatal());
    assert_eq!(
        f.faults.ops(),
        [Op::Write(frames.len()), Op::Sync],
        "one sync, no retry, no truncation: after a failed sync nothing is trusted"
    );
    assert!(segment.is_poisoned());
    assert_eq!(
        segment.len(),
        durable,
        "the batch is never counted as durable"
    );

    f.faults.clear_ops();
    let err = segment.append(&f.frames(3..4)).unwrap_err();
    assert!(matches!(err, SegmentError::Poisoned));
    assert!(err.is_fatal());
    assert!(f.faults.ops().is_empty(), "no write after a failed sync");
}

#[test]
fn failed_header_sync_while_creating_is_fatal() {
    let f = fixture();
    f.faults.inject(Fault::SyncFail);
    let err = f.create().err().expect("create must fail");
    assert!(
        matches!(
            err,
            SegmentError::Fatal {
                op: IoOp::SyncFile,
                ..
            }
        ),
        "{err:?}"
    );
    assert!(
        !f.faults.ops().contains(&Op::Rename),
        "an unsynced header is never given its final name"
    );
}

// --- Segment creation ---

#[test]
fn failed_rename_removes_the_temporary_file_and_can_be_retried() {
    let f = fixture();
    f.faults.inject(Fault::RenameFail);
    let err = f.create().err().expect("create must fail");
    assert!(
        matches!(
            err,
            SegmentError::Io {
                op: IoOp::Rename,
                ..
            }
        ),
        "{err:?}"
    );
    assert!(!err.is_fatal());
    assert!(
        entries(f.dir.path()).is_empty(),
        "no temporary and no final file left: {:?}",
        entries(f.dir.path())
    );
    assert!(!f.faults.ops().contains(&Op::SyncDir));

    f.create().unwrap();
    assert_eq!(entries(f.dir.path()), [segment_file_name(SeqId::FIRST)]);
}

#[test]
fn failed_directory_sync_is_fatal() {
    let f = fixture();
    f.faults.inject(Fault::DirSyncFail);
    let err = f.create().err().expect("create must fail");
    assert!(
        matches!(
            err,
            SegmentError::Fatal {
                op: IoOp::SyncDir,
                ..
            }
        ),
        "{err:?}"
    );
    assert!(err.is_fatal());
    // The renamed file may or may not survive a crash; either way it holds
    // only a header and nothing was acknowledged. Recovery reads it as empty.
    assert!(!entries(f.dir.path()).contains(&temp_segment_file_name(SeqId::FIRST)));
}
