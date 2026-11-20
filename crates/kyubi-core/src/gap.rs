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
            _ => None,
        }
    }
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
}

impl DataGap {
    pub(crate) fn encode(&self, enc: &mut Encoder) {
        enc.hash(self.channel.as_hash())
            .u8(self.cause.code())
            .i64(self.last_seen.get())
            .i64(self.detected_at.get());
    }

    pub(crate) fn decode(dec: &mut Decoder<'_>) -> Result<Self, DecodeError> {
        Ok(Self {
            channel: ChannelId::from_hash(dec.hash()?),
            cause: dec.code("gap cause", GapCause::from_code)?,
            last_seen: TimestampMs::new(dec.i64()?),
            detected_at: TimestampMs::new(dec.i64()?),
        })
    }
}

crate::kinds::record_kind!(DataGap, "DataGap");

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
            ]
            .map(GapCause::code),
            [1, 2, 3, 4, 5, 6]
        );
    }

    #[test]
    fn from_code_inverts_code() {
        for code in 0..=u8::MAX {
            if let Some(c) = GapCause::from_code(code) {
                assert_eq!(c.code(), code);
            }
        }
        assert_eq!((1..=6).filter_map(GapCause::from_code).count(), 6);
        assert_eq!(GapCause::from_code(0), None);
        assert_eq!(GapCause::from_code(7), None);
    }

    #[test]
    fn only_encode_failure_is_not_recoverable() {
        for code in 1..=5 {
            let cause = GapCause::from_code(code).unwrap();
            assert_eq!(cause.is_recoverable(), cause != GapCause::EncodeFailure);
        }
    }
}
