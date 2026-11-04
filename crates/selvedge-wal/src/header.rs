//! Segment headers: the fixed start of every segment file.
//!
//! ```text
//! magic "SWLS" (4) | version (1) | log fingerprint (32) | first id (u64 BE) | prev_hash (32) | CRC-32C (u32 BE)
//! ```
//!
//! The log fingerprint is the log's genesis hash, so a segment from another
//! log is recognised on its own. `first_id` and `prev_hash` let the chain be
//! verified across segment boundaries, and from any segment onwards once
//! older segments have been removed (ADR 0004, edge retention). The CRC covers
//! everything between the magic and the CRC.

use selvedge_core::{Hash32, LogId, SeqId};

use crate::format::{FormatError, be_u32, be_u64, check_magic, crc};

/// Magic bytes that start every segment file.
pub const SEGMENT_MAGIC: [u8; 4] = *b"SWLS";
/// The segment header version this build writes and reads.
pub const SEGMENT_VERSION: u8 = 1;
/// Size of the segment header in bytes.
pub const SEGMENT_HEADER_LEN: usize = 81;

/// The header at the start of a segment file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SegmentHeader {
    /// Genesis hash of the log the segment belongs to.
    pub log_fingerprint: Hash32,
    /// Id of the first envelope in the segment.
    pub first_id: SeqId,
    /// Hash the first envelope links to: the previous segment's last hash,
    /// or the log's genesis for the first segment.
    pub prev_hash: Hash32,
}

impl SegmentHeader {
    /// The header for a segment of `log` starting at `first_id`.
    pub fn new(log: &LogId, first_id: SeqId, prev_hash: Hash32) -> Self {
        Self {
            log_fingerprint: log.genesis(),
            first_id,
            prev_hash,
        }
    }

    /// Whether this segment belongs to `log`.
    pub fn belongs_to(&self, log: &LogId) -> bool {
        self.log_fingerprint == log.genesis()
    }

    /// The header's bytes.
    pub fn encode(&self) -> [u8; SEGMENT_HEADER_LEN] {
        let mut out = [0u8; SEGMENT_HEADER_LEN];
        out[..4].copy_from_slice(&SEGMENT_MAGIC);
        out[4] = SEGMENT_VERSION;
        out[5..37].copy_from_slice(self.log_fingerprint.as_bytes());
        out[37..45].copy_from_slice(&self.first_id.get().to_be_bytes());
        out[45..77].copy_from_slice(self.prev_hash.as_bytes());
        let crc = crc(&[&out[4..77]]);
        out[77..].copy_from_slice(&crc.to_be_bytes());
        out
    }

    /// Reads a header from the start of `buf`. A header is written whole
    /// before a segment gets its final name, so a short one is an error.
    pub fn decode(buf: &[u8]) -> Result<Self, FormatError> {
        const WHAT: &str = "segment header";
        check_magic(WHAT, &SEGMENT_MAGIC, buf)?;
        if buf.len() < SEGMENT_HEADER_LEN {
            return Err(FormatError::Truncated {
                what: WHAT,
                needed: SEGMENT_HEADER_LEN,
                available: buf.len(),
            });
        }
        if buf[4] != SEGMENT_VERSION {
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
            first_id: SeqId::new(be_u64(&buf[37..45]))
                .map_err(|source| FormatError::InvalidValue { what: WHAT, source })?,
            prev_hash: hash(45..77),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use selvedge_core::testing::sample_log;

    fn header() -> SegmentHeader {
        let log = sample_log();
        SegmentHeader::new(
            &log,
            SeqId::new(52_817).unwrap(),
            Hash32::from_bytes([7; 32]),
        )
    }

    #[test]
    fn round_trip() {
        let h = header();
        assert_eq!(SegmentHeader::decode(&h.encode()), Ok(h));
    }

    #[test]
    fn identifies_its_log() {
        let h = header();
        assert!(h.belongs_to(&sample_log()));
        assert!(!h.belongs_to(&LogId::derived(sample_log().edge)));
    }

    #[test]
    fn short_header_is_truncated() {
        let bytes = header().encode();
        for n in 4..SEGMENT_HEADER_LEN {
            assert!(matches!(
                SegmentHeader::decode(&bytes[..n]),
                Err(FormatError::Truncated { .. })
            ));
        }
    }

    #[test]
    fn any_flipped_bit_is_rejected() {
        let bytes = header().encode();
        for i in 0..SEGMENT_HEADER_LEN {
            for bit in 0..8 {
                let mut b = bytes;
                b[i] ^= 1 << bit;
                assert!(SegmentHeader::decode(&b).is_err(), "byte {i} bit {bit}");
            }
        }
    }

    #[test]
    fn zero_first_id_is_invalid_even_with_a_valid_crc() {
        let mut bytes = header().encode();
        bytes[37..45].fill(0);
        let crc = crc(&[&bytes[4..77]]).to_be_bytes();
        bytes[77..].copy_from_slice(&crc);
        assert!(matches!(
            SegmentHeader::decode(&bytes),
            Err(FormatError::InvalidValue { .. })
        ));
    }
}
