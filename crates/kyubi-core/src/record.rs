//! Log records: what an envelope carries.

use crate::command::CommandAudit;
use crate::context_audit::MappingChange;
use crate::encoding::{Decoder, Encoder};
use crate::error::DecodeError;
use crate::gap::DataGap;
use crate::gap_recovery::GapRecovery;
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
    /// Frozen rules Tick record.
    Tick = 18,
    /// Frozen rules RuleResult record.
    RuleResult = 19,
    /// Frozen rules RuleSkip record.
    RuleSkip = 20,
    /// Frozen rules RuleHealth record.
    RuleHealth = 21,
    /// Frozen rules IncidentEvent record.
    IncidentEvent = 22,
    /// Frozen rules ActionRequest record.
    ActionRequest = 23,
    /// Frozen rules ActionRetraction record.
    ActionRetraction = 24,
    /// Frozen rules BudgetSummary record.
    BudgetSummary = 25,
    /// Frozen rules RuleCheckpoint record.
    RuleCheckpoint = 26,
    /// Frozen rules RuleDefinition record.
    RuleDefinition = 27,
    /// Frozen rules BindingDefinition record.
    BindingDefinition = 28,
    /// Frozen rules SettingsRevision record.
    SettingsRevision = 29,
    /// Frozen rules RulesPackRevision record.
    RulesPackRevision = 30,

    /// A reading as received.
    RawPayload = 1,
    /// A span with no valid data.
    DataGap = 2,
    /// The outcome of a check on an earlier record.
    CheckResult = 3,
    /// A logical invalidation of an earlier record.
    Tombstone = 4,
    /// A stored mapping import (the mapping log).
    MappingChange = 5,
    /// The close of a gap after a backfill attempt (ADR 0015; the raw log).
    GapRecovery = 6,
    /// A stored mapping import that names the bundle it activated (the mapping log; type 5 plus provenance).
    MappingChangeProvenance = 7,
    /// The close of a gap after a backfill attempt, with what dedupe saw (ADR 0002 amendment 8; type 6 plus the summary).
    GapRecoveryDedupe = 8,
    /// Command request or review outcome in the write log (ADR 0002 amendment 9).
    CommandAudit = 9,
    /// Durable command execution/ownership and refused ingress.
    CommandExecution = 10,
    /// Runtime snapshot selection/rejection in the raw log.
    RuntimeConfig = 11,
    /// Source origin/epoch and drained worker lifecycle.
    SourceLifecycle = 12,
    /// Exact submitted business entity in the raw chain.
    BusinessObservation = 13,
    /// Business action request or review decision in the write chain.
    BusinessActionAudit = 14,
    /// Business resource claims, native outcomes and independent confirmation.
    BusinessExecution = 15,
    /// Durable source replay boundary, sealed with its batch.
    SourcePosition = 16,
    /// Confirmed context snapshot in the sealed delivery chain.
    ContextSnapshot = 17,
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
            5 => Some(Self::MappingChange),
            6 => Some(Self::GapRecovery),
            7 => Some(Self::MappingChangeProvenance),
            8 => Some(Self::GapRecoveryDedupe),
            9 => Some(Self::CommandAudit),
            10 => Some(Self::CommandExecution),
            11 => Some(Self::RuntimeConfig),
            12 => Some(Self::SourceLifecycle),
            13 => Some(Self::BusinessObservation),
            14 => Some(Self::BusinessActionAudit),
            15 => Some(Self::BusinessExecution),
            16 => Some(Self::SourcePosition),
            17 => Some(Self::ContextSnapshot),
            18 => Some(Self::Tick),
            19 => Some(Self::RuleResult),
            20 => Some(Self::RuleSkip),
            21 => Some(Self::RuleHealth),
            22 => Some(Self::IncidentEvent),
            23 => Some(Self::ActionRequest),
            24 => Some(Self::ActionRetraction),
            25 => Some(Self::BudgetSummary),
            26 => Some(Self::RuleCheckpoint),
            27 => Some(Self::RuleDefinition),
            28 => Some(Self::BindingDefinition),
            29 => Some(Self::SettingsRevision),
            30 => Some(Self::RulesPackRevision),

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
    /// Frozen rules and definitions evidence; never belongs in the raw log.
    Rules(crate::rules::RulesRecord),
    /// Complete confirmed context with its mapping revision and effective time.
    ContextSnapshot(crate::context_rows::Snapshot),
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
    /// A mapping import that stored a new mapping: who, when, what changed (the mapping log).
    MappingChange(MappingChange),
    /// Closes an earlier `DataGap` after a backfill: what was recovered, and how it ended.
    GapRecovery(GapRecovery),
    /// A command request or approval/refusal; never a sensor measurement.
    CommandAudit(CommandAudit),
    /// Execution intent, outcome, normal-source confirmation or refused input.
    CommandExecution(crate::command_execution::CommandExecutionRecord),
    /// Audited runtime configuration transition.
    RuntimeConfig(crate::runtime_config::RuntimeConfigChange),
    /// Source worker lifecycle, sealed in the raw chain.
    SourceLifecycle(crate::source_lifecycle::SourceLifecycle),
    /// Business source entity, distinct from sensor readings.
    BusinessObservation(crate::business::BusinessObservation),
    /// Business action request or independently approved/refused decision.
    BusinessActionAudit(crate::business_action_audit::BusinessActionAudit),
    /// Business execution lifecycle in its separately owned write chain.
    BusinessExecution(crate::business_execution::BusinessExecutionRecord),
}

impl Record {
    /// Bytes this record takes in the canonical encoding (ADR 0002). An
    /// envelope's storage form adds 80 bytes: id, `prev_hash` and hash.
    pub fn encoded_len(&self) -> usize {
        let mut enc = Encoder::default();
        self.encode(&mut enc);
        enc.into_bytes().len()
    }

    /// Returns the kind of this record.
    pub fn kind(&self) -> RecordType {
        match self {
            Record::Rules(v) => v.kind(),
            Record::ContextSnapshot(_) => RecordType::ContextSnapshot,
            Record::SourcePosition(_) => RecordType::SourcePosition,
            Record::RawPayload(_) => RecordType::RawPayload,
            Record::DataGap(_) => RecordType::DataGap,
            Record::CheckResult { .. } => RecordType::CheckResult,
            Record::Tombstone { .. } => RecordType::Tombstone,
            Record::MappingChange(c) if c.provenance.is_some() => {
                RecordType::MappingChangeProvenance
            }
            Record::MappingChange(_) => RecordType::MappingChange,
            Record::GapRecovery(r) if r.dedupe.is_some() => RecordType::GapRecoveryDedupe,
            Record::GapRecovery(_) => RecordType::GapRecovery,
            Record::CommandAudit(_) => RecordType::CommandAudit,
            Record::CommandExecution(_) => RecordType::CommandExecution,
            Record::RuntimeConfig(_) => RecordType::RuntimeConfig,
            Record::SourceLifecycle(_) => RecordType::SourceLifecycle,
            Record::BusinessObservation(_) => RecordType::BusinessObservation,
            Record::BusinessActionAudit(_) => RecordType::BusinessActionAudit,
            Record::BusinessExecution(_) => RecordType::BusinessExecution,
        }
    }

    pub(crate) fn encode(&self, enc: &mut Encoder) {
        enc.u8(self.kind().code());
        match self {
            Record::Rules(value) => value.encode(enc),
            Record::ContextSnapshot(value) => value.encode(enc),
            Record::SourcePosition(value) => value.encode(enc),
            Record::RawPayload(reading) => reading.encode(enc),
            Record::DataGap(gap) => gap.encode(enc),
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
            Record::MappingChange(change) => change.encode(enc),
            Record::GapRecovery(recovery) => recovery.encode(enc),
            Record::CommandAudit(audit) => audit.encode(enc),
            Record::CommandExecution(audit) => audit.encode(enc),
            Record::RuntimeConfig(audit) => audit.encode(enc),
            Record::SourceLifecycle(audit) => audit.encode(enc),
            Record::BusinessObservation(value) => value.encode(enc),
            Record::BusinessActionAudit(value) => value.encode(enc),
            Record::BusinessExecution(value) => value.encode(enc),
        }
    }

    pub(crate) fn decode(dec: &mut Decoder<'_>) -> Result<Self, DecodeError> {
        let record = match dec.code("record type", RecordType::from_code)? {
            kind @ (RecordType::Tick
            | RecordType::RuleResult
            | RecordType::RuleSkip
            | RecordType::RuleHealth
            | RecordType::IncidentEvent
            | RecordType::ActionRequest
            | RecordType::ActionRetraction
            | RecordType::BudgetSummary
            | RecordType::RuleCheckpoint
            | RecordType::RuleDefinition
            | RecordType::BindingDefinition
            | RecordType::SettingsRevision
            | RecordType::RulesPackRevision) => {
                Record::Rules(crate::rules::RulesRecord::decode(kind, dec)?)
            }
            RecordType::BusinessExecution => Record::BusinessExecution(
                crate::business_execution::BusinessExecutionRecord::decode(dec)?,
            ),
            RecordType::BusinessActionAudit => Record::BusinessActionAudit(
                crate::business_action_audit::BusinessActionAudit::decode(dec)?,
            ),
            RecordType::BusinessObservation => {
                Record::BusinessObservation(crate::business::BusinessObservation::decode(dec)?)
            }
            RecordType::ContextSnapshot => {
                Record::ContextSnapshot(crate::context_rows::Snapshot::decode(dec)?)
            }
            RecordType::SourcePosition => {
                Record::SourcePosition(crate::source_position::SourcePosition::decode(dec)?)
            }
            RecordType::RawPayload => Record::RawPayload(RawReading::decode(dec)?),
            RecordType::DataGap => Record::DataGap(DataGap::decode(dec)?),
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
            RecordType::MappingChange => Record::MappingChange(MappingChange::decode(dec, false)?),
            RecordType::MappingChangeProvenance => {
                Record::MappingChange(MappingChange::decode(dec, true)?)
            }
            RecordType::GapRecovery => Record::GapRecovery(GapRecovery::decode(dec, false)?),
            RecordType::GapRecoveryDedupe => Record::GapRecovery(GapRecovery::decode(dec, true)?),
            RecordType::CommandAudit => Record::CommandAudit(CommandAudit::decode(dec)?),
            RecordType::SourceLifecycle => {
                Record::SourceLifecycle(crate::source_lifecycle::SourceLifecycle::decode(dec)?)
            }
            RecordType::RuntimeConfig => {
                Record::RuntimeConfig(crate::runtime_config::RuntimeConfigChange::decode(dec)?)
            }
            RecordType::CommandExecution => Record::CommandExecution(
                crate::command_execution::CommandExecutionRecord::decode(dec)?,
            ),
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
                RecordType::MappingChange,
                RecordType::GapRecovery,
                RecordType::MappingChangeProvenance,
                RecordType::GapRecoveryDedupe,
                RecordType::CommandAudit,
                RecordType::CommandExecution,
                RecordType::RuntimeConfig,
                RecordType::SourceLifecycle,
                RecordType::BusinessObservation,
                RecordType::BusinessActionAudit,
                RecordType::BusinessExecution,
                RecordType::SourcePosition,
                RecordType::ContextSnapshot,
            ]
            .map(RecordType::code),
            [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17]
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
        assert_eq!((1..=6).filter_map(RecordType::from_code).count(), 6);
        assert_eq!((1..=2).filter_map(CheckOutcome::from_code).count(), 2);
        assert_eq!((1..=4).filter_map(TombstoneReason::from_code).count(), 4);
        assert_eq!(RecordType::from_code(0), None);
        assert_eq!(TombstoneReason::from_code(5), None);
    }
}
