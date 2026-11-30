//! Data gaps: possible loss between neighbouring sealed readings by channel order (ADR 0007).

use crate::channel::ChannelId;
use crate::encoding::{Decoder, Encoder};
use crate::error::DecodeError;
use crate::time::TimestampMs;

/// Why a gap exists. Codes are part of the hash encoding and are never
/// renumbered or reused (ADR 0002, amendment 3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum GapCause {
    /// The connection to the source was lost or could not be made.
    Disconnected = 1,
    /// Connected, but nothing arrived when something should have.
    Silence = 2,
    /// Values were discarded, by a bounded queue of ours or by the source's own.
    Overflow = 3,
    /// Kyubi itself was not running, or not reading this channel.
    Downtime = 4,
    /// A value arrived but could not be re-encoded for storage, so it is not
    /// in the log (ADR 0008). Raised together with a warning alarm.
    EncodeFailure = 5,
    /// Intentional pause while replacing or disabling this source worker.
    Reconfiguration = 6,
    /// Intake paused: the log's disk was below its reserve; [`Lost`] counts (hole 57).
    DiskLow = 7,
}

impl GapCause {
    /// Returns the stable code used in hash encodings.
    pub const fn code(self) -> u8 {
        self as u8
    }

    /// Whether history on the source can fill a gap of this cause (ADR 0015).
    ///
    /// `EncodeFailure` cannot: reading the same value again gives the same unencodable value.
    pub const fn is_recoverable(self) -> bool {
        !matches!(self, Self::EncodeFailure)
    }

    /// Returns the variant with this code, if any.
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            1 => Some(Self::Disconnected),
            2 => Some(Self::Silence),
            3 => Some(Self::Overflow),
            4 => Some(Self::Downtime),
            5 => Some(Self::EncodeFailure),
            6 => Some(Self::Reconfiguration),
            7 => Some(Self::DiskLow),
            _ => None,
        }
    }

    /// Published name and screen word, from the gap-cause table in `config/kinds.toml`.
    pub fn names(self) -> (&'static str, &'static str) {
        let row = crate::kinds::GAP_CAUSES.iter().find(|r| r.0 == self.code());
        row.map_or(("", ""), |r| (r.1, r.2))
    }
}

/// Values counted as lost in a [`GapCause::DiskLow`] gap.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Lost {
    /// How many values arrived and were not stored.
    pub values: u64,
    /// Receive time of the first value not stored.
    pub first: TimestampMs,
    /// Receive time of the last value not stored.
    pub last: TimestampMs,
}

/// Possible loss between the last sealed reading and the next sealed reading
/// of `channel`, by log order, not by time. Existing readings remain valid.
///
/// The neighbouring records are resolved from the channel's sealed order; their
/// references are not stored here. Until a next reading exists the gap is open.
/// `last_seen` and `detected_at` retain their clock metadata; they do not bound
/// possible loss. A source hands this over as [`SourceEvent::Gap`](crate::SourceEvent),
/// stored as [`Record::DataGap`](crate::Record), with the existing encoding unchanged.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DataGap {
    /// Channel whose ordered reading sequence may have missing values.
    pub channel: ChannelId,
    /// Why values may be missing.
    pub cause: GapCause,
    /// Receive time of the channel's last reading before the gap. If none
    /// was received in this run, when the source started waiting for it.
    pub last_seen: TimestampMs,
    /// Wall time at which the gap was detected.
    pub detected_at: TimestampMs,
    /// The counted loss of a [`GapCause::DiskLow`] gap; other gaps encode as before.
    pub lost: Option<Lost>,
}

impl DataGap {
    pub(crate) fn encode(&self, enc: &mut Encoder) {
        // A count belongs to a DiskLow gap and to no other: a DiskLow gap without it would seal
        // a loss of nothing, and a count on another cause would vanish from the log.
        debug_assert_eq!(
            self.cause == GapCause::DiskLow,
            self.lost.is_some(),
            "a gap carries a count exactly when it is a DiskLow gap: {self:?}"
        );
        enc.hash(self.channel.as_hash())
            .u8(self.cause.code())
            .i64(self.last_seen.get())
            .i64(self.detected_at.get());
        if self.cause == GapCause::DiskLow {
            let (first, last) = (self.last_seen, self.detected_at);
            let lost = self.lost.unwrap_or(Lost {
                values: 0,
                first,
                last,
            });
            enc.u64(lost.values)
                .i64(lost.first.get())
                .i64(lost.last.get());
        }
    }

    pub(crate) fn decode(dec: &mut Decoder<'_>) -> Result<Self, DecodeError> {
        let mut gap = Self {
            channel: ChannelId::from_hash(dec.hash()?),
            cause: dec.code("gap cause", GapCause::from_code)?,
            last_seen: TimestampMs::new(dec.i64()?),
            detected_at: TimestampMs::new(dec.i64()?),
            lost: None,
        };
        if gap.cause == GapCause::DiskLow {
            let (values, first, last) = (dec.u64()?, dec.i64()?, dec.i64()?);
            let (first, last) = (TimestampMs::new(first), TimestampMs::new(last));
            gap.lost = Some(Lost {
                values,
                first,
                last,
            });
        }
        Ok(gap)
    }
}

crate::record_kind!(DataGap, "DataGap");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_fixed() {
        assert_eq!(
            [
                GapCause::Disconnected,
                GapCause::Silence,
                GapCause::Overflow,
                GapCause::Downtime,
                GapCause::EncodeFailure,
                GapCause::Reconfiguration,
                GapCause::DiskLow,
            ]
            .map(GapCause::code),
            [1, 2, 3, 4, 5, 6, 7]
        );
    }

    #[test]
    fn from_code_inverts_code() {
        for code in 0..=u8::MAX {
            if let Some(c) = GapCause::from_code(code) {
                assert_eq!(c.code(), code);
            }
        }
        assert_eq!((1..=7).filter_map(GapCause::from_code).count(), 7);
        assert_eq!(GapCause::from_code(0), None);
        assert_eq!(GapCause::from_code(8), None);
    }

    #[test]
    fn only_encode_failure_is_not_recoverable() {
        for code in 1..=7 {
            let cause = GapCause::from_code(code).unwrap();
            assert_eq!(cause.is_recoverable(), cause != GapCause::EncodeFailure);
        }
    }
}
