//! Proptest strategies for domain values, shared by the tests of every crate.

use std::num::NonZeroU64;

use proptest::prelude::*;

use crate::channel::{ChannelAddress, DeviceId, PayloadEncoding, SourceChannel};
use crate::gap::{DataGap, GapCause};
use crate::gap_recovery::{
    ConflictExample, Conflicts, DedupeSummary, GapRecovery, NotRecoverableReason, PartialReason,
    RecoveredValues, RecoveryOutcome,
};
use crate::id::SeqId;
use crate::log::{EdgeId, LogId, LogKind, RecordRef};
use crate::reading::{
    LateDelivery, LateReason, Payload, QualityClass, RawReading, SourceMessageId, SourceQuality,
};
use crate::record::{ActorId, CheckId, CheckOutcome, Record, TombstoneReason};
use crate::time::{MonoNs, RunId, TimestampMs};

/// Short non-empty identifier text.
pub fn text() -> impl Strategy<Value = String> {
    "[a-z0-9.;=-]{1,12}"
}

/// Any valid sequence id.
///
/// # Panics
/// The test fixture or generated value fails its domain invariants.
pub fn seq_id() -> impl Strategy<Value = SeqId> {
    (1..=u64::MAX).prop_map(|n| SeqId::new(n).unwrap())
}

/// Any valid edge id: 1 to 64 of `[a-z0-9-]`, not starting or ending with `-`.
///
/// # Panics
/// The test fixture or generated value fails its domain invariants.
pub fn edge_id() -> impl Strategy<Value = EdgeId> {
    "[a-z0-9]([a-z0-9-]{0,62}[a-z0-9])?".prop_map(|s| EdgeId::new(s).unwrap())
}

/// Any log id, raw or derived.
pub fn log_id() -> impl Strategy<Value = LogId> {
    let kind = prop_oneof![
        Just(LogKind::Raw),
        Just(LogKind::Derived),
        Just(LogKind::Mapping),
        Just(LogKind::Write)
    ];
    (edge_id(), kind).prop_map(|(edge, kind)| LogId { edge, kind })
}

/// Any reference to a record in any log.
pub fn record_ref() -> impl Strategy<Value = RecordRef> {
    (log_id(), seq_id()).prop_map(|(log, seq)| RecordRef { log, seq })
}

/// Any wall-clock timestamp.
pub fn timestamp() -> impl Strategy<Value = TimestampMs> {
    any::<i64>().prop_map(TimestampMs::new)
}

/// Any source channel.
///
/// # Panics
/// The test fixture or generated value fails its domain invariants.
pub fn channel() -> impl Strategy<Value = SourceChannel> {
    let adapter = prop_oneof![
        Just("fixture-a".to_owned()),
        Just("fixture-b".to_owned()),
        Just("fixture-c".to_owned())
    ];
    (text(), adapter, text(), payload_encoding()).prop_map(
        |(device, adapter, address, encoding)| SourceChannel {
            device: DeviceId::new(device).unwrap(),
            adapter,
            address: ChannelAddress::new(address).unwrap(),
            encoding,
        },
    )
}

/// Any payload encoding.
pub fn payload_encoding() -> impl Strategy<Value = PayloadEncoding> {
    proptest::sample::select(PayloadEncoding::ALL.to_vec())
}

/// Any raw reading, with a payload of up to 16 bytes.
pub fn reading() -> impl Strategy<Value = RawReading> {
    (
        channel(),
        proptest::collection::vec(any::<u8>(), 0..16),
        any::<u64>(),
        timestamp(),
        any::<u64>(),
        proptest::option::of(timestamp()),
        proptest::option::of(source_message_id()),
        proptest::option::of(source_quality()),
        proptest::option::of(late_delivery()),
    )
        .prop_map(
            |(channel, payload, run, t_wall, t_mono, t_origin, source_id, source_quality, late)| {
                RawReading {
                    channel,
                    payload: Payload::from(payload),
                    run: RunId::new(run),
                    t_wall,
                    t_mono: MonoNs::new(t_mono),
                    t_origin,
                    source_id,
                    source_quality,
                    late,
                }
            },
        )
}

/// Any late-delivery mark.
///
/// # Panics
/// The test fixture or generated value fails its domain invariants.
pub fn late_delivery() -> impl Strategy<Value = LateDelivery> {
    let operator = (text(), ".{1,24}").prop_map(|(operator, reason)| LateDelivery::Operator {
        operator: ActorId::new(operator).unwrap(),
        reason: LateReason::new(reason).unwrap(),
    });
    prop_oneof![
        operator,
        record_ref().prop_map(|gap| LateDelivery::Backfill { gap }),
    ]
}

/// Any data gap, of every cause.
///
/// # Panics
/// The test fixture or generated value fails its domain invariants.
pub fn data_gap() -> impl Strategy<Value = DataGap> {
    (channel(), 1..=5u8, timestamp(), timestamp()).prop_map(|(c, cause, last_seen, detected_at)| {
        DataGap {
            channel: c.id(),
            cause: GapCause::from_code(cause).unwrap(),
            last_seen,
            detected_at,
        }
    })
}

/// Any dedupe summary, with and without conflicts (payloads of up to 16 bytes).
///
/// # Panics
/// The test fixture or generated value fails its domain invariants.
pub fn dedupe_summary() -> impl Strategy<Value = DedupeSummary> {
    let bytes = || proptest::collection::vec(any::<u8>(), 0..=16).prop_map(Payload::from);
    let example = (channel(), timestamp(), bytes(), timestamp(), bytes()).prop_map(
        |(c, stored_origin, stored, recovered_origin, recovered)| ConflictExample {
            channel: c.id(),
            encoding: c.encoding,
            stored_origin,
            stored,
            recovered_origin,
            recovered,
        },
    );
    let conflicts =
        proptest::option::of(
            (1..=u64::MAX, example).prop_map(|(count, first)| Conflicts {
                count: NonZeroU64::new(count).unwrap(),
                first,
            }),
        );
    (any::<u64>(), conflicts).prop_map(|(skew_duplicates, conflicts)| DedupeSummary {
        skew_duplicates,
        conflicts,
    })
}

/// Any gap recovery, of every outcome, with and without recovered values and a dedupe summary.
///
/// # Panics
/// The test fixture or generated value fails its domain invariants.
pub fn gap_recovery() -> impl Strategy<Value = GapRecovery> {
    let recovered = proptest::option::of((1..=u64::MAX, timestamp(), timestamp()).prop_map(
        |(count, first_origin, last_origin)| RecoveredValues {
            count: NonZeroU64::new(count).unwrap(),
            first_origin,
            last_origin,
        },
    ));
    let outcome = prop_oneof![
        Just(RecoveryOutcome::Full),
        (1..=3u8).prop_map(|c| RecoveryOutcome::Partial(PartialReason::from_code(c).unwrap())),
        (1..=3u8).prop_map(|c| {
            RecoveryOutcome::NotRecoverable(NotRecoverableReason::from_code(c).unwrap())
        }),
    ];
    (
        record_ref(),
        recovered,
        outcome,
        proptest::option::of(dedupe_summary()),
    )
        .prop_map(|(gap, recovered, outcome, dedupe)| GapRecovery {
            gap,
            recovered,
            outcome,
            dedupe,
        })
}

/// Any source message id: 1 to 64 printable ASCII characters.
///
/// # Panics
/// The test fixture or generated value fails its domain invariants.
pub fn source_message_id() -> impl Strategy<Value = SourceMessageId> {
    "[!-~]{1,64}".prop_map(|s| SourceMessageId::new(s).unwrap())
}

/// Any source quality, with or without a native code.
pub fn source_quality() -> impl Strategy<Value = SourceQuality> {
    let class = prop_oneof![
        Just(QualityClass::Good),
        Just(QualityClass::Uncertain),
        Just(QualityClass::Bad)
    ];
    (class, proptest::option::of(any::<u32>()))
        .prop_map(|(class, native)| SourceQuality { class, native })
}

/// Any record, of every kind.
///
/// # Panics
/// The test fixture or generated value fails its domain invariants.
pub fn record() -> impl Strategy<Value = Record> {
    let outcome = prop_oneof![Just(CheckOutcome::Pass), Just(CheckOutcome::Flagged)];
    let reason = prop_oneof![
        Just(TombstoneReason::OperatorCorrection),
        Just(TombstoneReason::ConfigError),
        Just(TombstoneReason::DuplicateDelivery),
        Just(TombstoneReason::TestData),
    ];
    prop_oneof![
        reading().prop_map(Record::RawPayload),
        data_gap().prop_map(Record::DataGap),
        (record_ref(), text(), outcome).prop_map(|(subject, check, outcome)| Record::CheckResult {
            subject,
            check: CheckId::new(check).unwrap(),
            outcome,
        }),
        (record_ref(), reason, text(), ".{0,24}").prop_map(|(subject, reason, actor, note)| {
            Record::Tombstone {
                subject,
                reason,
                actor: ActorId::new(actor).unwrap(),
                note,
            }
        }),
        mapping_change().prop_map(Record::MappingChange),
        gap_recovery().prop_map(Record::GapRecovery),
        proptest::sample::select(crate::testing::command::records()),
    ]
}

/// Between `min` and 23 records.
pub fn records(min: usize) -> impl Strategy<Value = Vec<Record>> {
    proptest::collection::vec(record(), min..24)
}

/// Any mapping history entry.
///
/// # Panics
/// The test fixture or generated value fails its domain invariants.
pub fn mapping_change() -> impl Strategy<Value = crate::context_audit::MappingChange> {
    use crate::context_audit::{ApprovedBy, MappingChange, Provenance};
    (
        text(),
        timestamp(),
        ".{0,24}",
        proptest::array::uniform6(any::<u32>()),
        proptest::option::of((text(), text(), text())),
    )
        .prop_map(|(by, at, file, n, provenance)| MappingChange {
            by: ActorId::new(by).unwrap(),
            at,
            file,
            added: n[0],
            changed: n[1],
            removed: n[2],
            approved: ApprovedBy {
                row: n[3],
                equipment_summary: n[4],
                site_rule: n[5],
            },
            provenance: provenance.map(|(transaction, bundle, digest)| Provenance {
                transaction,
                bundle,
                digest,
            }),
        })
}
