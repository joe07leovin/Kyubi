#![expect(
    clippy::unwrap_used,
    reason = "Fixture construction deliberately panics on invalid test data"
)]
//! The gap recovery record round-trips through its envelope, and every field counts in the
//! hash (moved from the core's envelope tests with the kind).
use kyubi_core::{EdgeId, Envelope, Hash32, LogId, Record, RecordRef, SeqId, TimestampMs};
use kyubi_history_contract::{
    ConflictExample, DedupeSummary, GapRecovery, NotRecoverableReason, PartialReason,
    RecoveredValues, RecoveryOutcome,
};

/// Any fixed link works here; chain linkage is tested in the core.
const PREV: Hash32 = Hash32::from_bytes([0; 32]);

fn seq(n: u64) -> SeqId {
    SeqId::new(n).unwrap()
}

fn hash_of(id: SeqId, prev: Hash32, record: Record) -> Hash32 {
    *Envelope::seal(id, prev, record).hash()
}

#[test]
fn gap_recovery_round_trips_and_every_field_counts() {
    use std::num::NonZeroU64;
    let gap = RecordRef {
        log: LogId::raw(EdgeId::new("pbg-salts-edge01").unwrap()),
        seq: seq(2),
    };
    let values = |n| RecoveredValues {
        count: NonZeroU64::new(n).unwrap(),
        first_origin: TimestampMs::new(10),
        last_origin: TimestampMs::new(20),
    };
    let recovery = |recovered, outcome| {
        Record::of(&GapRecovery {
            gap: gap.clone(),
            recovered,
            outcome,
            dedupe: None,
        })
        .unwrap()
    };
    let example = |stored: u8, recovered_origin| ConflictExample {
        channel: kyubi_core::ChannelId::from_hash(Hash32::from_bytes([7; 32])),
        encoding: kyubi_core::PayloadEncoding::F32Be,
        stored_origin: TimestampMs::new(15),
        stored: vec![stored].into(),
        recovered_origin: TimestampMs::new(recovered_origin),
        recovered: vec![2].into(),
    };
    let deduped = |dedupe| {
        Record::of(&GapRecovery {
            gap: gap.clone(),
            recovered: Some(values(1)),
            outcome: RecoveryOutcome::Full,
            dedupe: Some(dedupe),
        })
        .unwrap()
    };
    let summary = |skew_duplicates, conflicts: &[(u8, i64)]| {
        let mut s = DedupeSummary {
            skew_duplicates,
            conflicts: None,
        };
        for &(stored, origin) in conflicts {
            s.note_conflict(|| example(stored, origin));
        }
        s
    };
    let variants = [
        recovery(None, RecoveryOutcome::Full),
        recovery(Some(values(1)), RecoveryOutcome::Full),
        recovery(Some(values(2)), RecoveryOutcome::Full),
        recovery(
            Some(values(1)),
            RecoveryOutcome::Partial(PartialReason::CutShort),
        ),
        recovery(
            Some(values(1)),
            RecoveryOutcome::Partial(PartialReason::Failed),
        ),
        recovery(
            None,
            RecoveryOutcome::NotRecoverable(NotRecoverableReason::NoHistory),
        ),
        recovery(
            None,
            RecoveryOutcome::NotRecoverable(NotRecoverableReason::TooOld),
        ),
        deduped(summary(0, &[])),
        deduped(summary(1, &[])),
        deduped(summary(0, &[(1, 15)])),
        deduped(summary(0, &[(1, 15), (3, 16)])),
        deduped(summary(0, &[(3, 15)])),
        deduped(summary(0, &[(1, 16)])),
    ];
    let hashes: Vec<_> = variants
        .iter()
        .map(|r| hash_of(seq(3), PREV, r.clone()))
        .collect();
    for (i, a) in hashes.iter().enumerate() {
        for b in &hashes[i + 1..] {
            assert_ne!(a, b);
        }
    }
    for record in variants {
        let sealed = Envelope::seal(seq(3), PREV, record);
        assert_eq!(Envelope::decode(&sealed.to_bytes()).unwrap(), sealed);
    }
}
