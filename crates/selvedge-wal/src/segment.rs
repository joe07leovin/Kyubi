//! Segment files as a typestate: an open segment accepts appends; a sealed
//! segment is read-only (ADR 0003).
//!
//! Failure rules, each covered by a test:
//!
//! | Failure | Outcome |
//! |---|---|
//! | write fails, fully or partly (disk full included) | truncate back, [`SegmentError::Io`], segment still usable |
//! | that truncation fails | [`SegmentError::Fatal`], segment poisoned |
//! | `sync_data` fails | [`SegmentError::Fatal`], segment poisoned; never retried |
//! | rename fails while creating | temporary file removed, [`SegmentError::Io`] |
//! | directory sync fails while creating | [`SegmentError::Fatal`] |
//!
//! A sealed segment cannot be appended to:
//!
//! ```compile_fail
//! # fn f(s: selvedge_wal::segment::Segment<selvedge_wal::segment::Sealed>) {
//! s.append(&[]);
//! # }
//! ```

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use selvedge_core::{Hash32, LogId, SeqId};

use crate::error::{IoOp, SegmentError};
use crate::header::{SEGMENT_HEADER_LEN, SegmentHeader};
use crate::names::{segment_file_name, temp_segment_file_name};
use crate::storage::{Storage, StorageFile};

/// State of a segment that accepts appends.
#[derive(Debug)]
pub struct Open {
    poisoned: bool,
}

/// State of a segment that no longer accepts appends.
#[derive(Debug)]
pub struct Sealed;

/// One segment file of a WAL directory.
pub struct Segment<S> {
    file: Box<dyn StorageFile>,
    path: PathBuf,
    header: SegmentHeader,
    /// Bytes known to be durable: the header plus every synced append.
    len: u64,
    state: S,
}

impl<S> Segment<S> {
    /// The segment's header.
    pub fn header(&self) -> &SegmentHeader {
        &self.header
    }

    /// The segment file's path.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Durable length in bytes, header included.
    pub fn len(&self) -> u64 {
        self.len
    }

    /// Whether the segment holds no frames.
    pub fn is_empty(&self) -> bool {
        self.len == SEGMENT_HEADER_LEN as u64
    }
}

impl Segment<Open> {
    /// Creates the segment of `log` starting at `first_id` in `dir`, atomically:
    /// written and synced under a temporary name, renamed, then the directory
    /// is synced. Only then does the segment exist for recovery.
    pub fn create(
        storage: &Arc<dyn Storage>,
        dir: &Path,
        log: &LogId,
        first_id: SeqId,
        prev_hash: Hash32,
    ) -> Result<Self, SegmentError> {
        let temp = dir.join(temp_segment_file_name(first_id));
        let path = dir.join(segment_file_name(first_id));
        let header = SegmentHeader::new(log, first_id, prev_hash);

        let mut file = storage
            .create_new(&temp)
            .map_err(|source| io_error(IoOp::Create, &temp, source))?;
        if let Err(source) = file.write_all_at(&header.encode(), 0) {
            let _ = storage.remove_file(&temp);
            return Err(io_error(IoOp::WriteHeader, &temp, source));
        }
        file.sync_data()
            .map_err(|source| fatal(IoOp::SyncFile, &temp, source))?;
        if let Err(source) = storage.rename(&temp, &path) {
            let _ = storage.remove_file(&temp);
            return Err(io_error(IoOp::Rename, &temp, source));
        }
        storage
            .sync_dir(dir)
            .map_err(|source| fatal(IoOp::SyncDir, dir, source))?;

        Ok(Self {
            file,
            path,
            header,
            len: SEGMENT_HEADER_LEN as u64,
            state: Open { poisoned: false },
        })
    }

    /// Reopens the last segment found on open, to keep appending to it.
    /// `len` is its valid length after recovery; the file must be exactly that long.
    pub fn reopen(storage: &Arc<dyn Storage>, path: &Path, len: u64) -> Result<Self, SegmentError> {
        let file = storage
            .open_rw(path)
            .map_err(|source| io_error(IoOp::Create, path, source))?;
        let mut header = [0u8; SEGMENT_HEADER_LEN];
        file.read_exact_at(&mut header, 0)
            .map_err(|source| io_error(IoOp::Create, path, source))?;
        let header = SegmentHeader::decode(&header).map_err(|e| {
            io_error(
                IoOp::Create,
                path,
                io::Error::new(io::ErrorKind::InvalidData, e),
            )
        })?;
        let size = file
            .size()
            .map_err(|source| io_error(IoOp::Create, path, source))?;
        if size != len {
            return Err(io_error(
                IoOp::Create,
                path,
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("segment is {size} bytes, recovery left {len}"),
                ),
            ));
        }
        Ok(Self {
            file,
            path: path.to_path_buf(),
            header,
            len,
            state: Open { poisoned: false },
        })
    }

    /// Appends `frames` with one write and makes them durable with one sync.
    ///
    /// On `Ok` the frames are durable. On any error nothing may be
    /// acknowledged; see the module docs for which errors are fatal.
    pub fn append(&mut self, frames: &[u8]) -> Result<(), SegmentError> {
        if self.state.poisoned {
            return Err(SegmentError::Poisoned);
        }
        if frames.is_empty() {
            return Ok(());
        }
        if let Err(source) = self.file.write_all_at(frames, self.len) {
            // Undo any partial write. Unsynced bytes that survive a crash
            // anyway are a torn tail, which recovery handles.
            return match self.file.set_len(self.len) {
                Ok(()) => Err(io_error(IoOp::Write, &self.path, source)),
                Err(truncate) => {
                    self.state.poisoned = true;
                    Err(fatal(IoOp::Truncate, &self.path, truncate))
                }
            };
        }
        if let Err(source) = self.file.sync_data() {
            // fsyncgate: after a failed sync the kernel may have dropped the
            // dirty pages and cleared the error. Nothing here can be trusted.
            self.state.poisoned = true;
            return Err(fatal(IoOp::SyncFile, &self.path, source));
        }
        self.len += frames.len() as u64;
        Ok(())
    }

    /// Whether a fatal error has stopped this segment from accepting writes.
    pub fn is_poisoned(&self) -> bool {
        self.state.poisoned
    }

    /// Stops accepting appends. Everything appended is already durable.
    pub fn seal(self) -> Segment<Sealed> {
        Segment {
            file: self.file,
            path: self.path,
            header: self.header,
            len: self.len,
            state: Sealed,
        }
    }
}

impl Segment<Sealed> {
    /// Reads `buf.len()` bytes at `offset`.
    pub fn read_exact_at(&self, buf: &mut [u8], offset: u64) -> io::Result<()> {
        self.file.read_exact_at(buf, offset)
    }
}

fn io_error(op: IoOp, path: &Path, source: io::Error) -> SegmentError {
    SegmentError::Io {
        op,
        path: path.to_path_buf(),
        source,
    }
}

fn fatal(op: IoOp, path: &Path, source: io::Error) -> SegmentError {
    SegmentError::Fatal {
        op,
        path: path.to_path_buf(),
        source,
    }
}
