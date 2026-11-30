//! Engine-owned recovery (ADR 0015): independent history sessions and the sealed log.
//!
//! One task per source waits for live connection evidence,
//! then feeds the worker the open gaps of the device's channels from the raw log (the log is the
//! queue), on startup and after each reconnect. What the worker recovers goes to the sealing
//! stage on its own bounded channel, which the stage serves after live records.
//!
//! Production uses the writer's verified live reader, which sees successful durable appends.
//! A bounded recent window ([`Recent`]) supplements WAL lookup; eviction never makes this
//! cache authoritative. Detached readers in other processes only see the acknowledged head.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::future::poll_fn;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use crate::run_recovery::{
    BackfillJob, BackfillSettings, BackfillWorker, LiveLoad, StoredReadings,
};
use kyubi_core::TimeSpan;
use kyubi_core::{
    ChannelId, DataGap, DeviceId, LogId, LogReplay as _, Record, RecordRef, RunId, SeqId,
    TimestampMs,
};
use kyubi_history_contract::DedupeKey;
use kyubi_wal::WalReader;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

pub use crate::run_recovery::BackfillOutput;

/// The keys of the readings the sealing stage sealed lately, per channel.
#[derive(Debug)]
pub struct Recent {
    policy: kyubi_adapter_contract::configuration::RecoveryPolicy,
    keys: Mutex<HashMap<ChannelId, VecDeque<(RunId, DedupeKey)>>>,
}

impl Default for Recent {
    fn default() -> Self {
        Self::with_policy(crate::settings::bootstrap().recovery)
    }
}
impl Recent {
    /// Capture the host snapshot once; no settings access occurs per reading.
    pub fn with_policy(policy: kyubi_adapter_contract::configuration::RecoveryPolicy) -> Self {
        Self {
            policy,
            keys: Mutex::new(HashMap::new()),
        }
    }

    /// Remembers a sealed record, if it is a reading with a source time.
    pub fn note(&self, record: &Record) {
        let Ok(Some(reading)) = kyubi_observation_contract::latest(record) else {
            return;
        };
        let Some(key) = DedupeKey::of(&reading) else {
            return;
        };
        let mut keys = self.keys.lock().unwrap_or_else(PoisonError::into_inner);
        let queue = keys.entry(reading.channel.id()).or_default();
        if queue.len() >= self.policy.recent_per_channel.get() {
            queue.pop_front();
        }
        queue.push_back((reading.run, key));
    }

    fn keys_in_since(
        &self,
        channel: &ChannelId,
        span: TimeSpan,
        since: Option<SeqId>,
    ) -> HashSet<DedupeKey> {
        let keys = self.keys.lock().unwrap_or_else(PoisonError::into_inner);
        keys.get(channel)
            .into_iter()
            .flatten()
            .filter(|(epoch, key)| {
                since.is_none_or(|seq| epoch.get() >= seq.get()) && in_span(key.t_origin(), span)
            })
            .map(|(_, key)| key.clone())
            .collect()
    }
}

fn in_span(t: TimestampMs, span: TimeSpan) -> bool {
    t >= span.start && t < span.end
}

/// The time a record says it happened, for finding a place in the log.
fn record_time(record: &Record) -> Option<TimestampMs> {
    match record {
        Record::DataGap(gap) => Some(gap.detected_at),
        _ => kyubi_observation_contract::latest(record)
            .ok()
            .flatten()
            .map(|reading| reading.t_wall),
    }
}

/// The time of the first timed record at or after `seq`.
async fn first_time_at(reader: &WalReader, seq: SeqId, maximum: u32) -> Option<TimestampMs> {
    let mut replay = reader.replay(seq);
    let mut looked = 0_u32;
    while let Some(item) = poll_fn(|cx| replay.as_mut().poll_next(cx)).await {
        let envelope = item.ok()?;
        if let Some(t) = record_time(envelope.record()) {
            return Some(t);
        }
        looked += 1;
        if looked >= maximum {
            return None;
        }
    }
    None
}

/// The first id whose time is `target` or later (log order is time order, but for late backfilled
/// readings, which only make the answer earlier, never later).
async fn seq_from_time(reader: &WalReader, target: TimestampMs, maximum: u32) -> SeqId {
    let Some(head) = reader.head() else {
        return SeqId::FIRST;
    };
    let (mut lo, mut hi) = (1_u64, head.id().get());
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        let Ok(seq) = SeqId::new(mid) else { break };
        match first_time_at(reader, seq, maximum).await {
            Some(t) if t < target => lo = mid + 1,
            _ => hi = mid,
        }
    }
    SeqId::new(lo).unwrap_or(SeqId::FIRST)
}

/// What is stored for a channel: the durable log and the recent window.
#[derive(Clone)]
struct StoredWindow {
    reader: WalReader,
    recent: Arc<Recent>,
    since: Option<SeqId>,
}

impl StoredReadings for StoredWindow {
    async fn confirmed_keys(
        &self,
        candidates: &HashSet<(ChannelId, DedupeKey)>,
    ) -> HashSet<(ChannelId, DedupeKey)> {
        if candidates.is_empty() {
            return HashSet::new();
        }
        // Membership is bounded by the worker's admitted set. Do not materialize
        // unrelated history or use a cache eviction as proof of durability.
        let mut found = HashSet::new();
        let mut replay = self.reader.replay(self.since.unwrap_or(SeqId::FIRST));
        while let Some(item) = poll_fn(|cx| replay.as_mut().poll_next(cx)).await {
            let envelope = match item {
                Ok(envelope) => envelope,
                Err(error) => {
                    tracing::warn!(%error, "backfill: durable membership scan failed; pending keys retained");
                    return HashSet::new();
                }
            };
            if let Ok(Some(reading)) = kyubi_observation_contract::latest(envelope.record())
                && let Some(key) = DedupeKey::of(&reading)
            {
                let candidate = (reading.channel.id(), key);
                if candidates.contains(&candidate) {
                    found.insert(candidate);
                }
            }
        }
        found
    }

    async fn keys_in(&self, channel: &ChannelId, span: TimeSpan) -> HashSet<DedupeKey> {
        let mut found = self.recent.keys_in_since(channel, span, self.since);
        let from = seq_from_time(
            &self.reader,
            TimestampMs::new(span.start.get().saturating_sub(
                i64::try_from(self.recent.policy.read_slack_ms.get()).unwrap_or(i64::MAX),
            )),
            self.recent.policy.timestamp_probe_records.get(),
        )
        .await;
        let from = from.max(self.since.unwrap_or(SeqId::FIRST));
        let mut replay = self.reader.replay(from);
        while let Some(item) = poll_fn(|cx| replay.as_mut().poll_next(cx)).await {
            let envelope = match item {
                Ok(envelope) => envelope,
                Err(e) => {
                    tracing::warn!("backfill: cannot read the log for dedupe: {e}");
                    break;
                }
            };
            if let Ok(Some(reading)) = kyubi_observation_contract::latest(envelope.record())
                && reading.channel.id() == *channel
                && let Some(key) = DedupeKey::of(&reading)
                && in_span(key.t_origin(), span)
            {
                found.insert(key);
            }
        }
        found
    }
}

/// Pause recovery above the configured percentage of live-queue occupancy.
struct QueueLoad(mpsc::WeakSender<Record>, u32);

impl LiveLoad for QueueLoad {
    fn busy(&self) -> bool {
        self.0.upgrade().is_some_and(|s| {
            s.capacity() == 0
                || (s.max_capacity() - s.capacity()) as u128 * 100
                    > s.max_capacity() as u128 * u128::from(self.1)
        })
    }
}

/// The gaps in the raw log no `GapRecovery` closes yet, kept up to date by reading only what is
/// new each time.
struct Pending {
    policy: kyubi_adapter_contract::configuration::RecoveryPolicy,
    reader: WalReader,
    log: LogId,
    wanted: HashSet<ChannelId>,
    max_age: Duration,
    next: Option<SeqId>,
    open: BTreeMap<RecordRef, DataGap>,
    waiting: HashMap<ChannelId, Vec<RecordRef>>,
    since: Option<SeqId>,
}

impl Pending {
    async fn advance(&mut self, now: TimestampMs) {
        let from = match self.next {
            Some(from) => from,
            None => {
                let ago = i64::try_from(self.max_age.as_millis()).unwrap_or(i64::MAX);
                let oldest = now.get().saturating_sub(ago).saturating_sub(
                    i64::try_from(self.policy.read_slack_ms.get()).unwrap_or(i64::MAX),
                );
                seq_from_time(
                    &self.reader,
                    TimestampMs::new(oldest),
                    self.policy.timestamp_probe_records.get(),
                )
                .await
            }
        };
        let from = from.max(self.since.unwrap_or(SeqId::FIRST));
        let mut replay = self.reader.replay(from);
        let mut next = from;
        while let Some(item) = poll_fn(|cx| replay.as_mut().poll_next(cx)).await {
            let envelope = match item {
                Ok(envelope) => envelope,
                Err(e) => {
                    tracing::warn!("backfill: cannot read the log for open gaps: {e}");
                    break;
                }
            };
            let at = RecordRef {
                log: self.log.clone(),
                seq: envelope.id(),
            };
            match envelope.record() {
                Record::DataGap(gap) if self.wanted.contains(&gap.channel) => {
                    if matches!(
                        gap.cause,
                        kyubi_core::GapCause::Disconnected | kyubi_core::GapCause::Silence
                    ) {
                        self.waiting
                            .entry(gap.channel)
                            .or_default()
                            .push(at.clone());
                    }
                    self.open.insert(at, gap.clone());
                }
                Record::RawPayload(reading)
                    if reading.late.is_none()
                        && reading.source_quality.is_none_or(|quality| {
                            quality.class == kyubi_core::QualityClass::Good
                        }) =>
                {
                    // The sealed first returning value closes the outage window.
                    // Keep the original gap reference; heartbeats never create jobs.
                    if let Some(references) = self.waiting.remove(&reading.channel.id()) {
                        for at in references {
                            if let Some(gap) = self.open.get_mut(&at) {
                                gap.detected_at = gap.detected_at.max(reading.t_wall);
                            }
                        }
                    }
                }
                _ => {
                    if let Some(Ok(link)) = envelope.open::<kyubi_history_contract::GapRecovery>()
                        && let Some(gap) = self.open.remove(&link.gap)
                        && let Some(references) = self.waiting.get_mut(&gap.channel)
                    {
                        references.retain(|at| at != &link.gap);
                        if references.is_empty() {
                            self.waiting.remove(&gap.channel);
                        }
                    }
                }
            }
            if let Ok(after) = envelope.id().next() {
                next = after;
            }
        }
        self.next = Some(next);
    }
}

/// What one device's backfill task needs.
pub struct DeviceBackfill {
    /// The engine's wall clock, from the program.
    pub clock: crate::engine_ports::Clock,
    /// Earliest raw position in this endpoint origin scope; None preserves legacy history.
    pub since: Option<SeqId>,
    /// Independent history factory and the exact reviewed ownership scope.
    pub history: Arc<dyn kyubi_adapter_contract::adapter_capabilities::HistoryFactory>,
    pub definition: kyubi_adapter_contract::adapter_capabilities::SourceDefinition,
    /// Live connection evidence only; never a shared adapter session.
    pub state: Arc<crate::run_sources::DeviceState>,
    /// The device, for the log lines.
    pub device: DeviceId,
    /// The channels of the device.
    pub channels: HashSet<ChannelId>,
    /// The raw log's folder, read without its writer's lock.
    pub reader: WalReader,
    /// The raw log.
    pub log: LogId,
    /// This run.
    pub run: RunId,
    /// The sealing stage's recent window.
    pub recent: Arc<Recent>,
    /// The live queue, only to see how full it is.
    pub live: mpsc::WeakSender<Record>,
    /// The backfill channel into the sealing stage.
    pub out: mpsc::Sender<BackfillOutput>,
    /// Backfill settings.
    pub settings: BackfillSettings,
    /// Maximum chunks admitted for one gap before any plan vector allocation.
    pub plan_capacity: std::num::NonZeroUsize,
    /// Additional failed history attempts admitted per gap job.
    pub retry_limit: std::num::NonZeroU32,
}

// Separate reconnect settling from periodic scans: either interval may be shorter.
struct RecoverySchedule {
    next: tokio::time::Instant,
    settle: Duration,
    rescan: Duration,
}
impl RecoverySchedule {
    fn new(policy: kyubi_adapter_contract::configuration::RecoveryPolicy) -> Self {
        let settle = Duration::from_millis(policy.settle_ms.get());
        Self {
            next: tokio::time::Instant::now() + settle,
            settle,
            rescan: Duration::from_millis(policy.rescan_ms.get()),
        }
    }
    fn scanned(&mut self) {
        self.next = tokio::time::Instant::now() + self.rescan;
    }
    fn reconnected(&mut self) {
        self.next = tokio::time::Instant::now() + self.settle;
    }
    async fn wait(&self) {
        tokio::time::sleep_until(self.next).await;
    }
}

/// Runs one device's backfill until `stop`.
pub async fn run(b: DeviceBackfill, stop: CancellationToken) {
    let policy = b.recent.policy;
    let mut published = b.state.subscribe_link();
    while *published.borrow_and_update() != kyubi_adapter_contract::operations::LinkState::Up {
        tokio::select! {
            () = stop.cancelled() => return,
            changed = published.changed() => if changed.is_err() { return },
        }
    }
    let clock: Arc<dyn crate::run_recovery::Clock> =
        Arc::new(crate::run_history::ReceiveClock::new(b.clock.clone()));
    let channels = match b.definition.connection.declared_channels() {
        Ok(channels) => channels,
        Err(_) => {
            tracing::error!("history channel scope is invalid; recovery remains pending");
            return;
        }
    };
    let reader = crate::run_history::Reader::new(
        b.history,
        b.definition,
        b.run,
        clock.clone(),
        b.live.clone(),
        policy.live_busy_percent.get(),
    );
    let worker = BackfillWorker::new(
        reader,
        StoredWindow {
            reader: b.reader.clone(),
            recent: b.recent.clone(),
            since: b.since,
        },
        QueueLoad(b.live, policy.live_busy_percent.get()),
        channels,
        clock,
        b.run,
        b.settings,
        b.out,
        b.retry_limit,
    )
    .with_plan_capacity(b.plan_capacity);
    let (jobs, jobs_rx) = mpsc::channel::<BackfillJob>(policy.job_capacity.get());
    let worker = tokio::spawn(worker.run(jobs_rx, stop.clone()));
    let mut pending = Pending {
        policy,
        reader: b.reader,
        log: b.log,
        wanted: b.channels,
        max_age: b.settings.plan.max_age,
        next: None,
        open: BTreeMap::new(),
        waiting: HashMap::new(),
        since: b.since,
    };
    let mut sent: HashSet<RecordRef> = HashSet::new();
    let mut schedule = RecoverySchedule::new(policy);
    'schedule: loop {
        // Only while connected: the open gap of a running outage is not asked for.
        if *published.borrow() == kyubi_adapter_contract::operations::LinkState::Up
            && tokio::time::Instant::now() >= schedule.next
        {
            pending.advance(b.clock.now()).await;
            sent.retain(|at| pending.open.contains_key(at));
            let fresh: Vec<(RecordRef, DataGap)> = pending
                .open
                .iter()
                .filter(|(at, gap)| {
                    !sent.contains(*at)
                        && !pending
                            .waiting
                            .get(&gap.channel)
                            .is_some_and(|references| references.contains(*at))
                })
                .map(|(at, gap)| (at.clone(), gap.clone()))
                .collect();
            if !fresh.is_empty() {
                tracing::info!(device = %b.device, gaps = fresh.len(), "backfill: open gaps to recover");
            }
            for (at, gap) in fresh {
                sent.insert(at.clone());
                if !offer_job(&jobs, BackfillJob { at, gap }, &stop).await {
                    break 'schedule;
                }
            }
            schedule.scanned();
        }
        tokio::select! {
            () = stop.cancelled() => break,
            changed = published.changed() => {
                if changed.is_err() {
                    break;
                }
                schedule.reconnected();
            }
            () = schedule.wait(), if *published.borrow() == kyubi_adapter_contract::operations::LinkState::Up => {}
        }
    }
    drop(jobs);
    let _ = worker.await;
}

// Backpressure must never hide cancellation when an operator reduces queue capacity.
async fn offer_job(
    jobs: &mpsc::Sender<BackfillJob>,
    job: BackfillJob,
    stop: &CancellationToken,
) -> bool {
    tokio::select! {
        biased;
        () = stop.cancelled() => false,
        result = jobs.send(job) => result.is_ok(),
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use kyubi_core::testing::RecordingAlarms;
    use kyubi_core::{
        ChannelAddress, EdgeId, LateDelivery, LogStore as _, MonoNs, Payload, PayloadEncoding,
        RawReading, SourceChannel,
    };
    use kyubi_history_contract::{DedupeMatch, DedupeWindow};
    use kyubi_wal::{LogMode, Sealing, WalConfig, WalWriter};

    use super::*;

    const SKEW: Duration = Duration::from_millis(5);

    fn channel() -> SourceChannel {
        SourceChannel {
            device: DeviceId::new("plc").unwrap(),
            adapter: "fixture".into(),
            address: ChannelAddress::new("nsu=urn:x;s=A").unwrap(),
            encoding: PayloadEncoding::U32Be,
        }
    }

    fn reading(wall: i64, origin: i64, value: u32, late: Option<LateDelivery>) -> RawReading {
        RawReading {
            channel: channel(),
            payload: Payload::from(value.to_be_bytes().to_vec()),
            run: RunId::new(1),
            t_wall: TimestampMs::new(wall),
            t_mono: MonoNs::new(u64::try_from(wall).unwrap()),
            t_origin: Some(TimestampMs::new(origin)),
            source_id: None,
            source_quality: None,
            late,
        }
    }

    /// A raw log holding a live run with a gap and, after later live readings, one backfilled
    /// value: the log is not in source-time order. Dedupe looks at it through the stored window
    /// the `kyubi run` worker uses, for a history value near the live one at 510 000 ms.
    async fn window_near_live_value() -> (tempfile::TempDir, WalWriter<Sealing>, DedupeWindow) {
        let dir = tempfile::tempdir().unwrap();
        let log = LogId::raw(EdgeId::new("e").unwrap());
        let config = WalConfig::builder(
            dir.path(),
            log.clone(),
            LogMode::Sealing,
            Arc::new(RecordingAlarms::new()),
        )
        .plaintext("test fixture")
        .build()
        .unwrap();
        let mut wal = WalWriter::<Sealing>::open(config).await.unwrap();
        let gap_at = RecordRef {
            log,
            seq: SeqId::new(2).unwrap(),
        };
        wal.append(vec![
            Record::RawPayload(reading(500_000, 500_000, 1, None)),
            Record::DataGap(DataGap {
                channel: channel().id(),
                cause: kyubi_core::GapCause::Disconnected,
                last_seen: TimestampMs::new(500_000),
                detected_at: TimestampMs::new(505_000),
                lost: None,
            }),
            // Live again, the server's queued value first.
            Record::RawPayload(reading(530_000, 510_000, 7, None)),
            Record::RawPayload(reading(531_000, 531_000, 8, None)),
            // Backfill, late: source time inside the gap, sealed after the live values.
            Record::RawPayload(reading(
                540_000,
                520_000,
                9,
                Some(LateDelivery::Backfill { gap: gap_at }),
            )),
        ])
        .await
        .unwrap();
        let stored = StoredWindow {
            reader: wal.reader(),
            recent: Arc::new(Recent::default()),
            since: None,
        };
        let span = TimeSpan {
            start: TimestampMs::new(509_000),
            end: TimestampMs::new(521_000),
        };
        let keys = stored.keys_in(&channel().id(), span).await;
        // Only what lies in the span: the live 510 000 and the late 520 000.
        assert_eq!(keys.len(), 2, "{keys:?}");
        (dir, wal, keys.into_iter().collect())
    }

    fn history_key(origin: i64, value: u32) -> DedupeKey {
        DedupeKey::of(&reading(600_000, origin, value, None)).unwrap()
    }

    #[tokio::test(start_paused = true)]
    async fn reconnect_settling_and_periodic_scans_follow_their_own_configured_intervals() {
        for (settle_ms, rescan_ms) in [(20, 50), (50, 20)] {
            let mut policy = crate::settings::bootstrap().recovery;
            policy.settle_ms = std::num::NonZeroU64::new(settle_ms).unwrap();
            policy.rescan_ms = std::num::NonZeroU64::new(rescan_ms).unwrap();
            let mut schedule = RecoverySchedule::new(policy);
            let began = tokio::time::Instant::now();
            schedule.wait().await;
            assert_eq!(began.elapsed(), Duration::from_millis(settle_ms));
            schedule.scanned();
            assert!(
                tokio::time::timeout(Duration::from_millis(rescan_ms / 2), schedule.wait())
                    .await
                    .is_err()
            );
            schedule.wait().await;
            assert_eq!(
                began.elapsed(),
                Duration::from_millis(settle_ms + rescan_ms)
            );
            schedule.reconnected();
            schedule.wait().await;
            assert_eq!(
                began.elapsed(),
                Duration::from_millis(settle_ms + rescan_ms + settle_ms)
            );
        }
    }

    #[tokio::test]
    async fn a_full_configured_job_queue_remains_cancellable() {
        let (tx, _rx) = mpsc::channel(1);
        let job = BackfillJob {
            at: RecordRef {
                log: LogId::raw(EdgeId::new("queue-test").unwrap()),
                seq: SeqId::FIRST,
            },
            gap: DataGap {
                channel: channel().id(),
                cause: kyubi_core::GapCause::Disconnected,
                last_seen: TimestampMs::new(1),
                detected_at: TimestampMs::new(2),
                lost: None,
            },
        };
        tx.send(job.clone()).await.unwrap();
        let stop = CancellationToken::new();
        stop.cancel();
        assert!(
            !tokio::time::timeout(Duration::from_secs(1), offer_job(&tx, job, &stop))
                .await
                .unwrap()
        );
    }

    #[tokio::test]
    async fn small_configured_cache_preserves_disk_dedupe_and_live_load_uses_configured_threshold()
    {
        let (_dir, wal, _) = window_near_live_value().await;
        let mut policy = crate::settings::bootstrap().recovery;
        policy.recent_per_channel = std::num::NonZeroUsize::new(1).unwrap();
        policy.live_busy_percent = std::num::NonZeroU32::new(75).unwrap();
        let recent = Arc::new(Recent::with_policy(policy));
        recent.note(&Record::RawPayload(reading(600_000, 510_000, 7, None)));
        recent.note(&Record::RawPayload(reading(600_001, 520_000, 9, None)));
        assert_eq!(
            recent
                .keys
                .lock()
                .unwrap()
                .get(&channel().id())
                .unwrap()
                .len(),
            1
        );
        let stored = StoredWindow {
            reader: wal.reader(),
            recent,
            since: None,
        };
        let window: DedupeWindow = stored
            .keys_in(
                &channel().id(),
                TimeSpan {
                    start: TimestampMs::new(509_000),
                    end: TimestampMs::new(521_000),
                },
            )
            .await
            .into_iter()
            .collect();
        assert_eq!(
            window.classify(&history_key(510_000, 7), SKEW),
            DedupeMatch::Exact
        );
        let (tx, mut rx) = mpsc::channel::<Record>(4);
        let load = QueueLoad(tx.downgrade(), policy.live_busy_percent.get());
        for _ in 0..3 {
            tx.send(Record::RawPayload(reading(600_000, 510_000, 7, None)))
                .await
                .unwrap();
        }
        assert!(!load.busy());
        tx.send(Record::RawPayload(reading(600_000, 510_000, 7, None)))
            .await
            .unwrap();
        assert!(load.busy());
        assert!(
            QueueLoad(tx.downgrade(), 100).busy(),
            "full live queue always pauses recovery"
        );
        rx.recv().await.unwrap();
        assert!(!load.busy());
        wal.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_history_value_equal_to_a_stored_live_one_within_the_skew_is_a_duplicate() {
        let (_dir, wal, window) = window_near_live_value().await;
        // Same value, same source time: an exact duplicate (skipped, not counted in the link).
        assert_eq!(
            window.classify(&history_key(510_000, 7), SKEW),
            DedupeMatch::Exact
        );
        // Same value 3 ms away (history re-stamped it): a duplicate, the live copy kept; the
        // worker counts it as a skew duplicate.
        assert_eq!(
            window.classify(&history_key(510_003, 7), SKEW),
            DedupeMatch::WithinSkew
        );
        // The late value already backfilled is found too, though sealed out of time order.
        assert_eq!(
            window.classify(&history_key(520_000, 9), SKEW),
            DedupeMatch::Exact
        );
        // Beyond the skew it is a new value.
        assert_eq!(
            window.classify(&history_key(510_006, 7), SKEW),
            DedupeMatch::New
        );
        wal.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_different_history_value_within_the_skew_of_a_stored_live_one_is_a_conflict() {
        let (_dir, wal, window) = window_near_live_value().await;
        // A different value at the same source time, or 2 ms away: a conflict naming the stored
        // live value (the worker stores both and records the first in the link record).
        for origin in [510_000, 510_002] {
            assert_eq!(
                window.classify(&history_key(origin, 99), SKEW),
                DedupeMatch::Conflict {
                    origin: TimestampMs::new(510_000),
                    payload: Payload::from(7_u32.to_be_bytes().to_vec()),
                },
                "at {origin}"
            );
        }
        wal.close().await.unwrap();
    }
    #[tokio::test]
    async fn endpoint_scope_excludes_old_disk_and_recent_dedupe_keys() {
        let (_dir, wal, _) = window_near_live_value().await;
        let recent = Arc::new(Recent::default());
        let stored = StoredWindow {
            reader: wal.reader(),
            recent,
            since: Some(SeqId::new(5).unwrap()),
        };
        let keys = stored
            .keys_in(
                &channel().id(),
                TimeSpan {
                    start: TimestampMs::new(509_000),
                    end: TimestampMs::new(521_000),
                },
            )
            .await;
        assert_eq!(keys.len(), 1);
        assert!(keys.contains(&history_key(520_000, 9)));
        let candidates = [
            (channel().id(), history_key(510_000, 7)),
            (channel().id(), history_key(520_000, 9)),
            (channel().id(), history_key(599_000, 99)),
        ]
        .into();
        let confirmed = stored.confirmed_keys(&candidates).await;
        assert_eq!(
            confirmed,
            [(channel().id(), history_key(520_000, 9))].into(),
            "only durable keys from this endpoint epoch"
        );
        assert_eq!(stored.reader.head().unwrap().id().get(), 5);
        let recent = Recent::default();
        let mut row = reading(600_000, 510_000, 7, None);
        row.run = RunId::new(3);
        recent.note(&Record::RawPayload(row));
        assert!(
            recent
                .keys_in_since(
                    &channel().id(),
                    TimeSpan {
                        start: TimestampMs::new(509_000),
                        end: TimestampMs::new(521_000)
                    },
                    Some(SeqId::new(5).unwrap())
                )
                .is_empty()
        );
        wal.close().await.unwrap();
    }

    #[tokio::test]
    async fn damaged_membership_scan_never_prunes_from_a_partial_answer() {
        let (dir, mut wal, _) = window_near_live_value().await;
        const MARKER: u32 = 0x5a8c39d1;
        wal.append(vec![Record::RawPayload(reading(
            550_000, 550_000, MARKER, None,
        ))])
        .await
        .unwrap();
        let stored = StoredWindow {
            reader: wal.reader(),
            recent: Arc::new(Recent::default()),
            since: None,
        };
        let candidates = [(channel().id(), history_key(510_000, 7))].into();
        assert_eq!(stored.confirmed_keys(&candidates).await, candidates);
        // This is our disposable fixture only. Locate its unique payload instead
        // of duplicating the WAL's private byte offsets or changing a real log.
        let path = dir
            .path()
            .join(kyubi_wal::names::segment_file_name(SeqId::FIRST));
        let original = std::fs::read(&path).unwrap();
        let marker = MARKER.to_be_bytes();
        let positions: Vec<_> = original
            .windows(marker.len())
            .enumerate()
            .filter_map(|(at, bytes)| (bytes == marker).then_some(at))
            .collect();
        assert_eq!(positions.len(), 1);
        let mut damaged = original.clone();
        damaged[positions[0]] ^= 1;
        std::fs::write(&path, damaged).unwrap();
        assert!(
            stored.confirmed_keys(&candidates).await.is_empty(),
            "even a key found before the damaged record must be retained on scan failure"
        );
        std::fs::write(&path, original).unwrap();
        assert_eq!(stored.confirmed_keys(&candidates).await, candidates);
        wal.close().await.unwrap();
    }
    #[tokio::test]
    async fn an_outage_is_one_history_job_through_the_first_sealed_good_reading() {
        let directory = tempfile::tempdir().unwrap();
        let log = LogId::raw(EdgeId::new("history-outage").unwrap());
        let config = WalConfig::builder(
            directory.path(),
            log.clone(),
            LogMode::Sealing,
            Arc::new(RecordingAlarms::new()),
        )
        .plaintext("test fixture")
        .build()
        .unwrap();
        let mut writer = WalWriter::<Sealing>::open(config).await.unwrap();
        let gap = DataGap {
            channel: channel().id(),
            cause: kyubi_core::GapCause::Disconnected,
            last_seen: TimestampMs::new(100),
            detected_at: TimestampMs::new(200),
            lost: None,
        };
        writer
            .append(vec![Record::DataGap(gap.clone())])
            .await
            .unwrap();
        let mut pending = Pending {
            policy: kyubi_adapter_contract::configuration::RecoveryPolicy::default(),
            reader: writer.reader(),
            log,
            wanted: HashSet::from([channel().id()]),
            max_age: Duration::from_secs(3600),
            next: Some(SeqId::FIRST),
            open: BTreeMap::new(),
            waiting: HashMap::new(),
            since: None,
        };
        pending.advance(TimestampMs::new(500)).await;
        assert_eq!(
            pending.waiting.len(),
            1,
            "no job while the channel is still down"
        );
        let mut bad = reading(600, 600, 1, None);
        bad.source_quality = Some(kyubi_core::SourceQuality {
            class: kyubi_core::QualityClass::Bad,
            native: Some(0),
        });
        writer.append(vec![Record::RawPayload(bad)]).await.unwrap();
        pending.advance(TimestampMs::new(700)).await;
        assert_eq!(
            pending.waiting.len(),
            1,
            "bad readings cannot close an outage"
        );
        writer
            .append(vec![Record::RawPayload(reading(
                800,
                800,
                2,
                Some(LateDelivery::Backfill {
                    gap: RecordRef {
                        log: pending.log.clone(),
                        seq: SeqId::FIRST,
                    },
                }),
            ))])
            .await
            .unwrap();
        pending.advance(TimestampMs::new(900)).await;
        assert_eq!(
            pending.waiting.len(),
            1,
            "historical deliveries cannot close a live outage"
        );
        writer
            .append(vec![
                Record::RawPayload(reading(1000, 1000, 2, None)),
                Record::RawPayload(reading(1100, 1100, 3, None)),
            ])
            .await
            .unwrap();
        pending.advance(TimestampMs::new(1200)).await;
        assert!(pending.waiting.is_empty());
        assert_eq!(pending.open.len(), 1);
        let (reference, job) = pending.open.first_key_value().unwrap();
        assert_eq!(reference.seq, SeqId::FIRST);
        assert_eq!(job.last_seen, gap.last_seen);
        assert_eq!(
            job.detected_at,
            TimestampMs::new(1000),
            "the first good reading closes the whole interval once"
        );
        writer.close().await.unwrap();
    }
    #[tokio::test]
    async fn reporting_recovery_finds_exact_last_observation_after_disk_reopen_without_guessing_keys()
     {
        for compression in [None, Some(3)] {
            let dir = tempfile::tempdir().unwrap();
            let config = WalConfig::builder(
                dir.path(),
                LogId::raw(EdgeId::new("fixture").unwrap()),
                LogMode::Sealing,
                Arc::new(RecordingAlarms::new()),
            )
            .plaintext("disposable recovery fixture")
            .compression(compression)
            .build()
            .unwrap();
            let mut wal = WalWriter::<Sealing>::open(config.clone()).await.unwrap();
            let receipt =
                kyubi_observation_contract::testing::receipt(reading(200, 200, 2, None), 5);
            let record = Record::of(&receipt).unwrap();
            wal.append(vec![
                Record::RawPayload(reading(100, 100, 1, None)),
                record.clone(),
            ])
            .await
            .unwrap();
            wal.close().await.unwrap();
            let span = TimeSpan {
                start: TimestampMs::new(199),
                end: TimestampMs::new(201),
            };
            let key = history_key(200, 2);
            let recent = Arc::new(Recent::default());
            assert!(recent.keys_in_since(&channel().id(), span, None).is_empty());
            let stored = StoredWindow {
                reader: WalReader::open_detached(config).unwrap(),
                recent: recent.clone(),
                since: None,
            };
            assert_eq!(
                stored.keys_in(&channel().id(), span).await,
                HashSet::from([key.clone()])
            );
            let last = (channel().id(), key.clone());
            let not_retained = (channel().id(), history_key(150, 2));
            let candidates = HashSet::from([last.clone(), not_retained]);
            assert_eq!(
                stored.confirmed_keys(&candidates).await,
                HashSet::from([last])
            );
            assert_eq!(record_time(&record), Some(TimestampMs::new(200)));
            recent.note(&record);
            assert_eq!(
                recent.keys_in_since(&channel().id(), span, None),
                HashSet::from([key])
            );
        }
    }
}
