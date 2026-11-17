//! Sequence ids, hashes and row limits.

use std::fmt;
use std::num::NonZeroU64;
use std::str::FromStr;

use crate::error::ValueError;

/// Position of an envelope in the log. Starts at 1 and increases by exactly 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SeqId(NonZeroU64);

impl SeqId {
    /// The id of the first envelope in a log.
    pub const FIRST: SeqId = SeqId(NonZeroU64::MIN);

    /// Creates an id. Fails for 0.
    ///
    /// # Errors
    /// The sequence is zero.
    pub fn new(value: u64) -> Result<Self, ValueError> {
        NonZeroU64::new(value)
            .map(Self)
            .ok_or(ValueError::ZeroSeqId)
    }

    /// Returns the id as a number.
    pub fn get(self) -> u64 {
        self.0.get()
    }

    /// Returns the following id. Fails if it would overflow.
    ///
    /// # Errors
    /// The sequence space is exhausted.
    pub fn next(self) -> Result<Self, ValueError> {
        self.0
            .checked_add(1)
            .map(Self)
            .ok_or(ValueError::SeqOverflow)
    }
}

impl fmt::Display for SeqId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// A SHA-256 digest. Displays and parses as 64 lowercase hex digits.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Hash32([u8; 32]);

impl Hash32 {
    /// Wraps raw digest bytes.
    pub const fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    /// Returns the raw digest bytes.
    pub const fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

impl fmt::Display for Hash32 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|b| write!(f, "{b:02x}"))
    }
}

impl fmt::Debug for Hash32 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Hash32({self})")
    }
}

impl FromStr for Hash32 {
    type Err = ValueError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let digits = s.as_bytes();
        // from_str_radix alone would accept a leading '+', so check digits first.
        if digits.len() != 64 || !digits.iter().all(u8::is_ascii_hexdigit) {
            return Err(ValueError::InvalidHashHex);
        }
        let mut bytes = [0u8; 32];
        let (pairs, _) = digits.as_chunks::<2>();
        for (byte, pair) in bytes.iter_mut().zip(pairs) {
            let pair = std::str::from_utf8(pair).map_err(|_| ValueError::InvalidHashHex)?;
            *byte = u8::from_str_radix(pair, 16).map_err(|_| ValueError::InvalidHashHex)?;
        }
        Ok(Self(bytes))
    }
}

/// Maximum number of rows a reader may request at once, between 1 and [`Limit::MAX`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Limit(u32);

impl Limit {
    /// The largest accepted limit.
    pub const MAX: u32 = 10_000;

    /// Creates a limit. Fails outside `1..=Limit::MAX`.
    ///
    /// # Errors
    /// The value is outside `1..=Limit::MAX`.
    pub fn new(value: u32) -> Result<Self, ValueError> {
        if (1..=Self::MAX).contains(&value) {
            Ok(Self(value))
        } else {
            Err(ValueError::LimitOutOfRange {
                value,
                max: Self::MAX,
            })
        }
    }

    /// Returns the limit as a number.
    pub fn get(self) -> u32 {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seq_id_rejects_zero() {
        assert_eq!(SeqId::new(0), Err(ValueError::ZeroSeqId));
    }

    #[test]
    fn seq_id_starts_at_one() {
        assert_eq!(SeqId::FIRST.get(), 1);
        assert_eq!(SeqId::new(1), Ok(SeqId::FIRST));
    }

    #[test]
    fn seq_id_next_increments() {
        assert_eq!(SeqId::FIRST.next().unwrap().get(), 2);
    }

    #[test]
    fn seq_id_next_overflow_is_an_error() {
        let last = SeqId::new(u64::MAX).unwrap();
        assert_eq!(last.next(), Err(ValueError::SeqOverflow));
    }

    #[test]
    fn limit_rejects_zero_and_above_max() {
        assert!(Limit::new(0).is_err());
        assert!(Limit::new(Limit::MAX + 1).is_err());
        assert_eq!(Limit::new(1).unwrap().get(), 1);
        assert_eq!(Limit::new(Limit::MAX).unwrap().get(), Limit::MAX);
    }

    #[test]
    fn hash_displays_as_lowercase_hex() {
        assert_eq!(Hash32::from_bytes([0xab; 32]).to_string(), "ab".repeat(32));
    }

    #[test]
    fn hash_hex_round_trips() {
        let mut bytes = [0u8; 32];
        for (i, b) in bytes.iter_mut().enumerate() {
            *b = (i as u8).wrapping_mul(37);
        }
        let hash = Hash32::from_bytes(bytes);
        assert_eq!(hash.to_string().parse::<Hash32>(), Ok(hash));
    }

    #[test]
    fn hash_hex_rejects_bad_input() {
        assert!("".parse::<Hash32>().is_err());
        assert!("0".repeat(63).parse::<Hash32>().is_err());
        assert!("0".repeat(65).parse::<Hash32>().is_err());
        assert!("g".repeat(64).parse::<Hash32>().is_err());
        assert!(format!("+{}", "0".repeat(63)).parse::<Hash32>().is_err());
    }
}
