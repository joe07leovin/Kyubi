//! Append-only, hash-chained write-ahead log.
//!
//! Implements the `LogStore`, `LogImport` and `RowReader` ports from
//! `kyubi-core`. Every batch is synced to disk before it is acknowledged;
//! replay quarantines and discards a torn tail and stops on corruption or a
//! broken chain (ADR 0003, ADR 0004).
//!
//! This crate is built in steps. So far: the on-disk formats ([`frame`],
//! [`header`], [`manifest`], [`acked`]), file names ([`names`]), the file
//! operations ([`storage`], [`fs_kind`]), segment files ([`segment`]),
//! configuration ([`config`]), opening with recovery ([`recovery`]), the
//! writers for both modes ([`writer`]), the reader ([`reader`]) and
//! batching ([`batcher`]).

#[cfg(not(any(unix, windows)))]
compile_error!("kyubi-wal supports Unix and Windows");

pub mod acked;
pub mod batcher;
pub mod config;
pub mod error;
mod file_read;
pub mod format;
pub mod frame;
pub mod frozen;
pub mod fs_kind;
pub mod header;
pub mod manifest;
pub mod names;
mod read;
pub mod reader;
pub mod recovery;
pub mod retention;
pub mod segment;
pub mod storage;
/// Verified read-only capture of a log's last acknowledged record.
pub mod tail;
#[cfg(feature = "test-support")]
pub mod testing;
pub mod verified;
pub mod writer;

pub use acked::{AckedHead, write_acked_head};
pub use batcher::{BatchPolicy, Batcher, OversizedRecord, framed_len};
pub use config::{AtRest, Clock, ConfigError, WalConfig, WalConfigBuilder, system_clock};
pub use error::{IoOp, SegmentError, WalError};
pub use format::FormatError;
pub use frame::{FrameRead, encode_frame, read_frame, read_frame_with};
pub use header::SegmentHeader;
pub use manifest::{LogMode, Manifest};
pub use reader::WalReader;
pub use recovery::{
    CorruptionKind, OpenError, OpenReport, OpenedWal, Quarantined, ReadOnlyWal, Recovered,
    SegmentInfo, SparseIndex, open, open_read_only,
};
pub use segment::{Open, Sealed, Segment};
pub use storage::{FileOwner, LockGuard, OsStorage, OwnedStorage, Storage, StorageFile};
pub use verified::Verified;
pub use writer::{Importing, Mode, Published, Sealing, WalWriter};

/// Bounded storage compression, applied before encryption and opened after seal verification.
pub mod compression;
