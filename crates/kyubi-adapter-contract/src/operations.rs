//! Read-only operational evidence. These snapshots are caches, never audit records.
use kyubi_core::{DeviceId, SeqId, TimestampMs};
use std::time::Duration;
/// Adapter-observed transport/session state; idle values do not change this state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkState {
    /// A connection attempt is in progress.
    Connecting,
    /// An adapter observed a live session or keep-alive.
    Up,
    /// An adapter observed connection loss.
    Down,
    /// The owning worker/transport closed.
    Closed,
    /// The worker failed terminally.
    Failed,
}
/// Optional, nonblocking transport-health observation port. Implementations must not panic.
pub trait LinkObserver: Send + Sync + std::fmt::Debug {
    /// Actual peer evidence from an admitted session; no inferred releases.
    fn versions(&self, _versions: &[crate::adapter_versions::PeerVersion]) {}
    /// Current fixed failure cause and local wall time of the next attempt.
    fn retry(&self, _cause: Option<&str>, _next_try: Option<TimestampMs>) {}
    /// Record an actual session event, independently of value changes.
    fn link(&self, state: LinkState);
    /// Original host-observed outage time; cleared on a new reading.
    fn outage_since(&self, _since: Option<TimestampMs>) {}
}
/// Optional publish acknowledgement observations; durations include client queuing/retries.
pub trait PublishObserver: LinkObserver {
    /// Last credential-redacted destination failure; cleared after recovery.
    fn failure(&self, _reason: &str) {}
    /// Contiguous destination-confirmed progress, after durable storage.
    fn delivered(&self, _through: Option<SeqId>) {}
    /// Where the destination is: delivering, waiting for its next try, down, or stopped.
    fn state(&self, _state: &DestinationState) {}
    /// The destination counts as down: once per outage.
    fn outage(&self, _cause: &str) {}
    /// The destination came back after an outage: once per outage.
    fn recovered(&self) {}
    /// Records set aside as never accepted, their first cause, and a stop that waits for a person.
    fn set_aside(&self, _summary: &crate::adapter_sink::SetAsideSummary) {}
    /// Last broker actually connected; excludes credentials and client secrets.
    fn broker(&self, _address: &str) {}
    /// A correlated destination confirmation, measured from publish submission with a monotonic clock.
    fn acknowledged(&self, elapsed: Duration);
    /// The sizes the host settled on after a confirmation or a cut.
    fn sizes(&self, _sizes: &DeliverySizes) {}
    /// After each contract check: the mapped fields the target itself did not describe
    /// (Kyubi's own writer makes them, or the first write creates them). Empty: every field
    /// was checked against the target.
    fn unchecked(&self, _fields: &[UncheckedField]) {}
}
/// A mapped field the contract check could not check against the target itself.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct UncheckedField {
    /// The field, as the edge schema names it.
    pub name: String,
    /// Why: Kyubi's own writer makes it, or the first write creates it.
    pub source: crate::adapter_sink::DescribedSource,
}
/// What one destination's self-adjusting delivery is doing now, for `status`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DeliverySizes {
    /// Records the next batch may hold.
    pub batch_records: usize,
    /// Unconfirmed messages the package keeps on the wire; `None` when the package keeps
    /// its own number (it does not take the host's window).
    pub in_flight: Option<usize>,
    /// Smoothed confirmation time of one batch.
    pub latency: Duration,
    /// Smoothed delivered records per second.
    pub records_per_second: u64,
}
/// A destination's state for `status`: what it does, why, and when it tries next.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DestinationState {
    /// Delivering or idle at the head.
    Delivering,
    /// A failure; the next try is after `next_try`.
    Waiting {
        /// The last failure.
        cause: String,
        /// Time until the next try.
        next_try: Duration,
    },
    /// Down after repeated failures; one light probe per wait.
    Down {
        /// The last failure.
        cause: String,
        /// Time until the next probe.
        next_try: Duration,
    },
    /// Stopped; waits for a person.
    Stopped {
        /// Stop reason (restart limit reached or a refused record), recorded with its alarm until a person lifts the stop.
        cause: String,
    },
    /// Held before it could start: its contract, schema, credential or settings do not
    /// resolve. Only this output is held; it checks again after `next_check` and starts on
    /// its own once the cause is fixed (for example, signed again).
    Held {
        /// Why the output cannot start, cut to the host's kept-output bytes; logged again only when it changes.
        cause: String,
        /// Time until the next check.
        next_check: Duration,
    },
}
impl DestinationState {
    /// One plain word for `status`.
    pub fn word(&self) -> &'static str {
        match self {
            Self::Delivering => "delivering",
            Self::Waiting { .. } => "waiting",
            Self::Down { .. } => "down",
            Self::Stopped { .. } => "stopped",
            Self::Held { .. } => "held",
        }
    }
    /// The cause, when there is one.
    pub fn cause(&self) -> Option<&str> {
        match self {
            Self::Delivering => None,
            Self::Waiting { cause, .. }
            | Self::Down { cause, .. }
            | Self::Stopped { cause }
            | Self::Held { cause, .. } => Some(cause),
        }
    }
    /// Time until the next try, while waiting or down.
    pub fn next_try(&self) -> Option<Duration> {
        match self {
            Self::Waiting { next_try, .. } | Self::Down { next_try, .. } => Some(*next_try),
            Self::Held { next_check, .. } => Some(*next_check),
            Self::Delivering | Self::Stopped { .. } => None,
        }
    }
}
/// Last observed adapter state and local observation time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LinkSample {
    /// Actual session state reported by the adapter.
    pub state: LinkState,
    /// Local recording time, not the device's clock.
    pub at: TimestampMs,
}
/// Collector process lifecycle; a stale Running cache cannot prove liveness.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// The collector was running when sampled.
    Running,
    /// An orderly run returned successfully.
    Stopped,
    /// An error/unwind ended the observed run.
    Failed,
}
/// Freshness of a snapshot, independently of its last recorded process phase.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Freshness {
    /// Captured within the requested maximum age.
    Fresh,
    /// No recent heartbeat; process health is unknown.
    Stale,
    /// Local time precedes capture time; age cannot be trusted.
    ClockSkew,
}
/// Counter rate with its actual monotonic sample window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rate {
    /// Counter units per second (values or payload bytes, as labelled by the caller).
    pub per_second: f64,
    /// Elapsed monotonic time between the two samples.
    pub window: Duration,
}
impl Rate {
    /// None on reset or a zero sample window; never invent a rate across process restarts.
    pub fn between(previous: u64, current: u64, window: Duration) -> Option<Self> {
        let delta = current.checked_sub(previous)?;
        (!window.is_zero()).then(|| Self {
            per_second: delta as f64 / window.as_secs_f64(),
            window,
        })
    }
}
/// Cumulative source-delivered observations for one currently owned worker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceStatus {
    /// Fixed host failure cause; never child output or settings.
    pub diagnostic: Option<String>,
    /// Scheduled retry time; None if stopped or healthy.
    pub next_try: Option<TimestampMs>,
    /// Time of the last durably sealed replay boundary.
    pub sealed_through: Option<TimestampMs>,
    /// Actual current peer versions, separate from historical sealed data.
    pub peer_versions: Vec<crate::adapter_versions::PeerVersion>,
    /// Host-observed beginning of the active outage, if any.
    pub down_since: Option<TimestampMs>,
    /// Configured device identity.
    pub device: DeviceId,
    /// Opening raw sequence identifies this worker; new epoch resets its counters.
    pub epoch: Option<kyubi_core::RunId>,
    /// None until the adapter actually reports health.
    pub link: Option<LinkSample>,
    /// Readings delivered by Source, before sealing; resets when this worker is replaced.
    pub received_values: u64,
    /// Declared payload bytes, not wire bytes.
    pub payload_bytes: u64,
    /// Local receive time; static signals may remain unchanged while the session is healthy.
    pub last_received: Option<TimestampMs>,
}
/// One observed publication face in this process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FaceStatus {
    /// Actual current peer versions, separate from historical sealed data.
    pub peer_versions: Vec<crate::adapter_versions::PeerVersion>,
    /// Stable destination identity.
    pub name: String,
    /// Last connected broker host/port; absent before connection.
    pub broker: Option<String>,
    /// Actual adapter connection evidence.
    pub link: Option<LinkSample>,
    /// Persisted contiguous acknowledged position; None if unavailable or untrusted.
    pub acknowledged: Option<SeqId>,
    /// Raw records behind the sampled head; None when positions cannot be compared.
    pub backlog_records: Option<u64>,
    /// Last correlated publish-to-PUBACK duration; None before acknowledgement.
    pub puback: Option<Duration>,
    /// When that acknowledgement was observed.
    pub puback_at: Option<TimestampMs>,
    /// When the current fault began (a cause, or down, stopped or held); None while it delivers.
    /// Each new fault has its own time, so a later stop of the same output is a new one.
    pub down_since: Option<TimestampMs>,
    /// Missing/corrupt position evidence is distinct from zero backlog.
    pub diagnostic: Option<String>,
    /// Delivering, waiting, down, stopped or held; absent before the first report.
    pub state: Option<String>,
    /// Local wall time of the next try while waiting or down.
    pub next_try: Option<TimestampMs>,
    /// Current self-adjusted sizes, measured latency and rate; absent before the first batch.
    pub sizes: Option<DeliverySizes>,
    /// The mapped fields the last contract check could not check against the target itself.
    pub unchecked: Vec<UncheckedField>,
}
/// Most recent runtime decision, resolved from its sealed raw record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecisionStatus {
    /// Exact raw audit record; not a claim of whole-chain verification.
    pub record: kyubi_core::RecordRef,
    /// Selected runtime digest (desired and active may differ).
    pub active: Option<kyubi_core::Hash32>,
    /// Candidate digest, including a rejected/failed candidate.
    pub candidate: kyubi_core::Hash32,
    /// Sealed outcome, separate from broker delivery.
    pub outcome: crate::runtime_config::ActivationOutcome,
    /// Fixed diagnostic from the sealed decision.
    pub reason: String,
    /// Import audit ref if this revision came from a reviewed bundle.
    pub imported: Option<kyubi_core::RecordRef>,
}
/// Versioned bounded process snapshot, separate from immutable WAL history.
#[derive(Debug, Clone, PartialEq)]
pub struct Snapshot {
    /// Optional separately timestamped storage observation; missing in legacy caches.
    pub storage: Option<StorageObservation>,
    /// Schema version, currently 1.
    pub version: u32,
    /// First raw sequence available to this process, distinguishes restarts.
    pub instance: SeqId,
    /// Local capture time.
    pub at: TimestampMs,
    /// Last observed process lifecycle.
    pub phase: Phase,
    /// Values successfully sealed in this process, including backfill.
    pub sealed_values: u64,
    /// Payload bytes sealed in this process; not network bandwidth.
    pub sealed_payload_bytes: u64,
    /// Gap records successfully sealed in this process.
    pub sealed_gaps: u64,
    /// Actual monotonic inter-sample rates, absent on first sample/reset.
    pub values_rate: Option<Rate>,
    /// Sealed payload bytes per second over the same window.
    pub payload_rate: Option<Rate>,
    /// Last successful append+sync duration.
    pub append: Option<Duration>,
    /// Worst successful append+sync duration in this process.
    pub worst_append: Option<Duration>,
    /// Failed append attempts (retry may later succeed).
    pub append_failures: u64,
    /// Sampled shared sealed raw head; acknowledged positions can lag its sampling time.
    pub raw_head: Option<SeqId>,
    /// At most 256 workers; counters reset on replacement.
    pub sources: Vec<SourceStatus>,
    /// Observed publication faces, bounded by the captured snapshot admission.
    pub faces: Vec<FaceStatus>,
    /// Most recent indexed runtime decision; None if its cache/ref is missing or unreadable.
    pub decision: Option<DecisionStatus>,
}
/// Optional capacity evidence; not a quota, audit verdict or disk allocation claim.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StorageObservation {
    /// Local observation time; never refreshed merely by rereading a cache.
    pub at_ms: i64,
    /// Logical bytes in durable raw-WAL segments, not physical allocated blocks.
    pub wal_segment_bytes: Option<u64>,
    /// Filesystem total at the configured raw-WAL location.
    pub total_bytes: Option<u64>,
    /// Free filesystem bytes, including reserved space.
    pub free_bytes: Option<u64>,
    /// Free bytes available to the collector account.
    pub available_bytes: Option<u64>,
    /// Visible failure reason; missing measurements never become zero.
    pub unavailable: Option<String>,
    /// When intake paused because free space fell below the reserve (hole 57); none while
    /// intake runs. Older snapshots have none.
    #[serde(default)]
    pub intake_paused_since_ms: Option<i64>,
    /// The free bytes the reserve keeps (or, while paused, waits for).
    #[serde(default)]
    pub reserve_bytes: Option<u64>,
    /// Values set aside unstored in the current pause; each channel's count is sealed in its
    /// DiskLow gap when intake resumes.
    #[serde(default)]
    pub set_aside_values: Option<u64>,
}
impl Snapshot {
    /// A future timestamp is not considered fresh. Freshness is not a PID/liveness check.
    pub fn freshness(&self, now: TimestampMs, maximum_age: Duration) -> Freshness {
        match now.get().checked_sub(self.at.get()) {
            Some(age) if age < 0 => Freshness::ClockSkew,
            Some(age) if age as u128 <= maximum_age.as_millis() => Freshness::Fresh,
            _ => Freshness::Stale,
        }
    }
}
/// Operational observation failure; neither variant implies audit corruption.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum StatusError {
    /// No readable snapshot is currently available.
    #[error("operations unavailable: {0}")]
    Unavailable(String),
    /// A cache is malformed, unsupported or exceeds its declared bounds.
    #[error("invalid operations snapshot: {0}")]
    Invalid(String),
}
/// Read-only status port for CLI/TUI adapters; no native protocol access is implied.
pub trait StatusRead: Send {
    /// Return the latest bounded snapshot, or an explicit unavailable diagnostic.
    ///
    /// # Errors
    /// The status provider cannot obtain a consistent snapshot.
    fn snapshot(&self) -> Result<Snapshot, StatusError>;
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rate_reset_and_first_sample_never_fabricate_zero() {
        assert_eq!(Rate::between(10, 2, Duration::from_secs(1)), None);
        assert_eq!(Rate::between(1, 2, Duration::ZERO), None);
        assert_eq!(
            Rate::between(1, 3, Duration::from_secs(2))
                .unwrap()
                .per_second,
            1.0
        );
        assert_eq!(
            Rate::between(3, 3, Duration::from_secs(2))
                .unwrap()
                .per_second,
            0.0
        );
    }
}
