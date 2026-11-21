//! Strategies for history values, for tests in this and other crates.
// Test-only module: fixtures panic by design.
#![expect(
    clippy::unwrap_used,
    reason = "Test fixtures deliberately panic on invalid constants"
)]
use crate::{
    ConflictExample, Conflicts, DedupeSummary, GapRecovery, NotRecoverableReason, PartialReason,
    RecoveredValues, RecoveryOutcome,
};
use kyubi_core::Payload;
use kyubi_core::testing::strategies::*;
use proptest::prelude::*;
use std::num::NonZeroU64;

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
