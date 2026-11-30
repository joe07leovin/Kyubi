//! Validated configuration values and revision port. No database, file or UI I/O.
use kyubi_core::{ActorId, Hash32, TimestampMs};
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
    /// Longest status text (a cause, a state word) in the operations snapshot, shared by
    /// producer and reader: the producer shortens to it, the reader refuses longer.
    pub operations_text_bytes: NonZeroUsize,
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
/// Host-owned collector deployment policy; captured once at the boundary.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CollectorPolicy {
    /// Default source-time tolerance, milliseconds; explicit connection overrides retain precedence.
    pub default_dedupe_skew_ms: u64,
    /// An append to the log slower than this logs a `slow append` warning, milliseconds.
    pub slow_append_ms: NonZeroU64,
    /// Records per backward window when the collector searches the log for where each channel or source stopped.
    pub lookup_window_records: NonZeroUsize,
    /// That backward search yields to other tasks after every this many records scanned.
    pub lookup_yield_records: NonZeroUsize,
}
/// One site-selected target for complete, delivered log segments.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Retention {
    /// Keep segments for this many whole days after sealing.
    Days(NonZeroU64),
    /// Target physical log size in decimal gigabytes, including the active segment.
    Gb(NonZeroU64),
}

/// Host-owned storage deployment policy; captured once at the boundary.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StoragePolicy {
    /// Positive storage compression level; captured from the owned deployment defaults.
    #[serde(default = "default_compression_level")]
    pub compression_level: std::num::NonZeroU32,

    /// Optional sealed-log retention target. Absent on existing sites.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retention: Option<Retention>,

    /// Log segment size at which the writer rolls over, bytes; must exceed both runtime batch byte limits.
    pub segment_bytes: NonZeroUsize,
    /// Most records per log write batch; also the page size for central replica and cross-site replay.
    pub batch_records: NonZeroUsize,
    /// Longest a log batch waits for more records before it is flushed, milliseconds.
    pub batch_wait_ms: NonZeroU64,
    /// Log frames between sparse index entries; readers seek to the nearest entry and scan on.
    pub index_stride: NonZeroUsize,
    /// Write the log's acknowledged head after this many batches or `acked_interval_ms`, whichever is first; at most `u32::MAX`.
    pub acked_every_batches: NonZeroUsize,
    /// Write the log's acknowledged head at least this often while batches are appended, milliseconds.
    pub acked_interval_ms: NonZeroU64,
    /// Read buffer used when log readers and recovery scan segment frames, bytes.
    pub reader_chunk_bytes: NonZeroUsize,
    /// Records buffered between the blocking log replay reader and its async stream.
    pub replay_queue: NonZeroUsize,
}
fn default_compression_level() -> std::num::NonZeroU32 {
    StoragePolicy::default().compression_level
}
/// Free space kept on the sealed log's volume (hole 57); captured once at the boundary.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DiskPolicy {
    /// Bytes kept free on the log's volume; below this intake pauses.
    pub reserve_bytes: NonZeroU64,
    /// Percent of the volume kept free; the larger of the two reserves holds.
    pub reserve_percent: NonZeroU32,
    /// More free bytes than the reserve before intake resumes, so it does not flap.
    pub resume_margin_bytes: NonZeroU64,
    /// How often free space is measured, milliseconds.
    pub check_ms: NonZeroU64,
    /// Longest wait between free-space probes (and failed measurements) as they back off,
    /// milliseconds; at least `check_ms`.
    pub backoff_max_ms: NonZeroU64,
    /// Channels whose set-aside values are counted one gap each while paused; values of further
    /// channels are counted into one overflow gap.
    pub set_aside_channels: NonZeroUsize,
}
/// Kyubi's own output; captured at program start from the shipped settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LoggingPolicy {
    /// Bytes of output held in memory while the output cannot be written.
    pub pending_bytes: NonZeroUsize,
    /// Largest size of a regular file used as the output, bytes.
    pub file_bytes: NonZeroU64,
    /// A repeating line is said at most once per this many milliseconds.
    pub repeat_ms: NonZeroU64,
}
/// Host-owned ingress deployment policy; captured once at the boundary.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IngressPolicy {
    /// Longest one loopback business-ingress connection is handled before it is dropped, milliseconds.
    pub request_timeout_ms: NonZeroU64,
    /// Most business-ingress connections handled at once; a connection beyond this is closed unread.
    pub max_in_flight: NonZeroUsize,
}
/// Read-only inspection and display budgets; captured at terminal/command entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InspectionPolicy {
    /// Maximum records returned per evidence page (records).
    pub page_records: NonZeroUsize,
    /// Maximum records or index candidates examined per request (records).
    pub scan_records: NonZeroUsize,
    /// Maximum UTF-8 filter bytes (bytes).
    pub query_max_bytes: NonZeroUsize,
    /// Maximum rendered summary/detail value bytes (UTF-8 bytes).
    pub detail_text_max_bytes: NonZeroUsize,
    /// Original payload bytes represented in an evidence hex preview (bytes).
    pub payload_hex_preview_bytes: NonZeroUsize,
    /// Maximum payload accepted for display-oriented decoding (bytes).
    pub scalar_decode_max_bytes: NonZeroUsize,
    /// Original undecoded bytes shown in the read formatter (bytes).
    pub opaque_hex_preview_bytes: NonZeroUsize,
    /// Maximum ordinary CLI name-column padding (characters); identities are not truncated.
    pub read_name_width: NonZeroUsize,
}
/// Host-owned presentation deployment policy; captured once at the boundary.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PresentationPolicy {
    /// Records the log view shows when neither `--last` nor `--since` is given.
    pub read_last: NonZeroUsize,
    /// Pause between polls while the log view follows new records, milliseconds.
    pub follow_ms: NonZeroU64,
    /// Name-column width while the log view follows new records, character cells.
    pub follow_name_width: NonZeroUsize,
    /// Tick interval of the terminal progress spinner, milliseconds.
    pub spinner_ms: NonZeroU64,
    /// Milliseconds; validated against `admission.max_timer_ms` but read by no component yet.
    pub stale_temp_ms: NonZeroU64,
    /// Most example tag addresses kept per proposed ontology word.
    pub ontology_examples: NonZeroUsize,
    /// Width of each extra column after the note column in the mapping workbook, character cells; at most 255.
    pub workbook_extra_width: NonZeroUsize,
    /// Empty rows below the existing rules that still get the mapping workbook's drop-down checks.
    pub workbook_spare_rows: NonZeroUsize,
    /// Mapping workbook background for cells answered No, `0xRRGGBB`.
    pub workbook_grey: u32,
    /// Mapping workbook background for tag and example cells, `0xRRGGBB`.
    pub workbook_grey_light: u32,
    /// Mapping workbook font colour for guessed and example values, `0xRRGGBB`.
    pub workbook_guess_text: u32,
    /// Mapping workbook font colour for bold warning text, `0xRRGGBB`.
    pub workbook_red_text: u32,
}
/// Host-owned publishing deployment policy; captured once at the boundary.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PublishingPolicy {
    /// Milliseconds; validated against `admission.max_timer_ms` but read by no component yet (sinks retry on their own `DeliveryPolicy`).
    pub retry_ms: NonZeroU64,
    /// Extra wait on top of an output's acknowledgement timeout at shutdown, and the runtime's shutdown bound, milliseconds.
    pub shutdown_slack_ms: NonZeroU64,
    /// Default pause between checks for broker acknowledgements while none have arrived (MQTT publishers), milliseconds.
    pub idle_ack_ms: NonZeroU64,
}
/// Host-owned gateway deployment policy; captured once at the boundary.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GatewayPolicy {
    /// Global approved dispatches per second; captured at gateway startup.
    pub dispatch_per_s: NonZeroU32,
    /// Verified raw observations scanned per poll; cache is unavailable while catching up.
    pub observation_rows: NonZeroU32,
    /// Longest the gateway waits to send a command or commissioning result back to the requester, milliseconds.
    pub result_timeout_ms: NonZeroU64,
    /// Command deliveries buffered between the gateway's intake package and its main loop.
    pub input_queue: NonZeroUsize,
    /// Gateway intake reconnect wait, milliseconds; the default when the intake package's settings set no `reconnect_ms`.
    pub reconnect_ms: NonZeroU64,
    /// How often the gateway main loop wakes to check that its workers are still running, milliseconds.
    pub health_ms: NonZeroU64,
    /// How often the gateway re-reads observed points for read-backs, permissives and other writers, milliseconds.
    pub readback_poll_ms: NonZeroU64,
    /// Command identities the gateway ledger retains, 1 to 10,000; when full, new commands are refused, never evicted.
    pub ledger_capacity: NonZeroUsize,
}

/// Operator-selected admission budgets; physical/protocol limits remain owned by consumers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AdmissionPolicy {
    /// Ceiling for `ui.event_poll_ms`, milliseconds.
    pub max_input_poll_ms: NonZeroU64,
    /// Ceiling for every queue, capacity and record-count field and for inspection/package byte budgets; at most `usize::MAX >> 3`.
    pub max_capacity: NonZeroUsize,
    /// Ceiling for every duration field, milliseconds; must fit in `i64` nanoseconds.
    pub max_timer_ms: NonZeroU64,
    /// Ceiling for segment, batch, database, certificate and installed-package sizes, bytes; must fit in `i64`.
    pub max_database_bytes: NonZeroUsize,
    /// Ceiling for `security.validity_days`, days.
    pub max_lifetime_days: NonZeroU32,
    /// Floor for `repository.max_database_bytes`, bytes; at most `max_database_bytes`.
    pub min_database_bytes: NonZeroUsize,
    /// Ceiling for `runtime.shutdown_attempts`.
    pub max_shutdown_attempts: NonZeroU32,
}
/// Protocol-neutral source-control operating policy, captured at collector startup.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SupervisionPolicy {
    /// Maximum queued source-control requests (requests); collector restart.
    pub control_queue: NonZeroUsize,
    /// Replacement readiness check cadence (ms); collector restart.
    pub readiness_poll_ms: NonZeroU64,
    /// Completed/failed source-worker reap cadence (ms); collector restart.
    pub reap_interval_ms: NonZeroU64,
}
include!(concat!(env!("OUT_DIR"), "/host_defaults.rs"));

/// Package installation budgets, captured at management-host startup.
pub type PackagesPolicy = crate::adapter::PackageLimits;

/// Complete versioned policy value. Missing/unknown/invalid values fail closed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConfigurationPolicy {
    /// Captured host read and failure controls.
    pub fault_controls: crate::fault_control::FaultControls,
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
    /// Captured collector settings.
    pub collector: CollectorPolicy,
    /// Captured admission budgets, validated with the entire policy.
    pub admission: AdmissionPolicy,
    /// Captured storage settings.
    pub storage: StoragePolicy,
    /// Captured ingress settings.
    pub ingress: IngressPolicy,
    /// Captured presentation settings.
    pub presentation: PresentationPolicy,
    /// Captured publishing settings.
    pub publishing: PublishingPolicy,
    /// Captured gateway settings.
    pub gateway: GatewayPolicy,
    /// Captured source-supervisor policy.
    pub supervision: SupervisionPolicy,
    /// Captured read-only inspection and formatting policy.
    pub inspection: InspectionPolicy,
    /// Managed adapter installation and verification budgets.
    pub packages: PackagesPolicy,
    /// Free space kept on the log's volume.
    pub disk: DiskPolicy,
    /// Kyubi's own output.
    pub logging: LoggingPolicy,
}
impl ConfigurationPolicy {
    /// Validate the complete snapshot against operator admission budgets and fixed representations.
    ///
    /// # Errors
    /// Policy values exceed admission ceilings or violate representation limits or cross-field bounds.
    pub fn validate(&self) -> Result<(), ConfigurationError> {
        // Three bits are reserved by the bounded host queue implementation.
        // This is representability, not the operator-selected capacity default.
        if self.admission.max_capacity.get() > (usize::MAX >> 3)
            || std::time::Duration::from_millis(self.admission.max_timer_ms.get()).as_nanos()
                > i64::MAX as u128
            || self.admission.max_database_bytes.get() as u128 > i64::MAX as u128
            || self.admission.min_database_bytes > self.admission.max_database_bytes
            || self.storage.acked_every_batches.get() > u32::MAX as usize
        {
            return Err(ConfigurationError::Invalid);
        }
        let inspect = self.inspection;
        let byte_bound = self.admission.max_capacity.get();
        let packages = self.packages;
        if packages.document_bytes > packages.package_bytes
            || packages.copy_chunk_bytes > packages.package_bytes
            || packages.package_bytes > packages.installed_bytes
            || packages.files > packages.scan_entries
            || [
                packages.document_bytes,
                packages.copy_chunk_bytes,
                packages.files,
                packages.versions,
                packages.scan_entries,
            ]
            .iter()
            .any(|v| v.get() > byte_bound)
            || packages.executable_bytes.get() as u128
                > self.admission.max_database_bytes.get() as u128
            || packages.installed_bytes.get() as u128
                > self.admission.max_database_bytes.get() as u128
        {
            return Err(ConfigurationError::Invalid);
        }
        if inspect.page_records > inspect.scan_records
            || [
                inspect.page_records,
                inspect.scan_records,
                inspect.read_name_width,
            ]
            .iter()
            .any(|v| v.get() > self.admission.max_capacity.get())
            || [
                inspect.query_max_bytes,
                inspect.detail_text_max_bytes,
                inspect.payload_hex_preview_bytes,
                inspect.scalar_decode_max_bytes,
                inspect.opaque_hex_preview_bytes,
            ]
            .iter()
            .any(|v| v.get() > byte_bound)
            || inspect
                .payload_hex_preview_bytes
                .get()
                .checked_mul(2)
                .is_none_or(|bytes| bytes > inspect.detail_text_max_bytes.get())
        {
            return Err(ConfigurationError::Invalid);
        }
        self.fault_controls
            .validate(self.admission)
            .map_err(|_| ConfigurationError::Invalid)?;
        let max_input_poll_ms = self.admission.max_input_poll_ms.get();
        let max_capacity = self.admission.max_capacity.get();
        let max_timer_ms = self.admission.max_timer_ms.get();
        let max_database_bytes = self.admission.max_database_bytes.get();
        let max_lifetime_days = self.admission.max_lifetime_days.get();
        let min_database_bytes = self.admission.min_database_bytes.get();
        let max_shutdown_attempts = self.admission.max_shutdown_attempts.get();
        if self.supervision.control_queue.get() > max_capacity
            || self.supervision.readiness_poll_ms.get() > max_timer_ms
            || self.supervision.reap_interval_ms.get() > max_timer_ms
            || self.collector.default_dedupe_skew_ms > max_timer_ms
            || self.gateway.observation_rows.get() > 10000
            || self.collector.slow_append_ms.get() > max_timer_ms
            || self.collector.lookup_window_records.get() > max_capacity
            || self.collector.lookup_yield_records.get() > max_capacity
            || self.storage.segment_bytes.get() > max_database_bytes
            || self.storage.batch_records.get() > max_capacity
            || self.storage.batch_wait_ms.get() > max_timer_ms
            || self.storage.index_stride.get() > max_capacity
            || self.storage.acked_every_batches.get() > max_capacity
            || self.storage.acked_interval_ms.get() > max_timer_ms
            || self.storage.reader_chunk_bytes.get() > max_database_bytes
            || self.storage.replay_queue.get() > max_capacity
            || self.ingress.request_timeout_ms.get() > max_timer_ms
            || self.ingress.max_in_flight.get() > max_capacity
            || self.presentation.read_last.get() > max_capacity
            || self.presentation.follow_ms.get() > max_timer_ms
            || self.presentation.follow_name_width.get() > max_capacity
            || self.presentation.spinner_ms.get() > max_timer_ms
            || self.presentation.stale_temp_ms.get() > max_timer_ms
            || self.presentation.ontology_examples.get() > max_capacity
            || self.presentation.workbook_extra_width.get() > max_capacity
            || self.presentation.workbook_spare_rows.get() > max_capacity
            || self.presentation.workbook_grey > 0xFF_FFFF
            || self.presentation.workbook_grey_light > 0xFF_FFFF
            || self.presentation.workbook_guess_text > 0xFF_FFFF
            || self.presentation.workbook_red_text > 0xFF_FFFF
            || self.publishing.retry_ms.get() > max_timer_ms
            || self.publishing.shutdown_slack_ms.get() > max_timer_ms
            || self.publishing.idle_ack_ms.get() > max_timer_ms
            || self.gateway.result_timeout_ms.get() > max_timer_ms
            || u128::from(self.gateway.dispatch_per_s.get()) > max_capacity as u128
            || self.gateway.input_queue.get() > max_capacity
            || self.gateway.reconnect_ms.get() > max_timer_ms
            || self.gateway.health_ms.get() > max_timer_ms
            || self.gateway.readback_poll_ms.get() > max_timer_ms
            || self.gateway.ledger_capacity.get() > max_capacity
            || self.disk.reserve_percent.get() > 100
            || self.disk.check_ms.get() > max_timer_ms
            || self.disk.backoff_max_ms.get() > max_timer_ms
            || self.disk.backoff_max_ms < self.disk.check_ms
            || self.disk.set_aside_channels.get() > max_capacity
            || self.logging.pending_bytes.get() > max_database_bytes
            || self.logging.repeat_ms.get() > max_timer_ms
        {
            return Err(ConfigurationError::Invalid);
        }
        // Exact WAL header/segment validation remains owned by its adapter.
        if self.storage.segment_bytes.get() <= self.runtime.telemetry_batch_bytes.get()
            || self.storage.segment_bytes.get() <= self.runtime.business_batch_bytes.get()
            || self.presentation.workbook_extra_width.get() > 255
        {
            return Err(ConfigurationError::Invalid);
        }
        let r = &self.runtime;
        let u = &self.ui;
        let recovery = &self.recovery;
        let planning = &self.planning;
        let worst_span =
            u128::from(planning.max_age_ms.get()) + 2 * u128::from(planning.skew_margin_ms);
        kyubi_core::Limit::new(r.import_history_scan.get())
            .map_err(|_| ConfigurationError::Invalid)?;
        if u.event_poll_ms.get() > max_input_poll_ms
            || planning.skew_margin_ms > max_timer_ms
            || planning.max_chunks.get() > max_capacity
            || recovery.live_busy_percent.get() > 100
            || recovery.timestamp_probe_records.get() as usize > max_capacity
            || r.max_source_workers.get() > max_capacity
            || r.shutdown_attempts.get() > max_shutdown_attempts
            || u.history_seconds.get() as usize > max_capacity
            || self.repository.max_database_bytes.get() < min_database_bytes
            || [r.handover_timeout_ms, r.reload_interval_ms]
                .iter()
                .any(|v| v.get() > max_timer_ms)
            || [r.runtime_input_max_bytes, r.position_max_bytes]
                .iter()
                .any(|v| v.get() > max_database_bytes)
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
            .any(|v| v.get() > max_capacity)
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
            .any(|v| v.get() > max_timer_ms)
            || self.repository.max_database_bytes.get() > max_database_bytes
            || self.security.validity_days.get() > max_lifetime_days
            || [
                r.telemetry_batch_bytes,
                r.business_batch_bytes,
                r.operations_max_bytes,
                self.security.certificate_bytes,
            ]
            .iter()
            .any(|v| v.get() > max_database_bytes)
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
    /// Written in an earlier development layout that is no longer read or upgraded.
    #[error(
        "configuration was written by an earlier development version and is no longer read; export a new settings file with `kyubi settings export`, or move the settings database aside and enter the settings again"
    )]
    Obsolete,
    /// A value an earlier version stored is not valid in this version; every other value was kept.
    #[error(
        "the stored value of `{setting}` was written by an earlier version and is not valid in this one; set it with `kyubi settings`, then start again. Nothing was changed"
    )]
    NotCarried {
        /// The setting, as `section.name`.
        setting: String,
    },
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
    ///
    /// # Errors
    /// The store cannot read the saved settings.
    fn snapshot(&self) -> Result<ConfigurationSnapshot, ConfigurationError>;
    /// Compare-and-swap a complete policy and retain actor/time/parent provenance.
    ///
    /// # Errors
    /// The expected revision is stale, the policy or provenance is invalid, or the store cannot persist the new snapshot.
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
    /// The edited `SettingField::name`, `group.field` (for example `storage.batch_records`).
    pub name: String,
    /// Reviewed replacement.
    pub value: u64,
}
