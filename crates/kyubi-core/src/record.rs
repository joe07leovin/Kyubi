//! Log records: what an envelope carries.

use crate::encoding::{Decoder, Encoder};
use crate::error::DecodeError;
use crate::gap::DataGap;
use crate::log::RecordRef;
use crate::reading::RawReading;

text_id!(
    /// Name of a check, e.g. `range`.
    CheckId,
    "check id"
);

text_id!(
    /// Who issued a correction: an operator login or a service name.
    ActorId,
    "actor id"
);

/// Kind of a record, without its data. Codes are part of the hash encoding and are never reused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum RecordType {
    /// A reading as received.
    RawPayload = 1,
    /// A span with no valid data.
    DataGap = 2,
    /// The outcome of a check on an earlier record.
    CheckResult = 3,
    /// A logical invalidation of an earlier record.
    Tombstone = 4,
    /// Source origin/epoch and drained worker lifecycle.
    SourceLifecycle = 12,
    /// Durable source replay boundary, sealed with its batch.
    SourcePosition = 16,
    /// Immutable translation table selected for subsequent readings.
    TranslationTableRevision = 65,
    /// A span with no valid data whose lost values were counted (ADR 0002 amendment 16).
    DataGapCounted = 66,
}

impl RecordType {
    /// Returns the stable code used in hash encodings.
    pub const fn code(self) -> u8 {
        self as u8
    }

    /// Returns the variant with this code, if any.
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            1 => Some(Self::RawPayload),
            2 => Some(Self::DataGap),
            3 => Some(Self::CheckResult),
            4 => Some(Self::Tombstone),
            12 => Some(Self::SourceLifecycle),
            16 => Some(Self::SourcePosition),
            65 => Some(Self::TranslationTableRevision),
            66 => Some(Self::DataGapCounted),

            _ => None,
        }
    }
}

/// Outcome of a check. Codes are part of the hash encoding and are never reused.
///
/// Never renumber these codes once real data exists: every logged
/// `CheckResult` hash depends on them. New outcomes take new codes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum CheckOutcome {
    /// The record passed the check.
    Pass = 1,
    /// The record was flagged by the check.
    Flagged = 2,
}

impl CheckOutcome {
    /// Returns the stable code used in hash encodings.
    pub const fn code(self) -> u8 {
        self as u8
    }

    /// Returns the variant with this code, if any.
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            1 => Some(Self::Pass),
            2 => Some(Self::Flagged),
            _ => None,
        }
    }
}

/// Why a record was tombstoned. Codes are part of the hash encoding and are never reused,
/// including codes of variants that are later retired.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
#[non_exhaustive]
pub enum TombstoneReason {
    /// An operator corrected a bad value by hand.
    OperatorCorrection = 1,
    /// The channel was misconfigured (wrong encoding, address or scaling).
    ConfigError = 2,
    /// The same message was delivered more than once.
    DuplicateDelivery = 3,
    /// The record came from a test or commissioning run, not production.
    TestData = 4,
}

impl TombstoneReason {
    /// Returns the stable code used in hash encodings.
    pub const fn code(self) -> u8 {
        self as u8
    }

    /// Returns the variant with this code, if any.
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            1 => Some(Self::OperatorCorrection),
            2 => Some(Self::ConfigError),
            3 => Some(Self::DuplicateDelivery),
            4 => Some(Self::TestData),
            _ => None,
        }
    }
}

/// The content of one log entry.
///
/// Records are never edited or deleted. [`Record::Tombstone`] and
/// [`Record::DataGap`] mean different things:
/// a tombstone invalidates one specific earlier record that *was* written,
/// while a data gap marks *possible loss* between neighbouring sealed readings
/// of its channel, by order, without invalidating either reading.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Record {
    /// Translation table boundary; subsequent readings use this digest.
    TranslationTableRevision(crate::translation::TranslationTableRevision),
    /// Host-bound replay boundary.
    SourcePosition(crate::source_position::SourcePosition),
    /// A reading exactly as received.
    RawPayload(RawReading),
    /// Possible loss between neighbouring sealed readings of a channel, by order.
    ///
    /// Neighbours are resolved from log order; clock metadata does not bound loss.
    DataGap(DataGap),
    /// The outcome of a check run on the record `subject`.
    ///
    /// Sealed by the cloud into the edge's derived log; `subject` points into
    /// the edge's raw log.
    CheckResult {
        /// Record that was checked.
        subject: RecordRef,
        /// Check that ran.
        check: CheckId,
        /// What the check concluded.
        outcome: CheckOutcome,
    },
    /// Invalidates the earlier record `subject`, which stays in the log unchanged.
    ///
    /// Use this when a record that was written should not be trusted. For a
    /// period with no valid data at all, write a [`Record::DataGap`] instead.
    /// `subject` may point into either of an edge's logs, for example at a
    /// wrong check result in the derived log.
    Tombstone {
        /// Record being invalidated.
        subject: RecordRef,
        /// Why it is invalidated.
        reason: TombstoneReason,
        /// Who invalidated it.
        actor: ActorId,
        /// Free-text explanation for auditors.
        note: String,
    },
    /// Source worker lifecycle, sealed in the raw chain.
    SourceLifecycle(crate::source_lifecycle::SourceLifecycle),
    /// A kind this build does not read: verified, kept and copied unchanged, never dropped.
    Unknown(UnknownRecord),
}

/// A record of a kind this build does not read, kept as its exact sealed bytes.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct UnknownRecord {
    kind: crate::Kind,
    body: Vec<u8>,
}

impl UnknownRecord {
    /// The kind its frame names.
    pub fn kind(&self) -> &crate::Kind {
        &self.kind
    }

    /// The body exactly as sealed.
    pub fn body(&self) -> &[u8] {
        &self.body
    }

    /// Splits off what follows the first `len` bytes of the body.
    pub(crate) fn split_off(&mut self, len: usize) -> Vec<u8> {
        self.body.split_off(len)
    }
}

impl Record {
    /// The kinds the core opens itself, beside readings and gaps: a check and a tombstone.
    pub const NAMES: &'static [&'static str] = &["CheckResult", "Tombstone"];

    /// Bytes this record takes in the canonical encoding (ADR 0002). An
    /// envelope's storage form adds 80 bytes: id, `prev_hash` and hash.
    pub fn encoded_len(&self) -> usize {
        let mut enc = Encoder::default();
        self.encode(&mut enc);
        enc.into_bytes().len()
    }

    /// The record's canonical encoding (kind and body, no envelope).
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut enc = Encoder::default();
        self.encode(&mut enc);
        enc.into_bytes()
    }

    /// A record from its canonical encoding (`to_bytes`).
    /// # Errors
    /// The bytes are not one whole record.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, DecodeError> {
        let mut dec = Decoder::new(bytes);
        let record = Record::decode(&mut dec, 0)?;
        dec.finish()?;
        Ok(record)
    }

    /// Refuses a record no sealed path may carry: its owner's [`crate::RecordKind::check`] for a
    /// built-in kind built directly as its variant (a `DiskLow` gap without its count).
    ///
    /// # Errors
    /// `RefusedByOwner` with the owner's reason.
    pub fn check(&self) -> Result<(), crate::ValueError> {
        match self {
            Self::DataGap(gap) => {
                crate::RecordKind::check(gap).map_err(|reason| crate::ValueError::RefusedByOwner {
                    kind: crate::RecordKind::name(gap).into(),
                    reason,
                })
            }
            _ => Ok(()),
        }
    }

    /// The record for `value`, sealed as its own kind: a built-in kind becomes its variant, any
    /// other kind is kept as its bytes for its owner to open.
    ///
    /// # Errors
    /// Its owner refuses `value`, its kind name is unusable, or its body does not read back.
    pub fn of<T: crate::RecordKind>(value: &T) -> Result<Self, DecodeError> {
        value
            .check()
            .map_err(|reason| crate::ValueError::RefusedByOwner {
                kind: value.name().into(),
                reason,
            })?;
        let mut enc = Encoder::default();
        value.kind()?.encode(&mut enc);
        value.encode_body(&mut enc);
        let bytes = enc.into_bytes();
        let mut dec = Decoder::new(&bytes);
        let record = Record::decode(&mut dec, 0)?;
        dec.finish()?;
        Ok(record)
    }

    /// Opens the record as `T`, decoded by `T` alone; `None` when the kind is not one of `T`'s.
    pub fn open<T: crate::RecordKind>(&self) -> Option<Result<T, DecodeError>> {
        let kind = self.kind();
        let name = kind.name()?;
        if !T::NAMES.contains(&name) {
            return None;
        }
        let version = match &kind {
            crate::Kind::Named(named) => named.version(),
            crate::Kind::Code(_) => T::VERSION,
        };
        let mut body = Encoder::default();
        self.encode(&mut body);
        let body = body.into_bytes();
        let mut dec = Decoder::new(&body);
        Some(
            crate::Kind::decode(&mut dec)
                .and_then(|_| T::decode_body(name, version, &mut dec))
                .and_then(|value| dec.finish().map(|()| value)),
        )
    }

    /// Returns the kind of this record, as its frame names it.
    pub fn kind(&self) -> crate::Kind {
        match self.built_in() {
            Ok(kind) => crate::Kind::Code(kind.code()),
            Err(unknown) => unknown.kind.clone(),
        }
    }

    /// The built-in record type, or `None` for a kind this build does not read.
    pub fn record_type(&self) -> Option<RecordType> {
        self.built_in().ok()
    }

    fn built_in(&self) -> Result<RecordType, &UnknownRecord> {
        Ok(match self {
            Record::Unknown(unknown) => return Err(unknown),
            Record::TranslationTableRevision(_) => RecordType::TranslationTableRevision,
            Record::SourcePosition(_) => RecordType::SourcePosition,
            Record::RawPayload(_) => RecordType::RawPayload,
            Record::DataGap(gap) if gap.counted() => RecordType::DataGapCounted,
            Record::DataGap(_) => RecordType::DataGap,
            Record::CheckResult { .. } => RecordType::CheckResult,
            Record::Tombstone { .. } => RecordType::Tombstone,
            Record::SourceLifecycle(_) => RecordType::SourceLifecycle,
        })
    }

    pub(crate) fn encode(&self, enc: &mut Encoder) {
        use crate::RecordKind;
        self.kind().encode(enc);
        match self {
            Record::Unknown(unknown) => {
                enc.raw(&unknown.body);
            }
            Record::TranslationTableRevision(value) => value.encode_body(enc),
            Record::SourcePosition(value) => value.encode_body(enc),
            Record::RawPayload(reading) => reading.encode_body(enc),
            Record::DataGap(gap) => gap.encode_body(enc),
            Record::CheckResult {
                subject,
                check,
                outcome,
            } => {
                subject.encode(enc);
                enc.text(check.as_str()).u8(outcome.code());
            }
            Record::Tombstone {
                subject,
                reason,
                actor,
                note,
            } => {
                subject.encode(enc);
                enc.u8(reason.code()).text(actor.as_str()).text(note);
            }
            Record::SourceLifecycle(audit) => audit.encode_body(enc),
        }
    }

    /// Reads a record whose frame ends `tail` bytes before the input does. A kind this build
    /// does not read keeps everything up to there as its body.
    pub(crate) fn decode(dec: &mut Decoder<'_>, tail: usize) -> Result<Self, DecodeError> {
        let kind = crate::Kind::decode(dec)?;
        let Some(built_in) = kind.record_type() else {
            let body = dec.all_but(tail)?.to_vec();
            return Ok(Record::Unknown(UnknownRecord { kind, body }));
        };
        let name = kind.name().unwrap_or_default();
        fn body<T: crate::RecordKind>(name: &str, dec: &mut Decoder<'_>) -> Result<T, DecodeError> {
            T::decode_body(name, T::VERSION, dec)
        }
        let record = match built_in {
            RecordType::SourcePosition => Record::SourcePosition(body(name, dec)?),
            RecordType::TranslationTableRevision => {
                Record::TranslationTableRevision(body(name, dec)?)
            }
            RecordType::RawPayload => Record::RawPayload(body(name, dec)?),
            RecordType::DataGap | RecordType::DataGapCounted => Record::DataGap(body(name, dec)?),
            RecordType::CheckResult => Record::CheckResult {
                subject: RecordRef::decode(dec)?,
                check: CheckId::new(dec.text()?)?,
                outcome: dec.code("check outcome", CheckOutcome::from_code)?,
            },
            RecordType::Tombstone => Record::Tombstone {
                subject: RecordRef::decode(dec)?,
                reason: dec.code("tombstone reason", TombstoneReason::from_code)?,
                actor: ActorId::new(dec.text()?)?,
                note: dec.text()?.to_owned(),
            },
            RecordType::SourceLifecycle => Record::SourceLifecycle(body(name, dec)?),
        };
        Ok(record)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_ids_reject_empty() {
        assert!(CheckId::new("").is_err());
        assert!(ActorId::new("").is_err());
    }

    #[test]
    fn codes_are_fixed() {
        assert_eq!(
            [
                RecordType::RawPayload,
                RecordType::DataGap,
                RecordType::CheckResult,
                RecordType::Tombstone,
                RecordType::SourceLifecycle,
                RecordType::SourcePosition,
                RecordType::DataGapCounted,
            ]
            .map(RecordType::code),
            [1, 2, 3, 4, 12, 16, 66]
        );
        assert_eq!(
            [CheckOutcome::Pass, CheckOutcome::Flagged].map(CheckOutcome::code),
            [1, 2]
        );
        assert_eq!(
            [
                TombstoneReason::OperatorCorrection,
                TombstoneReason::ConfigError,
                TombstoneReason::DuplicateDelivery,
                TombstoneReason::TestData,
            ]
            .map(TombstoneReason::code),
            [1, 2, 3, 4]
        );
    }

    /// Every record kind. The match below does not compile until a new kind is listed here.
    const EVERY_RECORD_TYPE: [RecordType; 8] = {
        use RecordType::*;
        [
            RawPayload,
            DataGap,
            CheckResult,
            Tombstone,
            SourceLifecycle,
            SourcePosition,
            TranslationTableRevision,
            DataGapCounted,
        ]
    };
    const fn listed(kind: RecordType) -> bool {
        use RecordType::*;
        match kind {
            RawPayload
            | DataGap
            | CheckResult
            | Tombstone
            | SourceLifecycle
            | SourcePosition
            | TranslationTableRevision
            | DataGapCounted => true,
        }
    }

    #[test]
    fn no_two_record_kinds_share_a_code_and_each_code_reads_back_as_its_kind() {
        let mut seen = std::collections::BTreeMap::new();
        for kind in EVERY_RECORD_TYPE {
            assert!(listed(kind));
            if let Some(other) = seen.insert(kind.code(), kind) {
                panic!("{kind:?} and {other:?} share record code {}", kind.code());
            }
            assert_eq!(
                RecordType::from_code(kind.code()),
                Some(kind),
                "{kind:?} does not read back"
            );
        }
        let readable = (0..=u8::MAX).filter_map(RecordType::from_code).count();
        assert_eq!(
            readable,
            EVERY_RECORD_TYPE.len(),
            "from_code knows a code no kind owns"
        );
        // Codes 18 to 64 belong to their owners in config/kinds.toml, never to the core.
        for code in 31..=63 {
            assert_eq!(
                RecordType::from_code(code),
                None,
                "code {code} is reserved for rules"
            );
        }
    }

    #[test]
    fn no_two_log_kinds_share_a_code_or_a_name() {
        use crate::LogKind;
        let every = [
            LogKind::Raw,
            LogKind::Derived,
            LogKind::Mapping,
            LogKind::Write,
            LogKind::Rules,
            LogKind::Definitions,
            LogKind::Access,
        ];
        let listed = |kind: LogKind| match kind {
            LogKind::Raw
            | LogKind::Derived
            | LogKind::Mapping
            | LogKind::Write
            | LogKind::Rules
            | LogKind::Definitions
            | LogKind::Access => true,
        };
        let mut codes = std::collections::BTreeSet::new();
        let mut names = std::collections::BTreeSet::new();
        for kind in every {
            assert!(listed(kind));
            assert!(
                codes.insert(kind.code()),
                "log code {} used twice",
                kind.code()
            );
            assert!(
                names.insert(kind.as_str()),
                "log name {} used twice",
                kind.as_str()
            );
            assert_eq!(LogKind::from_code(kind.code()), Some(kind));
            let id: crate::LogId = format!("edge-1/{}", kind.as_str())
                .parse()
                .unwrap_or_else(|_| panic!("{kind:?}"));
            assert_eq!(id.kind, kind);
        }
        assert_eq!(
            (0..=u8::MAX).filter_map(LogKind::from_code).count(),
            every.len()
        );
        assert_eq!(LogKind::Access.code(), 7);
    }

    #[test]
    fn from_code_inverts_code() {
        for code in 0..=u8::MAX {
            if let Some(v) = RecordType::from_code(code) {
                assert_eq!(v.code(), code);
            }
            if let Some(v) = CheckOutcome::from_code(code) {
                assert_eq!(v.code(), code);
            }
            if let Some(v) = TombstoneReason::from_code(code) {
                assert_eq!(v.code(), code);
            }
        }
        assert_eq!((1..=6).filter_map(RecordType::from_code).count(), 4);
        assert_eq!((1..=2).filter_map(CheckOutcome::from_code).count(), 2);
        assert_eq!((1..=4).filter_map(TombstoneReason::from_code).count(), 4);
        assert_eq!(RecordType::from_code(0), None);
        assert_eq!(TombstoneReason::from_code(5), None);
    }
}
