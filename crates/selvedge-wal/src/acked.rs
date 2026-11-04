//! The acknowledged head: the last head known to have been acknowledged,
//! stored outside the segments so recovery can prove it lost nothing.
//!
//! ```text
//! magic "SWLA" (4) | version (1) | log fingerprint (32) | id (u64 BE) | hash (32) | CRC-32C (u32 BE)
//! ```
//!
//! On open, the recovered log must contain this id with this hash. If it does
//! not (a tail was lost, truncated or rewritten), the WAL refuses to open and
//! raises an alarm. The file is replaced atomically (temporary name, sync,
//! rename, directory sync), so it is always either the old or the new head.

use std::path::Path;
use std::sync::Arc;

use selvedge_core::{ChainHead, Envelope, Hash32, LogId, SeqId};

use crate::error::{IoOp, SegmentError};
use crate::format::{FormatError, be_u32, be_u64, check_magic, crc};
use crate::names::{ACKED_FILE, ACKED_TEMP_FILE};
use crate::storage::Storage;

/// Magic bytes that start the acknowledged-head file.
pub const ACKED_MAGIC: [u8; 4] = *b"SWLA";
/// The acknowledged-head format version this build writes and reads.
pub const ACKED_VERSION: u8 = 1;
/// Size of the acknowledged-head file in bytes.
pub const ACKED_LEN: usize = 81;

/// The contents of the acknowledged-head file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AckedHead {
    /// Genesis hash of the log the head belongs to.
    pub log_fingerprint: Hash32,
    /// The acknowledged id.
    pub id: SeqId,
    /// The hash of the envelope at that id.
    pub hash: Hash32,
}

impl AckedHead {
    /// The acknowledged head `head` of `log`.
    pub fn new(log: &LogId, head: ChainHead) -> Self {
        Self {
            log_fingerprint: log.genesis(),
            id: head.id(),
            hash: *head.hash(),
        }
    }

    /// The acknowledged head.
    pub fn head(&self) -> ChainHead {
        ChainHead::new(self.id, self.hash)
    }

    /// Whether `envelope` is the acknowledged one.
    pub fn matches(&self, envelope: &Envelope) -> bool {
        envelope.id() == self.id && envelope.hash() == &self.hash
    }

    /// The file's bytes.
    pub fn encode(&self) -> [u8; ACKED_LEN] {
        let mut out = [0u8; ACKED_LEN];
        out[..4].copy_from_slice(&ACKED_MAGIC);
        out[4] = ACKED_VERSION;
        out[5..37].copy_from_slice(self.log_fingerprint.as_bytes());
        out[37..45].copy_from_slice(&self.id.get().to_be_bytes());
        out[45..77].copy_from_slice(self.hash.as_bytes());
        let crc = crc(&[&out[4..77]]);
        out[77..].copy_from_slice(&crc.to_be_bytes());
        out
    }

    /// Reads the file's bytes. The file must be exactly one record.
    pub fn decode(buf: &[u8]) -> Result<Self, FormatError> {
        const WHAT: &str = "acknowledged head";
        check_magic(WHAT, &ACKED_MAGIC, buf)?;
        if buf.len() != ACKED_LEN {
            return Err(FormatError::Truncated {
                what: WHAT,
                needed: ACKED_LEN,
                available: buf.len(),
            });
        }
        if buf[4] != ACKED_VERSION {
            return Err(FormatError::UnsupportedVersion {
                what: WHAT,
                version: buf[4],
            });
        }
        let stored = be_u32(&buf[77..81]);
        let computed = crc(&[&buf[4..77]]);
        if stored != computed {
            return Err(FormatError::CrcMismatch {
                what: WHAT,
                stored,
                computed,
            });
        }
        let hash = |range: std::ops::Range<usize>| {
            let mut b = [0u8; 32];
            b.copy_from_slice(&buf[range]);
            Hash32::from_bytes(b)
        };
        Ok(Self {
            log_fingerprint: hash(5..37),
            id: SeqId::new(be_u64(&buf[37..45]))
                .map_err(|source| FormatError::InvalidValue { what: WHAT, source })?,
            hash: hash(45..77),
        })
    }
}

/// Atomically replaces `dir`'s acknowledged head with `head`.
///
/// Call only with a head that is durable in the log. Sync failures are fatal
/// ([`SegmentError::Fatal`]), as for segments.
pub fn write_acked_head(
    storage: &Arc<dyn Storage>,
    dir: &Path,
    log: &LogId,
    head: ChainHead,
) -> Result<(), SegmentError> {
    let temp = dir.join(ACKED_TEMP_FILE);
    let path = dir.join(ACKED_FILE);
    let io = |op, path: &Path| {
        let path = path.to_path_buf();
        move |source| SegmentError::Io { op, path, source }
    };
    let fatal = |op, path: &Path| {
        let path = path.to_path_buf();
        move |source| SegmentError::Fatal { op, path, source }
    };
    // A temporary file left by a crash never held anything acknowledged.
    let _ = storage.remove_file(&temp);
    let mut file = storage.create_new(&temp).map_err(io(IoOp::Create, &temp))?;
    if let Err(e) = file.write_all_at(&AckedHead::new(log, head).encode(), 0) {
        let _ = storage.remove_file(&temp);
        return Err(io(IoOp::Write, &temp)(e));
    }
    file.sync_data().map_err(fatal(IoOp::SyncFile, &temp))?;
    if let Err(e) = storage.rename(&temp, &path) {
        let _ = storage.remove_file(&temp);
        return Err(io(IoOp::Rename, &temp)(e));
    }
    storage.sync_dir(dir).map_err(fatal(IoOp::SyncDir, dir))
}

#[cfg(test)]
mod tests {
    use super::*;
    use selvedge_core::testing::{sample_log, sealed_chain};

    fn acked() -> AckedHead {
        let envs = sealed_chain(&sample_log(), 3);
        AckedHead::new(&sample_log(), ChainHead::of(&envs[2]))
    }

    #[test]
    fn round_trip() {
        let a = acked();
        assert_eq!(AckedHead::decode(&a.encode()), Ok(a));
    }

    #[test]
    fn matches_only_its_envelope() {
        let envs = sealed_chain(&sample_log(), 3);
        let a = acked();
        assert!(a.matches(&envs[2]));
        assert!(!a.matches(&envs[1]));
    }

    #[test]
    fn any_flipped_bit_and_any_wrong_length_is_rejected() {
        let bytes = acked().encode();
        for i in 0..ACKED_LEN {
            for bit in 0..8 {
                let mut b = bytes;
                b[i] ^= 1 << bit;
                assert!(AckedHead::decode(&b).is_err(), "byte {i} bit {bit}");
            }
        }
        for n in 0..ACKED_LEN {
            assert!(AckedHead::decode(&bytes[..n]).is_err());
        }
        let mut longer = bytes.to_vec();
        longer.push(0);
        assert!(AckedHead::decode(&longer).is_err());
    }
}
