#![deny(
    missing_debug_implementations,
    clippy::allow_attributes_without_reason,
    clippy::missing_errors_doc,
    clippy::missing_panics_doc
)]
//! The history contract: the gap recovery record and the planning and dedupe rules a source
//! follows when it recovers a gap (ADR 0015). Pure, no I/O. Owns the gap recovery kinds
//! (`config/kinds.toml`). Which gaps of a log are pending is the host's (kyubi-history).

mod backfill;
mod gap_recovery;
#[cfg(feature = "test-support")]
pub mod testing;

pub use backfill::{
    BackfillConfig, BackfillPlan, DEFAULT_DEDUPE_SKEW, DedupeKey, DedupeMatch, DedupeWindow,
    HistorySupport, PlanCapacityExceeded, backfill_span, link_outcome, plan_backfill,
    plan_backfill_bounded, split_span,
};

pub use gap_recovery::{
    ConflictExample, Conflicts, DedupeSummary, GapRecovery, NotRecoverableReason, PartialReason,
    RecoveredValues, RecoveryOutcome,
};

/// The owners of this crate's kinds, for a reader built by the composition root.
pub fn owners() -> Vec<Box<dyn kyubi_core::KindOwner>> {
    vec![kyubi_core::kinds::owner::<GapRecovery>()]
}
