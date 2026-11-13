//! Explicit bounds for the generic HTTP JSON reader, outside the engine.
use kyubi_ingest_json::{
    http_read::HttpReadLimits,
    mapping::MappingLimits,
    outbox::OutboxLimits,
    plugin::read::{PageLimits, PlanLimits},
    plugin_host::ProcessLimits,
    traversal::TraversalLimits,
};
use std::num::{NonZeroU8, NonZeroU64, NonZeroUsize};
/// All operating bounds captured from an explicit package/deployment policy.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limits {
    /// Bounded child invocation.
    #[serde(with = "ProcessLimitsData")]
    pub process: ProcessLimits,
    /// Fixed-origin HTTP budget.
    #[serde(with = "HttpReadLimitsData")]
    pub http: HttpReadLimits,
    /// Relative path admission.
    #[serde(with = "PlanLimitsData")]
    pub plan: PlanLimits,
    /// Decoded page admission.
    #[serde(with = "PageLimitsData")]
    pub page: PageLimits,
    /// Projection admission.
    #[serde(with = "MappingLimitsData")]
    pub mapping: MappingLimits,
    /// Durable retained page admission.
    #[serde(with = "OutboxLimitsData")]
    pub outbox: OutboxLimits,
    /// Whole traversal budget.
    #[serde(with = "TraversalLimitsData")]
    pub traversal: TraversalLimits,
    /// Explicit runtime worker budget for callers of the blocking traversal.
    pub runtime_threads: NonZeroUsize,
}

#[derive(serde::Deserialize)]
#[serde(remote = "ProcessLimits", deny_unknown_fields)]
struct ProcessLimitsData {
    pub timeout_ms: NonZeroU64,
    pub request_bytes: NonZeroUsize,
    pub response_bytes: NonZeroUsize,
    pub max_in_flight: NonZeroUsize,
}

#[derive(serde::Deserialize)]
#[serde(remote = "HttpReadLimits", deny_unknown_fields)]
struct HttpReadLimitsData {
    pub timeout_ms: NonZeroU64,
    pub response_bytes: NonZeroUsize,
    pub response_header_bytes: NonZeroUsize,
    pub request_target_bytes: NonZeroUsize,
    pub max_in_flight: NonZeroUsize,
}

#[derive(serde::Deserialize)]
#[serde(remote = "PlanLimits", deny_unknown_fields)]
struct PlanLimitsData {
    pub path_segments: NonZeroU8,
    pub query_parameters: NonZeroUsize,
    pub query_value_bytes: NonZeroUsize,
}

#[derive(serde::Deserialize)]
#[serde(remote = "PageLimits", deny_unknown_fields)]
struct PageLimitsData {
    pub entities: NonZeroUsize,
    pub payload_bytes: NonZeroUsize,
    pub continuation_bytes: NonZeroUsize,
}

#[derive(serde::Deserialize)]
#[serde(remote = "MappingLimits", deny_unknown_fields)]
struct MappingLimitsData {
    pub document_bytes: NonZeroUsize,
    pub rules: NonZeroUsize,
    pub path_depth: NonZeroU8,
}

#[derive(serde::Deserialize)]
#[serde(remote = "OutboxLimits", deny_unknown_fields)]
struct OutboxLimitsData {
    pub items: NonZeroUsize,
    pub bytes: NonZeroUsize,
    pub receipt_bytes: NonZeroUsize,
    pub database_bytes: NonZeroUsize,
}

#[derive(serde::Deserialize)]
#[serde(remote = "TraversalLimits", deny_unknown_fields)]
struct TraversalLimitsData {
    pub pages: NonZeroUsize,
}
