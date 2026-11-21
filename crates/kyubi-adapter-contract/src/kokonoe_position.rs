//! Kokonoe's persisted position (ADR 0018, Delivery; M6 step 4).
//!
//! The position is the highest `seq` whose whole prefix has been handled:
//! published and `PUBACK`ed, or not published at all. It advances only over
//! a contiguous acknowledged prefix, like the WAL acknowledged head
//! (ADR 0003), and lives outside the log: it never changes the WAL format.
//!
//! ```text
//! magic "SWFP" (4) | version (1) | log fingerprint (32) | seq (u64 BE, 0 = none) | CRC-32C (u32 BE)
//! ```
//!
//! A file that is missing, corrupt or for another log is never trusted: the
//! caller resumes from the first record and republishes (never skips), and
//! subscribers drop the duplicates by `seq`.

use std::collections::VecDeque;

use kyubi_core::LogId;
use kyubi_core::{Hash32, SeqId};

/// Magic bytes that start a position file.
pub const POSITION_MAGIC: [u8; 4] = *b"SWFP";
/// The position format version this build writes and reads.
pub const POSITION_VERSION: u8 = 1;
/// Size of an encoded position in bytes.
pub const POSITION_LEN: usize = 49;

/// Why an encoded position was rejected.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PositionError {
    /// Not [`POSITION_LEN`] bytes.
    #[error("position is {0} bytes, expected {POSITION_LEN}")]
    Length(usize),
    /// Does not start with [`POSITION_MAGIC`].
    #[error("position magic mismatch")]
    Magic,
    /// A version this build does not read.
    #[error("position version {0} is not supported")]
    Version(u8),
    /// The checksum does not match the contents.
    #[error("position checksum mismatch")]
    Crc,
    /// Written for a different log.
    #[error("position belongs to a different log")]
    WrongLog,
}

/// Kokonoe's position in one log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KokonoePosition {
    log_fingerprint: Hash32,
    acked: Option<SeqId>,
}

impl KokonoePosition {
    /// The position in `log` after `acked` (`None`: nothing handled yet).
    pub fn new(log: &LogId, acked: Option<SeqId>) -> Self {
        Self {
            log_fingerprint: log.genesis(),
            acked,
        }
    }

    /// The highest `seq` whose whole prefix is handled.
    pub fn acked(&self) -> Option<SeqId> {
        self.acked
    }

    /// The first `seq` to read on resume.
    pub fn resume_from(&self) -> SeqId {
        next_after(self.acked)
    }

    /// Encodes the position in the file layout above.
    pub fn to_bytes(&self) -> [u8; POSITION_LEN] {
        let mut out = [0u8; POSITION_LEN];
        out[..4].copy_from_slice(&POSITION_MAGIC);
        out[4] = POSITION_VERSION;
        out[5..37].copy_from_slice(self.log_fingerprint.as_bytes());
        let seq = self.acked.map_or(0, SeqId::get);
        out[37..45].copy_from_slice(&seq.to_be_bytes());
        let crc = crc32c::crc32c(&out[..45]);
        out[45..].copy_from_slice(&crc.to_be_bytes());
        out
    }

    /// Decodes a position and checks it belongs to `log`.
    ///
    /// # Errors
    /// The bytes have the wrong length, magic, checksum, version or log fingerprint.
    pub fn from_bytes(bytes: &[u8], log: &LogId) -> Result<Self, PositionError> {
        let bytes: &[u8; POSITION_LEN] = bytes
            .try_into()
            .map_err(|_| PositionError::Length(bytes.len()))?;
        if bytes[..4] != POSITION_MAGIC {
            return Err(PositionError::Magic);
        }
        let mut crc = [0u8; 4];
        crc.copy_from_slice(&bytes[45..]);
        if crc32c::crc32c(&bytes[..45]) != u32::from_be_bytes(crc) {
            return Err(PositionError::Crc);
        }
        if bytes[4] != POSITION_VERSION {
            return Err(PositionError::Version(bytes[4]));
        }
        let mut fingerprint = [0u8; 32];
        fingerprint.copy_from_slice(&bytes[5..37]);
        if Hash32::from_bytes(fingerprint) != log.genesis() {
            return Err(PositionError::WrongLog);
        }
        let mut seq = [0u8; 8];
        seq.copy_from_slice(&bytes[37..45]);
        let acked = SeqId::new(u64::from_be_bytes(seq)).ok();
        Ok(Self::new(log, acked))
    }
}

fn next_after(seq: Option<SeqId>) -> SeqId {
    seq.and_then(|s| s.next().ok()).unwrap_or(SeqId::FIRST)
}

/// Why [`AckTracker::register`] refused a record.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("seq {seq} registered out of order (next expected after {after:?})")]
pub struct OutOfOrder {
    /// The refused `seq`.
    pub seq: u64,
    /// The last `seq` registered or acknowledged.
    pub after: Option<u64>,
}

/// Tracks records in flight and advances the position only over the
/// contiguous prefix whose records are all acknowledged (or not published).
///
/// Pure: no I/O, no clock. The driver registers each record it reads, in
/// `seq` order, and acknowledges by `seq` when the broker's `PUBACK` comes.
#[derive(Debug, Clone)]
pub struct AckTracker {
    position: Option<SeqId>,
    last: Option<SeqId>,
    inflight: VecDeque<(SeqId, bool)>,
}

impl AckTracker {
    /// A tracker resuming after `position`.
    pub fn new(position: Option<SeqId>) -> Self {
        Self {
            position,
            last: position,
            inflight: VecDeque::new(),
        }
    }

    /// The highest `seq` whose whole prefix is acknowledged.
    pub fn position(&self) -> Option<SeqId> {
        self.position
    }

    /// The next `seq` to read from the log.
    pub fn next_to_read(&self) -> SeqId {
        next_after(self.last)
    }

    /// Records registered but not yet acknowledged.
    pub fn unacked(&self) -> usize {
        self.inflight.iter().filter(|(_, acked)| !acked).count()
    }

    /// Registers `seq` as read. `published` is false for a record Kokonoe does
    /// not publish, which counts as acknowledged at once. Ids must rise;
    /// gaps between them are allowed (an id the log does not hold).
    ///
    /// # Errors
    /// The sequence does not strictly follow the last registered sequence.
    pub fn register(&mut self, seq: SeqId, published: bool) -> Result<(), OutOfOrder> {
        if self.last.is_some_and(|last| seq <= last) {
            return Err(OutOfOrder {
                seq: seq.get(),
                after: self.last.map(SeqId::get),
            });
        }
        self.last = Some(seq);
        self.inflight.push_back((seq, !published));
        self.advance();
        Ok(())
    }

    /// Acknowledges `seq`. Returns whether the position moved. Unknown or
    /// repeated acknowledgements are ignored.
    pub fn ack(&mut self, seq: SeqId) -> bool {
        let before = self.position;
        if let Ok(i) = self.inflight.binary_search_by_key(&seq, |(s, _)| *s) {
            self.inflight[i].1 = true;
        }
        self.advance();
        self.position != before
    }

    /// Forgets everything in flight, so reading restarts after the
    /// position: the unacknowledged records are published again, never
    /// skipped.
    pub fn rewind(&mut self) {
        self.inflight.clear();
        self.last = self.position;
    }

    fn advance(&mut self) {
        while let Some(&(seq, true)) = self.inflight.front() {
            self.position = Some(seq);
            self.inflight.pop_front();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kyubi_core::testing::sample_log;

    fn s(n: u64) -> SeqId {
        SeqId::new(n).unwrap()
    }

    #[test]
    fn round_trips() {
        let log = sample_log();
        for acked in [None, Some(s(1)), Some(s(u64::MAX))] {
            let p = KokonoePosition::new(&log, acked);
            assert_eq!(KokonoePosition::from_bytes(&p.to_bytes(), &log), Ok(p));
        }
    }

    #[test]
    fn resume_is_after_the_position() {
        let log = sample_log();
        assert_eq!(KokonoePosition::new(&log, None).resume_from(), SeqId::FIRST);
        assert_eq!(KokonoePosition::new(&log, Some(s(7))).resume_from(), s(8));
    }

    #[test]
    fn out_of_order_registration_is_refused() {
        let mut t = AckTracker::new(Some(s(5)));
        assert!(t.register(s(5), true).is_err());
        t.register(s(6), true).unwrap();
        assert!(t.register(s(6), true).is_err());
    }

    #[test]
    fn rewind_rereads_after_the_position() {
        let mut t = AckTracker::new(None);
        t.register(s(1), true).unwrap();
        t.register(s(2), true).unwrap();
        t.ack(s(1));
        t.rewind();
        assert_eq!(t.position(), Some(s(1)));
        assert_eq!(t.next_to_read(), s(2));
        assert_eq!(t.unacked(), 0);
    }
}
