//! Explicit bounds for the generic HTTP JSON reader, outside the engine.
use kyubi_ingest_json::{
    http_read::HttpReadLimits,
    mapping::MappingLimits,
    outbox::OutboxLimits,
    plugin::read::{PageLimits, PlanLimits},
    plugin_host::ProcessLimits,
    traversal::TraversalLimits,
};
use std::num::NonZeroUsize;
/// All operating bounds captured from an explicit package/deployment policy.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limits {
    /// Bounded child invocation.
    pub process: ProcessLimits,
    /// Fixed-origin HTTP budget.
    pub http: HttpReadLimits,
    /// Relative path admission.
    pub plan: PlanLimits,
    /// Decoded page admission.
    pub page: PageLimits,
    /// Projection admission.
    pub mapping: MappingLimits,
    /// Durable retained page admission.
    pub outbox: OutboxLimits,
    /// Whole traversal budget.
    pub traversal: TraversalLimits,
    /// Explicit runtime worker budget for callers of the blocking traversal.
    pub runtime_threads: NonZeroUsize,
}
