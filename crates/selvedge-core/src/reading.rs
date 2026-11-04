//! Raw readings as received from a source.

use crate::channel::SourceChannel;
use crate::encoding::{Decoder, Encoder};
use crate::error::{DecodeError, ValueError};
use crate::log::RecordRef;
use crate::record::ActorId;
use crate::time::{MonoNs, RunId, TimestampMs};

/// The value exactly as the source sent it, in the channel's
/// [`PayloadEncoding`](crate::PayloadEncoding). Never modified once received.
///
/// Where the protocol's own form is not one of our encodings, the value is
/// re-encoded losslessly: type and every bit survive, only the byte layout
/// may differ (ADR 0002, amendment 3).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct Payload(Vec<u8>);

impl Payload {
    /// Returns the bytes.
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }

    /// Returns the owned bytes.
    pub fn into_vec(self) -> Vec<u8> {
        self.0
    }
}

impl From<Vec<u8>> for Payload {
    fn from(bytes: Vec<u8>) -> Self {
        Self(bytes)
    }
}

/// The identity a sender gave a reading, used to recognise re-sends.
///
/// 1 to 64 printable ASCII characters (`!` to `~`), unique within one
/// edge's raw log; uniqueness is the sender's responsibility. UUIDs (36
/// characters) fit; the front door's `message_id` is one (ADR 0005).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SourceMessageId(String);

impl SourceMessageId {
    /// The longest accepted id, in bytes.
    pub const MAX_LEN: usize = 64;

    /// Creates an id. Fails unless `value` is 1 to 64 printable ASCII characters.
    pub fn new(value: impl Into<String>) -> Result<Self, ValueError> {
        let value = value.into();
        let valid = (1..=Self::MAX_LEN).contains(&value.len())
            && value.bytes().all(|b| b.is_ascii_graphic());
        if valid {
            Ok(Self(value))
        } else {
            Err(ValueError::InvalidSourceMessageId { value })
        }
    }

    /// Returns the id as a string slice.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for SourceMessageId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// How usable the source said a value is. Codes are part of the hash
/// encoding and are never renumbered or reused, like `TombstoneReason`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u8)]
pub enum QualityClass {
    /// The source vouches for the value.
    Good = 1,
    /// The source has doubts about the value.
    Uncertain = 2,
    /// The source says the value is not usable.
    Bad = 3,
}

impl QualityClass {
    /// Returns the stable code used in hash encodings.
    pub const fn code(self) -> u8 {
        self as u8
    }

    /// Returns the variant with this code, if any.
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            1 => Some(Self::Good),
            2 => Some(Self::Uncertain),
            3 => Some(Self::Bad),
            _ => None,
        }
    }

    /// The class of an OPC UA `StatusCode`, from its two severity bits:
    /// `00` Good, `01` Uncertain, `10` Bad (`11` is reserved; treated as Bad).
    pub const fn from_opc_ua_status(status: u32) -> Self {
        match status >> 30 {
            0 => Self::Good,
            1 => Self::Uncertain,
            _ => Self::Bad,
        }
    }
}

/// What the source reported about a value's quality.
///
/// `native` keeps the source's own code, unchanged, for traceability. Its
/// meaning depends on the channel's protocol, which the reading records: an
/// OPC UA `StatusCode` for OPC UA, a Modbus exception code for Modbus, the
/// optional `status` of a front-door message. A reading whose source said
/// nothing has no `SourceQuality` at all, which is distinct from every value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SourceQuality {
    /// The class the native code maps to.
    pub class: QualityClass,
    /// The source's own code, if it gave one.
    pub native: Option<u32>,
}

text_id!(
    /// Why an operator pushed a late reading in, for auditors.
    LateReason,
    "late reason"
);

/// Marks a reading that reached the log after its time, and says how.
///
/// Such a reading is stored as new, but it may duplicate a reading stored
/// earlier.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum LateDelivery {
    /// An operator pushed it in from a sidecar's dead-letter table, outside
    /// the front door's dedup window (ADR 0005).
    Operator {
        /// Who pushed it in.
        operator: ActorId,
        /// Why.
        reason: LateReason,
    },
    /// The connector recovered it from the source's history, to fill the
    /// gap `gap` (ADR 0015). `t_origin` is the source timestamp.
    Backfill {
        /// The `DataGap` record this value was recovered for.
        gap: RecordRef,
    },
}

/// One reading as handed over by a source, before anything else touches it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RawReading {
    /// Channel the reading came from.
    pub channel: SourceChannel,
    /// Bytes exactly as received.
    pub payload: Payload,
    /// Process run in which the reading was received; qualifies `t_mono`.
    pub run: RunId,
    /// When Selvedge received the reading.
    pub t_wall: TimestampMs,
    /// Monotonic receive time. Only comparable with readings of the same `run`.
    pub t_mono: MonoNs,
    /// Timestamp reported by the device, if any. Advisory only: device clocks may be wrong.
    pub t_origin: Option<TimestampMs>,
    /// The identity the sender gave this reading, if any, for recognising re-sends.
    pub source_id: Option<SourceMessageId>,
    /// The quality the source reported, if any.
    pub source_quality: Option<SourceQuality>,
    /// Set only on a reading pushed in late by an operator; see [`LateDelivery`].
    pub late: Option<LateDelivery>,
}

impl RawReading {
    pub(crate) fn encode(&self, enc: &mut Encoder) {
        self.channel.encode(enc);
        enc.bytes(self.payload.as_bytes())
            .u64(self.run.get())
            .i64(self.t_wall.get())
            .u64(self.t_mono.get())
            .opt_i64(self.t_origin.map(TimestampMs::get));
        match &self.source_id {
            None => enc.option_tag(false),
            Some(id) => enc.option_tag(true).text(id.as_str()),
        };
        match &self.source_quality {
            None => enc.option_tag(false),
            Some(q) => {
                enc.option_tag(true).u8(q.class.code());
                match q.native {
                    None => enc.option_tag(false),
                    Some(code) => enc.option_tag(true).u32(code),
                }
            }
        };
        match &self.late {
            None => enc.option_tag(false),
            Some(LateDelivery::Operator { operator, reason }) => enc
                .option_tag(true)
                .text(operator.as_str())
                .text(reason.as_str()),
            Some(LateDelivery::Backfill { gap }) => {
                enc.u8(2);
                gap.encode(enc);
                enc
            }
        };
    }

    pub(crate) fn decode(dec: &mut Decoder<'_>) -> Result<Self, DecodeError> {
        Ok(Self {
            channel: SourceChannel::decode(dec)?,
            payload: Payload::from(dec.bytes()?.to_vec()),
            run: RunId::new(dec.u64()?),
            t_wall: TimestampMs::new(dec.i64()?),
            t_mono: MonoNs::new(dec.u64()?),
            t_origin: dec.opt_i64()?.map(TimestampMs::new),
            source_id: if dec.option_tag()? {
                Some(SourceMessageId::new(dec.text()?)?)
            } else {
                None
            },
            source_quality: if dec.option_tag()? {
                Some(SourceQuality {
                    class: dec.code("quality class", QualityClass::from_code)?,
                    native: if dec.option_tag()? {
                        Some(dec.u32()?)
                    } else {
                        None
                    },
                })
            } else {
                None
            },
            late: match dec.option_tag_or_two()? {
                0 => None,
                1 => Some(LateDelivery::Operator {
                    operator: ActorId::new(dec.text()?)?,
                    reason: LateReason::new(dec.text()?)?,
                }),
                _ => Some(LateDelivery::Backfill {
                    gap: RecordRef::decode(dec)?,
                }),
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_message_id_accepts_uuids_and_printable_ascii() {
        assert!(SourceMessageId::new("018f6b2e-7c4a-7d1e-9a3b-5f2c1e0d4b6a").is_ok());
        assert!(SourceMessageId::new("17:42").is_ok());
        assert!(SourceMessageId::new("x".repeat(64)).is_ok());
    }

    #[test]
    fn source_message_id_rejects_bad_format() {
        for bad in ["", "has space", "tab\t", "naïve", "new\nline"] {
            assert!(SourceMessageId::new(bad).is_err(), "{bad:?} was accepted");
        }
        assert!(SourceMessageId::new("x".repeat(65)).is_err());
    }

    #[test]
    fn late_reason_rejects_empty() {
        assert!(LateReason::new("").is_err());
        assert!(LateReason::new("backfill after outage").is_ok());
    }

    #[test]
    fn quality_codes_are_fixed() {
        assert_eq!(
            [
                QualityClass::Good,
                QualityClass::Uncertain,
                QualityClass::Bad
            ]
            .map(QualityClass::code),
            [1, 2, 3]
        );
        for code in 0..=u8::MAX {
            if let Some(c) = QualityClass::from_code(code) {
                assert_eq!(c.code(), code);
            }
        }
        assert_eq!(QualityClass::from_code(0), None);
        assert_eq!(QualityClass::from_code(4), None);
    }

    #[test]
    fn opc_ua_status_codes_map_by_severity_bits() {
        assert_eq!(
            QualityClass::from_opc_ua_status(0x0000_0000),
            QualityClass::Good
        );
        assert_eq!(
            QualityClass::from_opc_ua_status(0x4000_0000),
            QualityClass::Uncertain
        );
        assert_eq!(
            QualityClass::from_opc_ua_status(0x8034_0000),
            QualityClass::Bad
        );
        assert_eq!(
            QualityClass::from_opc_ua_status(0xC000_0000),
            QualityClass::Bad
        );
    }
}
