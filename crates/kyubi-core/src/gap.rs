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
}

/// Values counted as lost in a gap: always in a [`GapCause::DiskLow`] gap, and in an
/// [`GapCause::Overflow`] gap that counted what it dropped.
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
    /// The counted loss, if counted: a `DiskLow` gap always has one; another cause with one is
    /// sealed as `DataGapCounted` (ADR 0002 amendment 16), without one as before.
    pub lost: Option<Lost>,
}

impl DataGap {
    /// Whether this gap is sealed as `DataGapCounted`: a count on a cause whose `DataGap`
    /// body has none. A `DiskLow` gap keeps its count in the `DataGap` body.
    pub(crate) fn counted(&self) -> bool {
        self.lost.is_some() && self.cause != GapCause::DiskLow
    }

    /// Why a sealed path refuses this gap, if it does: a `DiskLow` gap without its count would
    /// seal a loss of nothing.
    fn refusal(&self) -> Option<&'static str> {
        (self.cause == GapCause::DiskLow && self.lost.is_none())
            .then_some("a DiskLow gap carries its count")
    }

    /// Total so sizing never panics; every sealed path refuses a gap [`Self::refusal`] names
    /// first ([`crate::Record::check`]), so its zero placeholder count is never sealed.
    pub(crate) fn encode(&self, enc: &mut Encoder) {
        enc.hash(self.channel.as_hash())
            .u8(self.cause.code())
            .i64(self.last_seen.get())
            .i64(self.detected_at.get());
        if self.cause == GapCause::DiskLow || self.counted() {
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

    /// Decodes a `DataGap` body (a count only for `DiskLow`), or a `DataGapCounted` one if
    /// `counted` (a count for any other cause).
    pub(crate) fn decode(dec: &mut Decoder<'_>, counted: bool) -> Result<Self, DecodeError> {
        let mut gap = Self {
            channel: ChannelId::from_hash(dec.hash()?),
            cause: dec.code("gap cause", GapCause::from_code)?,
            last_seen: TimestampMs::new(dec.i64()?),
            detected_at: TimestampMs::new(dec.i64()?),
            lost: None,
        };
        if counted && gap.cause == GapCause::DiskLow {
            // Sealed only as a DataGap: one value, one encoding.
            return Err(DecodeError::UnknownCode {
                field: "counted gap cause",
                code: gap.cause.code(),
            });
        }
        if gap.cause == GapCause::DiskLow || counted {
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

impl crate::kinds::RecordKind for DataGap {
    const NAMES: &'static [&'static str] = &["DataGap", "DataGapCounted"];
    fn name(&self) -> &'static str {
        Self::NAMES[usize::from(self.counted())]
    }
    fn check(&self) -> Result<(), String> {
        self.refusal().map_or(Ok(()), |reason| Err(reason.into()))
    }
    fn encode_body(&self, enc: &mut Encoder) {
        self.encode(enc);
    }
    fn decode_body(name: &str, _: u32, dec: &mut Decoder<'_>) -> Result<Self, DecodeError> {
        Self::decode(dec, name == Self::NAMES[1])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Record, RecordType};

    fn gap(cause: GapCause, lost: Option<Lost>) -> Record {
        let at = TimestampMs::new;
        Record::DataGap(DataGap {
            channel: ChannelId::from_hash(crate::Hash32::from_bytes([1; 32])),
            cause,
            last_seen: at(1),
            detected_at: at(9),
            lost,
        })
    }

    #[test]
    fn a_counted_gap_of_any_cause_keeps_its_count_and_an_uncounted_one_its_old_bytes() {
        let lost = Lost {
            values: 7,
            first: TimestampMs::new(2),
            last: TimestampMs::new(8),
        };
        let cases = [
            (GapCause::Overflow, Some(lost), RecordType::DataGapCounted),
            (GapCause::Overflow, None, RecordType::DataGap),
            (GapCause::DiskLow, Some(lost), RecordType::DataGap),
        ];
        for (cause, lost, kind) in cases {
            let record = gap(cause, lost);
            assert_eq!(record.kind(), kind, "{record:?}");
            assert_eq!(Record::from_bytes(&record.to_bytes()).unwrap(), record);
        }
        // A DiskLow body under the counted code has two encodings of one value: refused.
        let mut bytes = gap(GapCause::DiskLow, Some(lost)).to_bytes();
        bytes[0] = RecordType::DataGapCounted.code();
        assert!(Record::from_bytes(&bytes).is_err());
    }
}
