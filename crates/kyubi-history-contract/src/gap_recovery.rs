//! Gap recovery: the record that closes a gap after a backfill attempt (ADR 0015).

use std::num::NonZeroU64;

use kyubi_core::Payload;
use kyubi_core::RecordRef;
use kyubi_core::TimestampMs;
use kyubi_core::{ChannelId, PayloadEncoding};
use kyubi_core::{DecodeError, ValueError};
use kyubi_core::{Decoder, Encoder};

/// Why a gap cannot be recovered. Codes are part of the hash encoding and
/// are never renumbered or reused (ADR 0002, amendment 6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum NotRecoverableReason {
    /// The channel has no history on the server.
    NoHistory = 1,
    /// The gap is older than `backfill.max_age`; the server was not asked.
    TooOld = 2,
    /// The cause is `EncodeFailure`: reading the value again gives the same unencodable value.
    Unencodable = 3,
}

impl NotRecoverableReason {
    /// Returns the stable code used in hash encodings.
    pub const fn code(self) -> u8 {
        self as u8
    }

    /// `None` for a code no variant uses.
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            1 => Some(Self::NoHistory),
            2 => Some(Self::TooOld),
            3 => Some(Self::Unencodable),
            _ => None,
        }
    }
}

/// Why a recovery answered only part of the span. Codes are part of the hash
/// encoding and are never renumbered or reused (ADR 0002, amendment 6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum PartialReason {
    /// The server cut the answer short (`GoodMoreData` with no way on).
    CutShort = 1,
    /// The server answered part of the span with a Bad result.
    BadResult = 2,
    /// A request failed after some values had arrived.
    Failed = 3,
}

impl PartialReason {
    /// Returns the stable code used in hash encodings.
    pub const fn code(self) -> u8 {
        self as u8
    }

    /// `None` for a code no variant uses.
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            1 => Some(Self::CutShort),
            2 => Some(Self::BadResult),
            3 => Some(Self::Failed),
            _ => None,
        }
    }
}

/// How a gap's recovery ended. Codes are part of the hash encoding and are
/// never renumbered or reused (ADR 0002, amendment 6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RecoveryOutcome {
    /// The whole span was answered, with no Bad result and nothing cut short. Code 1.
    Full,
    /// Some values came back, the rest did not. Code 2.
    Partial(PartialReason),
    /// Nothing can be recovered. Code 3.
    NotRecoverable(NotRecoverableReason),
}

impl RecoveryOutcome {
    pub(crate) fn encode(&self, enc: &mut Encoder) {
        match self {
            Self::Full => enc.u8(1),
            Self::Partial(reason) => enc.u8(2).u8(reason.code()),
            Self::NotRecoverable(reason) => enc.u8(3).u8(reason.code()),
        };
    }

    pub(crate) fn decode(dec: &mut Decoder<'_>) -> Result<Self, DecodeError> {
        Ok(
            match dec.code("recovery outcome", |c| (1..=3).contains(&c).then_some(c))? {
                1 => Self::Full,
                2 => Self::Partial(dec.code("partial reason", PartialReason::from_code)?),
                _ => Self::NotRecoverable(
                    dec.code("not-recoverable reason", NotRecoverableReason::from_code)?,
                ),
            },
        )
    }
}

/// The values a recovery sealed: how many, and the span of their source timestamps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RecoveredValues {
    /// How many values were sealed (at least 1).
    pub count: NonZeroU64,
    /// Earliest source timestamp among them.
    pub first_origin: TimestampMs,
    /// Latest source timestamp among them.
    pub last_origin: TimestampMs,
}

/// The first conflict a recovery saw: a history value that differs from a
/// value already stored (or sealed earlier in the same recovery) for the
/// same source time, within the dedupe skew (ADR 0015, decision 3).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ConflictExample {
    /// The channel of both values.
    pub channel: ChannelId,
    /// The recovered value's encoding. The stored value's own record holds
    /// its encoding; the two differ only if the channel's encoding changed.
    pub encoding: PayloadEncoding,
    /// Source time of the value already there.
    pub stored_origin: TimestampMs,
    /// The value already there.
    pub stored: Payload,
    /// Source time of the history value.
    pub recovered_origin: TimestampMs,
    /// The history value; it was sealed too, never dropped.
    pub recovered: Payload,
}

/// How many conflicts a recovery saw, and the first one.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Conflicts {
    /// Conflicts seen (at least 1).
    pub count: NonZeroU64,
    /// The first of them; later ones are counted only.
    pub first: ConflictExample,
}

/// What dedupe saw during one recovery (ADR 0002, amendment 8).
///
/// Limited to that recovery: only values this recovery read are compared,
/// against what was stored or sealed when it read them, and only the first
/// conflict is kept in full.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct DedupeSummary {
    /// History values skipped as duplicates of a stored value with the same
    /// payload but a source time up to `dedupe_skew_ms` away (exact matches
    /// are not counted here).
    pub skew_duplicates: u64,
    /// `None` when no conflict was seen; decoding refuses a zero count.
    pub conflicts: Option<Conflicts>,
}

impl DedupeSummary {
    /// Counts one conflict, keeping `example` if it is the first.
    pub fn note_conflict(&mut self, example: impl FnOnce() -> ConflictExample) {
        self.conflicts = Some(match self.conflicts.take() {
            None => Conflicts {
                count: NonZeroU64::MIN,
                first: example(),
            },
            Some(c) => Conflicts {
                count: c.count.saturating_add(1),
                first: c.first,
            },
        });
    }

    /// Conflicts seen (0 if none).
    pub fn conflict_count(&self) -> u64 {
        self.conflicts.as_ref().map_or(0, |c| c.count.get())
    }

    fn encode(&self, enc: &mut Encoder) {
        enc.u64(self.skew_duplicates);
        match &self.conflicts {
            None => enc.option_tag(false),
            Some(c) => enc
                .option_tag(true)
                .u64(c.count.get())
                .hash(c.first.channel.as_hash())
                .u8(c.first.encoding.code())
                .i64(c.first.stored_origin.get())
                .bytes(c.first.stored.as_bytes())
                .i64(c.first.recovered_origin.get())
                .bytes(c.first.recovered.as_bytes()),
        };
    }

    fn decode(dec: &mut Decoder<'_>) -> Result<Self, DecodeError> {
        let skew_duplicates = dec.u64()?;
        let conflicts = if dec.option_tag()? {
            Some(Conflicts {
                count: NonZeroU64::new(dec.u64()?).ok_or(ValueError::ZeroConflictCount)?,
                first: ConflictExample {
                    channel: ChannelId::from_hash(dec.hash()?),
                    encoding: dec.code("payload encoding", PayloadEncoding::from_code)?,
                    stored_origin: TimestampMs::new(dec.i64()?),
                    stored: Payload::from(dec.bytes()?.to_vec()),
                    recovered_origin: TimestampMs::new(dec.i64()?),
                    recovered: Payload::from(dec.bytes()?.to_vec()),
                },
            })
        } else {
            None
        };
        Ok(Self {
            skew_duplicates,
            conflicts,
        })
    }
}

/// Closes the gap `gap`: what a backfill recovered for it and how it ended (ADR 0015).
///
/// Sealed in `<edge>/raw`, after the recovered values (store first). The
/// gap itself stays unchanged; a gap with no such record is still pending.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct GapRecovery {
    /// The `DataGap` record this closes.
    pub gap: RecordRef,
    /// `None` when the recovery sealed no value.
    pub recovered: Option<RecoveredValues>,
    /// How the recovery ended; the gap is closed whatever it says, even `Partial`.
    pub outcome: RecoveryOutcome,
    /// What dedupe saw. `None` on records sealed before amendment 8 (record
    /// type 6); a recovery that read history records it, as type 8.
    pub dedupe: Option<DedupeSummary>,
}

impl GapRecovery {
    /// Encodes the body; the dedupe summary, if any, follows the type-6 body
    /// (type 8, ADR 0002 amendment 8).
    pub(crate) fn encode(&self, enc: &mut Encoder) {
        self.gap.encode(enc);
        match &self.recovered {
            None => enc.option_tag(false),
            Some(v) => enc
                .option_tag(true)
                .u64(v.count.get())
                .i64(v.first_origin.get())
                .i64(v.last_origin.get()),
        };
        self.outcome.encode(enc);
        if let Some(dedupe) = &self.dedupe {
            dedupe.encode(enc);
        }
    }

    /// Decodes a type-6 body, or a type-8 one if `with_dedupe`.
    pub(crate) fn decode(dec: &mut Decoder<'_>, with_dedupe: bool) -> Result<Self, DecodeError> {
        let gap = RecordRef::decode(dec)?;
        let recovered = if dec.option_tag()? {
            Some(RecoveredValues {
                count: NonZeroU64::new(dec.u64()?).ok_or(ValueError::ZeroRecoveredCount)?,
                first_origin: TimestampMs::new(dec.i64()?),
                last_origin: TimestampMs::new(dec.i64()?),
            })
        } else {
            None
        };
        let outcome = RecoveryOutcome::decode(dec)?;
        let dedupe = if with_dedupe {
            Some(DedupeSummary::decode(dec)?)
        } else {
            None
        };
        Ok(Self {
            gap,
            recovered,
            outcome,
            dedupe,
        })
    }
}

impl kyubi_core::RecordKind for GapRecovery {
    const NAMES: &'static [&'static str] = &["GapRecovery", "GapRecoveryDedupe"];
    fn name(&self) -> &'static str {
        Self::NAMES[usize::from(self.dedupe.is_some())]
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

    #[test]
    fn codes_are_fixed() {
        assert_eq!(
            [
                NotRecoverableReason::NoHistory,
                NotRecoverableReason::TooOld,
                NotRecoverableReason::Unencodable,
            ]
            .map(NotRecoverableReason::code),
            [1, 2, 3]
        );
        assert_eq!(
            [
                PartialReason::CutShort,
                PartialReason::BadResult,
                PartialReason::Failed,
            ]
            .map(PartialReason::code),
            [1, 2, 3]
        );
    }

    #[test]
    fn from_code_inverts_code() {
        for code in 0..=u8::MAX {
            if let Some(v) = NotRecoverableReason::from_code(code) {
                assert_eq!(v.code(), code);
            }
            if let Some(v) = PartialReason::from_code(code) {
                assert_eq!(v.code(), code);
            }
        }
        assert_eq!(NotRecoverableReason::from_code(0), None);
        assert_eq!(NotRecoverableReason::from_code(4), None);
        assert_eq!(PartialReason::from_code(0), None);
        assert_eq!(PartialReason::from_code(4), None);
    }
}
