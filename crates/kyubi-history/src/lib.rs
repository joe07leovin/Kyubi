#![deny(
    missing_debug_implementations,
    clippy::allow_attributes_without_reason,
    clippy::missing_errors_doc,
    clippy::missing_panics_doc
)]
//! History: gap recovery planning and dedupe (backfill) and the gap recovery record. Owns the
//! gap recovery kinds (`config/kinds.toml`).

mod backfill;
mod gap_recovery;
#[cfg(feature = "test-support")]
pub mod testing;

pub use backfill::{
    BackfillConfig, BackfillPlan, DEFAULT_DEDUPE_SKEW, DedupeKey, DedupeMatch, DedupeWindow,
    HistorySupport, PlanCapacityExceeded, TimeSpan, backfill_span, config_of, link_outcome,
    pending_gaps, plan_backfill, plan_backfill_bounded, plan_pending, split_span,
};

pub use gap_recovery::{
    ConflictExample, Conflicts, DedupeSummary, GapRecovery, NotRecoverableReason, PartialReason,
    RecoveredValues, RecoveryOutcome,
};

/// The owners of this crate's kinds, for a reader built by the composition root.
pub fn owners() -> Vec<Box<dyn kyubi_core::KindOwner>> {
    vec![kyubi_core::kinds::owner::<GapRecovery>()]
}
