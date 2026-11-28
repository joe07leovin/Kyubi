//! Errors from file operations, classified by what the caller may do next.

use std::fmt;
use std::io;
use std::path::PathBuf;

/// Why the WAL refused or failed a write.
#[derive(Debug, thiserror::Error)]
pub enum WalError {
    /// A known logical record failed its owner's validation before use.
    #[error("invalid logical record: {0}")]
    InvalidRecord(String),
    /// Bounded storage compression or expansion failed; no record is skipped.
    #[error("storage compression: {0}")]
    Compression(String),

    /// The batch has more records than `max_batch_records`. Nothing was written.
    #[error("batch of {records} records exceeds max_batch_records {max}")]
    TooManyRecords {
        /// Records in the batch.
        records: usize,
        /// The limit.
        max: usize,
    },
    /// The framed batch is larger than `max_batch_bytes`. Nothing was written.
    #[error("batch of {bytes} bytes exceeds max_batch_bytes {max}")]
    TooManyBytes {
        /// Framed bytes in the batch.
        bytes: usize,
        /// The limit.
        max: usize,
    },
    /// An earlier fatal error stopped the WAL from accepting writes. Reopen it.
    #[error("WAL accepts no writes after a fatal error: {reason}")]
    Poisoned {
        /// The fatal error.
        reason: String,
    },
    /// The directory holds a log in the other mode.
    #[error("WAL is a {found:?} log, not {expected:?}")]
    WrongMode {
        /// The mode the writer needs.
        expected: crate::manifest::LogMode,
        /// The mode of the log.
        found: crate::manifest::LogMode,
    },
    /// Opening the directory failed.
    #[error("opening the WAL failed")]
    Open(#[source] Box<crate::recovery::OpenError>),
    /// A file operation failed.
    #[error(transparent)]
    Segment(#[from] SegmentError),
    /// An envelope could not be framed.
    #[error(transparent)]
    Format(#[from] crate::format::FormatError),
    /// A file could not be read.
    #[error("read {}: {source}", path.display())]
    Read {
        /// The file.
        path: std::path::PathBuf,
        /// The cause.
        #[source]
        source: io::Error,
    },
    /// Damaged data in the durable range: a read stopped there, nothing was
    /// skipped, and an alarm was raised.
    #[error("damaged data in segment {segment} at byte {offset}: {reason}")]
    Damaged {
        /// The segment, by first id.
        segment: kyubi_core::SeqId,
        /// Byte offset in the segment.
        offset: u64,
        /// What is wrong.
        reason: String,
    },
    /// The blocking worker thread failed.
    #[error("WAL worker failed: {0}")]
    Worker(String),
    /// A record could not be encrypted or opened at rest (a missing or wrong key, changed
    /// bytes); nothing is guessed.
    #[error("encryption at rest: {0}")]
    Cipher(String),
}

/// The file operation that failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IoOp {
    /// Creating a file.
    Create,
    /// Writing a segment header.
    WriteHeader,
    /// Writing frames.
    Write,
    /// Truncating back after a failed write.
    Truncate,
    /// Syncing a file's data.
    SyncFile,
    /// Renaming a new segment to its final name.
    Rename,
    /// Syncing a directory.
    SyncDir,
}

impl fmt::Display for IoOp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            IoOp::Create => "create",
            IoOp::WriteHeader => "write header",
            IoOp::Write => "write",
            IoOp::Truncate => "truncate",
            IoOp::SyncFile => "sync file",
            IoOp::Rename => "rename",
            IoOp::SyncDir => "sync directory",
        })
    }
}

/// A failed segment operation. Nothing was acknowledged in any case.
#[derive(Debug, thiserror::Error)]
pub enum SegmentError {
    /// The operation failed and was undone: the segment is as it was before
    /// and still accepts writes. Disk full is reported this way.
    #[error("{op} {}: {source}", path.display())]
    Io {
        /// What failed.
        op: IoOp,
        /// The file or directory.
        path: PathBuf,
        /// The cause.
        #[source]
        source: io::Error,
    },
    /// The file system can no longer be trusted: a sync failed, or a failed
    /// write could not be undone. The segment accepts no more writes; the WAL
    /// must stop writing, raise a critical alarm, and be reopened with full
    /// verification. Never retried (ADR 0003).
    #[error("fatal: {op} {} failed: {source}", path.display())]
    Fatal {
        /// What failed.
        op: IoOp,
        /// The file or directory.
        path: PathBuf,
        /// The cause.
        #[source]
        source: io::Error,
    },
    /// An earlier fatal error stopped this segment from accepting writes.
    #[error("segment accepts no writes after a fatal error")]
    Poisoned,
}

impl SegmentError {
    /// Whether the WAL must stop writing.
    pub fn is_fatal(&self) -> bool {
        matches!(self, SegmentError::Fatal { .. } | SegmentError::Poisoned)
    }

    /// Whether a write failed for lack of space. Not fatal: back-pressure.
    pub fn is_disk_full(&self) -> bool {
        matches!(self, SegmentError::Io { source, .. } if source.kind() == io::ErrorKind::StorageFull)
    }
}
