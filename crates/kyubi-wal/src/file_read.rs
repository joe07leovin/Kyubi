//! Bounded positional buffers shared by startup verification and ordinary reads.
use crate::{
    format::FormatError,
    frame::{FrameRead, read_frame_with},
    storage::{Storage, StorageFile},
};
use std::{io, path::Path};

#[derive(Debug)]
pub(crate) enum FileReadError {
    Io(io::Error),
    Format { offset: u64, error: FormatError },
}
impl From<io::Error> for FileReadError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

/// Allocate only an admitted request; allocation failure is a visible I/O failure.
pub(crate) fn read_range(file: &dyn StorageFile, offset: u64, len: usize) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(len)
        .map_err(|_| io::Error::new(io::ErrorKind::OutOfMemory, "WAL read allocation failed"))?;
    bytes.resize(len, 0);
    file.read_exact_at(&mut bytes, offset)?;
    Ok(bytes)
}
/// Reject a metadata file outside its versioned format envelope before allocating it.
pub(crate) fn metadata(
    storage: &dyn Storage,
    path: &Path,
    maximum: usize,
    what: &'static str,
) -> Result<Vec<u8>, FileReadError> {
    let file = storage.open_read(path)?;
    let size = file.size()?;
    if size > maximum as u64 {
        return Err(FileReadError::Format {
            offset: 0,
            error: FormatError::Truncated {
                what,
                needed: maximum,
                available: usize::try_from(size).unwrap_or(usize::MAX),
            },
        });
    }
    Ok(read_range(file.as_ref(), 0, size as usize)?)
}

/// One pinned file range. It never loads a whole segment because of its file size.
/// Only a validated frame length may extend the captured read-chunk floor.
pub(crate) struct FrameCursor {
    file: Box<dyn StorageFile>,
    end: u64,
    chunk_bytes: usize,
    buf: Vec<u8>,
    buf_at: u64,
    cursor: usize,
    owners: kyubi_core::KindOwners,
}
impl FrameCursor {
    pub(crate) fn new(
        file: Box<dyn StorageFile>,
        offset: u64,
        end: u64,
        chunk_bytes: usize,
        owners: kyubi_core::KindOwners,
    ) -> Self {
        Self {
            file,
            end,
            chunk_bytes,
            buf: Vec::new(),
            buf_at: offset,
            cursor: 0,
            owners,
        }
    }
    pub(crate) fn read_range(&self, offset: u64, len: usize) -> io::Result<Vec<u8>> {
        read_range(self.file.as_ref(), offset, len)
    }
    pub(crate) fn next_frame(&mut self) -> Result<Option<(u64, FrameRead)>, FileReadError> {
        loop {
            let at = self.buf_at + self.cursor as u64;
            if at >= self.end {
                return Ok(None);
            }
            match read_frame_with(&self.buf[self.cursor..], &self.owners) {
                Ok(frame @ FrameRead::Complete { len, .. }) => {
                    self.cursor += len;
                    return Ok(Some((at, frame)));
                }
                Ok(frame @ FrameRead::Incomplete { needed, .. }) => {
                    let remaining = self.end - at;
                    if (self.buf.len() - self.cursor) as u64 == remaining {
                        return Ok(Some((at, frame)));
                    }
                    // `needed` is admitted by read_frame's immutable wire ceiling.
                    // min is done in u64 so old large segments work on 32-bit hosts too.
                    let want = (needed.max(self.chunk_bytes) as u64).min(remaining) as usize;
                    self.buf = read_range(self.file.as_ref(), at, want)?;
                    self.buf_at = at;
                    self.cursor = 0;
                }
                Err(error) => return Err(FileReadError::Format { offset: at, error }),
            }
        }
    }
}
