//! Validated configuration values and revision port. No database, file or UI I/O.
use crate::{ActorId, Hash32, TimestampMs};
use serde::{Deserialize, Serialize};
use std::num::{NonZeroU32, NonZeroU64, NonZeroUsize};

/// Runtime tuning. Values are captured once, never queried per observation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimePolicy {
    /// Maximum source workers admitted at startup/handover.
    pub max_source_workers: NonZeroUsize,
    /// Maximum wait for replacement-source readiness.
    pub handover_timeout_ms: NonZeroU64,
    /// Control-plane revision polling interval.
    pub reload_interval_ms: NonZeroU64,
    /// Maximum bytes per runtime configuration input file.
    pub runtime_input_max_bytes: NonZeroUsize,
    /// Mapping import provenance lookback rows.
    pub import_history_scan: NonZeroU32,
    /// Maximum publisher-position cache bytes.
    pub position_max_bytes: NonZeroUsize,
    /// Live observation handoff capacity.
    pub live_queue: NonZeroUsize,
    /// Recovery handoff capacity.
    pub backfill_queue: NonZeroUsize,
    /// Maximum recovered records per writer batch.
    pub backfill_batch: NonZeroUsize,
    /// Status-line interval.
    pub status_interval_ms: NonZeroU64,
    /// Durable-head publication interval.
    pub ack_interval_ms: NonZeroU64,
    /// Delay between existing append retry attempts.
    pub append_retry_ms: NonZeroU64,
    /// Existing bounded final append attempts on shutdown.
    pub shutdown_attempts: NonZeroU32,
    /// Alarm handoff capacity.
    pub alarm_queue: NonZeroUsize,
    /// Repeated-alarm collapse interval.
    pub alarm_collapse_ms: NonZeroU64,
    /// Alarm summary polling interval.
    pub alarm_tick_ms: NonZeroU64,
    /// Business observation handoff capacity.
    pub business_queue: NonZeroUsize,
    /// Default business duplicate index capacity when no explicit ingress override exists.
    pub business_index_capacity: NonZeroUsize,
    /// Runtime decision handoff capacity.
    pub audit_queue: NonZeroUsize,
    /// Operator discovery/test deadline.
    pub browse_timeout_ms: NonZeroU64,
    /// Deadline for stopping temporary discovery runtimes.
    pub discovery_shutdown_ms: NonZeroU64,
    /// Telemetry-only WAL batch budget.
    pub telemetry_batch_bytes: NonZeroUsize,
    /// Business-enabled WAL batch budget.
    pub business_batch_bytes: NonZeroUsize,
    /// Maximum operations snapshot bytes, shared by producer and reader.
    pub operations_max_bytes: NonZeroUsize,
    /// Operations snapshot production interval.
    pub operations_interval_ms: NonZeroU64,
    /// Business evidence lookup index capacity.
    pub inspect_index_capacity: NonZeroUsize,
}
/// Terminal behavior shared with the status backend.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UiPolicy {
    /// Graph history window in seconds; at most one sample per second.
    pub history_seconds: NonZeroU32,
    /// One freshness/rate-gap threshold for CLI status and TUI status.
    pub freshness_ms: NonZeroU64,
    /// Terminal event wait.
    pub event_poll_ms: NonZeroU64,
    /// Live rendering refresh interval.
    pub redraw_ms: NonZeroU64,
    /// Durable-head polling interval.
    pub head_poll_ms: NonZeroU64,
    /// Latest-record catalogue capacity, not an authority or completeness claim.
    pub business_catalog_capacity: NonZeroUsize,
}
/// Shared preparation limits; trust/identity semantics remain adapter-owned.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SecurityPolicy {
    /// Lifetime requested for newly generated identities.
    pub validity_days: NonZeroU32,
    /// Maximum encoded public certificate bytes.
    pub certificate_bytes: NonZeroUsize,
}
/// Local settings storage budget; audit revisions are never silently evicted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RepositoryPolicy {
    /// Main database budget; rollback journal space is additional.
    pub max_database_bytes: NonZeroUsize,
}
/// Host-owned recovery scheduling and lookup budgets; no protocol rules.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecoveryPolicy {
    /// Interval between searches for newly recoverable gaps.
    pub rescan_ms: NonZeroU64,
    /// Wait after reconnect for queued live values before history recovery.
    pub settle_ms: NonZeroU64,
    /// Maximum queued recovery jobs per source.
    pub job_capacity: NonZeroUsize,
    /// Recent dedupe keys retained per channel, supplementing verified WAL reads.
    pub recent_per_channel: NonZeroUsize,
    /// Receive/source-time allowance when locating the earliest WAL position.
    pub read_slack_ms: NonZeroU64,
    /// Maximum records inspected for a timestamp in one lookup probe.
    pub timestamp_probe_records: NonZeroU32,
    /// Pause history requests when live-queue usage exceeds this percentage.
    pub live_busy_percent: NonZeroU32,
}
/// Shared history planning and allocation admission; independent of wire protocols.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlanningPolicy {
    /// Oldest recoverable gap, in milliseconds before the current time.
    pub max_age_ms: NonZeroU64,
    /// Source/receive-time allowance on each side, in milliseconds; zero is valid.
    pub skew_margin_ms: u64,
    /// Maximum duration of one history chunk, in milliseconds.
    pub chunk_span_ms: NonZeroU64,
    /// Maximum chunks allocated for a single gap; excess remains pending.
    pub max_chunks: NonZeroUsize,
}
impl PlanningPolicy {
    /// Capture the pure planner input without configuration or adapter I/O.
    pub fn backfill_config(&self) -> crate::BackfillConfig {
        crate::BackfillConfig {
            max_age: std::time::Duration::from_millis(self.max_age_ms.get()),
            skew_margin: std::time::Duration::from_millis(self.skew_margin_ms),
            chunk_span: std::time::Duration::from_millis(self.chunk_span_ms.get()),
        }
    }
}
/// Complete versioned policy value. Missing/unknown/invalid values fail closed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConfigurationPolicy {
    /// Collector policies.
    pub runtime: RuntimePolicy,
    /// Terminal policies.
    pub ui: UiPolicy,
    /// Preparation policies.
    pub security: SecurityPolicy,
    /// Local storage policy.
    pub repository: RepositoryPolicy,
    /// Shared recovery scheduling and lookup budgets.
    pub recovery: RecoveryPolicy,
    /// Shared history planner policy.
    pub planning: PlanningPolicy,
}
impl ConfigurationPolicy {
    /// Administrative safety ceilings, independent of shipped deployment defaults.
    pub fn validate(&self) -> Result<(), ConfigurationError> {
        const MAX_INPUT_POLL_MS: u64 = 1000;
        const MAX_CAPACITY: usize = 1_000_000;
        const MAX_TIMER_MS: u64 = 31 * 24 * 60 * 60 * 1000;
        const MAX_DATABASE_BYTES: usize = 1024 * 1024 * 1024;
        const MAX_LIFETIME_DAYS: u32 = 36_500;
        const MIN_DATABASE_BYTES: usize = 64 * 1024;
        const MAX_SHUTDOWN_ATTEMPTS: u32 = 1000;
        let r = &self.runtime;
        let u = &self.ui;
        let recovery = &self.recovery;
        let planning = &self.planning;
        let worst_span =
            u128::from(planning.max_age_ms.get()) + 2 * u128::from(planning.skew_margin_ms);
        crate::Limit::new(r.import_history_scan.get()).map_err(|_| ConfigurationError::Invalid)?;
        if u.event_poll_ms.get() > MAX_INPUT_POLL_MS
            || planning.skew_margin_ms > MAX_TIMER_MS
            || planning.max_chunks.get() > MAX_CAPACITY
            || recovery.live_busy_percent.get() > 100
            || recovery.timestamp_probe_records.get() as usize > MAX_CAPACITY
            || r.max_source_workers.get() > MAX_CAPACITY
            || r.shutdown_attempts.get() > MAX_SHUTDOWN_ATTEMPTS
            || u.history_seconds.get() as usize > MAX_CAPACITY
            || self.repository.max_database_bytes.get() < MIN_DATABASE_BYTES
            || [r.handover_timeout_ms, r.reload_interval_ms]
                .iter()
                .any(|v| v.get() > MAX_TIMER_MS)
            || [r.runtime_input_max_bytes, r.position_max_bytes]
                .iter()
                .any(|v| v.get() > MAX_DATABASE_BYTES)
            || [
                r.live_queue,
                r.backfill_queue,
                r.backfill_batch,
                r.alarm_queue,
                r.business_queue,
                r.business_index_capacity,
                r.audit_queue,
                r.inspect_index_capacity,
                u.business_catalog_capacity,
                recovery.job_capacity,
                recovery.recent_per_channel,
            ]
            .iter()
            .any(|v| v.get() > MAX_CAPACITY)
            || [
                r.status_interval_ms,
                r.ack_interval_ms,
                r.append_retry_ms,
                r.alarm_collapse_ms,
                r.alarm_tick_ms,
                r.browse_timeout_ms,
                r.discovery_shutdown_ms,
                r.operations_interval_ms,
                u.freshness_ms,
                u.event_poll_ms,
                u.redraw_ms,
                u.head_poll_ms,
                recovery.rescan_ms,
                recovery.settle_ms,
                recovery.read_slack_ms,
                planning.max_age_ms,
                planning.chunk_span_ms,
            ]
            .iter()
            .any(|v| v.get() > MAX_TIMER_MS)
            || self.repository.max_database_bytes.get() > MAX_DATABASE_BYTES
            || self.security.validity_days.get() > MAX_LIFETIME_DAYS
            || [
                r.telemetry_batch_bytes,
                r.business_batch_bytes,
                r.operations_max_bytes,
                self.security.certificate_bytes,
            ]
            .iter()
            .any(|v| v.get() > MAX_DATABASE_BYTES)
        {
            return Err(ConfigurationError::Invalid);
        }
        let required = worst_span.div_ceil(u128::from(planning.chunk_span_ms.get()));
        if required > planning.max_chunks.get() as u128 {
            return Err(ConfigurationError::PlanningCapacity {
                required,
                allowed: planning.max_chunks.get(),
            });
        }
        Ok(())
    }
}
/// Immutable desired policy revision; does not assert runtime activation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfigurationSnapshot {
    /// Exact revision identity.
    pub revision: Hash32,
    /// Prior desired revision, if any.
    pub parent: Option<Hash32>,
    /// Local actor attribution, not authentication proof.
    pub by: ActorId,
    /// Recorded revision time.
    pub at: TimestampMs,
    /// Validated effective values.
    pub policy: ConfigurationPolicy,
}
/// Fixed diagnostics preserve existing revisions and omit database/secret content.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ConfigurationError {
    /// The chosen horizon/skew/chunk duration would exceed the planner budget.
    #[error(
        "planning needs up to {required} chunks but max_chunks is {allowed}; increase chunk duration/budget or reduce age/skew"
    )]
    PlanningCapacity {
        /// Chunks required by the complete policy.
        required: u128,
        /// Declared budget.
        allowed: usize,
    },
    /// Invalid schema, values or revision integrity.
    #[error("configuration values or revision integrity are invalid")]
    Invalid,
    /// Required store is unreadable/missing; never substitute shipped values.
    #[error("configuration database is unavailable; no fallback was selected")]
    Unavailable,
    /// Concurrent owner/transaction; no implicit retry.
    #[error("configuration database is busy")]
    Busy,
    /// Another editor changed the desired base.
    #[error("configuration changed; reload and review before saving")]
    Stale,
    /// Explicit storage/admission budget exhausted.
    #[error("configuration database capacity exceeded; history was preserved")]
    Capacity,
}
/// Desired-policy repository port. Runtime activation remains a separate WAL event.
pub trait ConfigurationRepository {
    /// Read one immutable, validated desired snapshot.
    fn snapshot(&self) -> Result<ConfigurationSnapshot, ConfigurationError>;
    /// Compare-and-swap a complete policy and retain actor/time/parent provenance.
    fn update(
        &mut self,
        expected: Hash32,
        policy: ConfigurationPolicy,
        by: ActorId,
        at: TimestampMs,
    ) -> Result<ConfigurationSnapshot, ConfigurationError>;
}

/// Numeric setting presented without exposing a storage format.
#[derive(Debug, Clone)]
pub struct SettingField {
    /// Stable group.field identity.
    pub name: String,
    /// Current non-negative value; units are included in the identity.
    pub value: u64,
    /// Whether zero passes the authoritative policy validator for this field.
    pub zero_allowed: bool,
}
/// Desired configuration captured for optimistic editing.
#[derive(Debug, Clone)]
pub struct SettingsView {
    /// Exact revision required by a save.
    pub revision: Hash32,
    /// Ordered numeric fields.
    pub fields: Vec<SettingField>,
}
/// One explicitly reviewed numeric edit.
#[derive(Debug, Clone)]
pub struct SettingsEdit {
    /// Revision reviewed by the operator.
    pub expected: Hash32,
    /// Stable field identity.
    pub name: String,
    /// Reviewed replacement.
    pub value: u64,
}
