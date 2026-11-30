//! The backfill worker: one per device (ADR 0015, "How it runs").
//!
//! It takes gaps to recover as jobs, asks the core planner what to do,
//! reads the missing values from the server's history in the planner's
//! chunks, and hands the adapter's sealing stage late `Backfill` readings
//! followed by one `GapRecovery` record per gap. It never touches the live
//! path: it has its own bounded output channel, one request at a time, a
//! request rate limit, and it pauses while the live queue is busy.
//!
//! The sealing stage must seal [`BackfillOutput`]s in the order received:
//! values first, the link after them (store first).

use std::collections::{HashMap, HashSet, VecDeque};
use std::future::Future;
use std::num::{NonZeroU32, NonZeroU64, NonZeroUsize};
use std::sync::Arc;
use std::time::Duration;

use kyubi_core::TimeSpan;
use kyubi_core::{
    ChannelId, DataGap, LateDelivery, RawReading, RecordRef, RunId, SourceChannel, TimestampMs,
};
use kyubi_history_contract::{
    BackfillConfig, BackfillPlan, ConflictExample, DedupeKey, DedupeMatch, DedupeSummary,
    DedupeWindow, GapRecovery, HistorySupport, NotRecoverableReason, PartialReason,
    RecoveredValues, RecoveryOutcome, link_outcome, plan_backfill, plan_backfill_bounded,
};
use opcua::sync::RwLock;
use opcua::types::{ContextOwned, DataValue, NodeId};
use tokio::sync::mpsc;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::history::{HistoryEnd, HistoryError, RawHistory, RawHistoryQuery};
use super::mapping::{Received, map_data_value};
use super::session::ReadOnlySession;
use crate::clock::Clock;

/// Reads raw history. The session in production, a fake in tests.
pub trait HistoryReader: Send + Sync {
    /// One raw history read, following continuation points. Ends soon after
    /// `query.stop` fires, with [`HistoryError::Stopped`], having released
    /// the continuation point it held.
    fn read(
        &self,
        query: &RawHistoryQuery,
    ) -> impl Future<Output = Result<RawHistory, HistoryError>> + Send;
}

impl HistoryReader for ReadOnlySession {
    async fn read(&self, query: &RawHistoryQuery) -> Result<RawHistory, HistoryError> {
        self.history_read_raw(query).await
    }
}

/// The readings already stored for a channel, for dedupe.
pub trait StoredReadings: Send + Sync {
    /// Keys of the stored readings of `channel` whose source time lies in
    /// `span`. Bounded by the span, which is one chunk.
    fn keys_in(
        &self,
        channel: &ChannelId,
        span: TimeSpan,
    ) -> impl Future<Output = HashSet<DedupeKey>> + Send;

    /// Confirm only members of the bounded candidate set from durable evidence.
    /// An implementation without this capability conservatively retains all keys.
    /// Errors/partial scans must not infer confirmation. This bulk lookup runs
    /// at admission pressure; it never loads settings or acknowledges delivery.
    fn confirmed_keys(
        &self,
        _candidates: &HashSet<(ChannelId, DedupeKey)>,
    ) -> impl Future<Output = HashSet<(ChannelId, DedupeKey)>> + Send {
        async { HashSet::new() }
    }
}

/// How busy the live path is.
pub trait LiveLoad: Send + Sync {
    /// True when the host requests that history yield to the live path.
    fn busy(&self) -> bool;
}

/// Which history support the source detected for a channel.
pub trait HistorySupportLookup: Send + Sync {
    /// The detected support; `Unknown` until read.
    fn support(&self, channel: &ChannelId) -> HistorySupport;
}

/// What the worker hands to the sealing stage.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BackfillOutput {
    /// A recovered value, marked late (source = backfill).
    Value(Box<RawReading>),
    /// The link record that closes a gap; sealed after its values.
    Link(GapRecovery),
}

/// A gap to recover: its record and the gap itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackfillJob {
    /// Where the `DataGap` is sealed.
    pub at: RecordRef,
    /// The gap.
    pub gap: DataGap,
}

/// A channel the worker can read: how to address it and how to store it.
#[derive(Debug, Clone)]
pub struct BackfillChannel {
    /// The channel as the live path stores it.
    pub channel: SourceChannel,
    /// Its node on the server.
    pub node: NodeId,
}

/// The worker's settings (ADR 0015, decision 7).
#[derive(Debug, Clone, Copy)]
pub struct BackfillSettings {
    /// Planner settings: `max_age`, `skew_margin`, chunk span.
    pub plan: BackfillConfig,
    /// Values per `HistoryRead` request.
    pub chunk_values: NonZeroU32,
    /// At most this many requests per second, continuation requests included.
    pub max_requests_per_s: NonZeroU32,
    /// Stop reading one chunk at this many values (`CutShort`).
    pub max_values_per_chunk: NonZeroUsize,
    /// Wait before each bounded retry of a failed read, and before asking again
    /// while support is unknown.
    pub retry_after: Duration,
    /// History values with the same payload as a stored one up to this far
    /// away in source time are duplicates; a different payload that close is
    /// a conflict (`dedupe_skew_ms`, ADR 0015).
    pub dedupe_skew: Duration,
    /// How often to look at the live queue while paused.
    pub pause_poll: Duration,
    /// One request.
    pub request_timeout: Duration,
    /// One chunk read, all requests.
    pub overall_timeout: Duration,
    /// Maximum cross-chunk keys retained pending durable confirmation.
    pub emitted_key_capacity: NonZeroUsize,
}

impl Default for BackfillSettings {
    fn default() -> Self {
        super::HistoryReadPolicy::default().settings(
            BackfillConfig::default(),
            kyubi_history_contract::DEFAULT_DEDUPE_SKEW,
        )
    }
}

/// A job in progress: what is done, and what to do next.
struct Running {
    job: BackfillJob,
    chunks: Vec<TimeSpan>,
    next_chunk: usize,
    reasons: Vec<PartialReason>,
    recovered: Option<RecoveredValues>,
    /// What dedupe saw so far, across chunks and the retry (ADR 0002, amendment 8).
    dedupe: DedupeSummary,
    /// Keys sealed from the chunk a failed read was cut off in; the retry
    /// reads that chunk again from its start.
    sealed_in_chunk: HashSet<DedupeKey>,
    retries: u32,
}

enum Work {
    /// Not planned yet (or support was unknown at the last look).
    Plan(BackfillJob),
    /// Planned; continue from `next_chunk`.
    Resume(Box<Running>),
}

/// The worker. Build it, then [`BackfillWorker::run`] it on its own task.
pub struct BackfillWorker<H, S, W, L> {
    history: H,
    support: S,
    stored: W,
    live: L,
    channels: HashMap<ChannelId, BackfillChannel>,
    clock: Arc<dyn Clock>,
    run: RunId,
    context: Arc<RwLock<ContextOwned>>,
    settings: BackfillSettings,
    plan_capacity: Option<NonZeroUsize>,
    retry_limit: NonZeroU32,
    out: mpsc::Sender<BackfillOutput>,
    last_request: Option<Instant>,
    /// Keys already handed to the sealing stage by earlier jobs: they may
    /// not be in the log yet when the next job looks.
    emitted: Emitted,
    /// Shutdown, as given to [`BackfillWorker::run`].
    stop: CancellationToken,
}

/// Keys handed over but not yet confirmed durable. Never evict by age/count.
#[derive(Default)]
struct Emitted {
    keys: HashSet<(ChannelId, DedupeKey)>,
}

impl Emitted {
    fn insert(&mut self, channel: ChannelId, key: DedupeKey) {
        self.keys.insert((channel, key));
    }

    fn in_span<'a>(
        &'a self,
        channel: &'a ChannelId,
        span: TimeSpan,
    ) -> impl Iterator<Item = &'a DedupeKey> {
        self.keys
            .iter()
            .filter(move |(c, k)| {
                c == channel && k.t_origin() >= span.start && k.t_origin() < span.end
            })
            .map(|(_, k)| k)
    }
}

/// Stop working: shutdown, or the output channel closed. A job cut off by it
/// has no link record, so its gap stays pending for the next run.
#[derive(Debug)]
struct Halt;

impl<H, S, W, L> BackfillWorker<H, S, W, L>
where
    H: HistoryReader,
    S: HistorySupportLookup,
    W: StoredReadings,
    L: LiveLoad,
{
    /// A worker for one device. `out` is its own bounded channel into the
    /// sealing stage, never the live one.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        history: H,
        support: S,
        stored: W,
        live: L,
        channels: impl IntoIterator<Item = BackfillChannel>,
        clock: Arc<dyn Clock>,
        run: RunId,
        context: Arc<RwLock<ContextOwned>>,
        settings: BackfillSettings,
        out: mpsc::Sender<BackfillOutput>,
    ) -> Self {
        let channels = channels.into_iter().map(|c| (c.channel.id(), c)).collect();
        Self {
            history,
            support,
            stored,
            live,
            channels,
            clock,
            run,
            context,
            settings,
            plan_capacity: None,
            retry_limit: super::ReadLimits::default().history_retry_count,
            out,
            last_request: None,
            emitted: Emitted::default(),
            stop: CancellationToken::new(),
        }
    }

    /// Apply a host allocation budget. Existing constructor callers retain their API.
    pub fn with_plan_capacity(mut self, limit: NonZeroUsize) -> Self {
        self.plan_capacity = Some(limit);
        self
    }
    /// Additional failed-read attempts per gap job; admission waits do not spend them.
    pub fn with_retry_limit(mut self, limit: NonZeroU32) -> Self {
        self.retry_limit = limit;
        self
    }

    /// Works through `jobs` one at a time until `cancel` fires, or the job
    /// channel is closed and nothing is waiting for a retry.
    ///
    /// On `cancel` mid-job the history read in flight is stopped (its
    /// continuation point released), nothing more is handed over, and no
    /// link record is sent: the gap stays pending and the next run reads it
    /// again (dedupe skips what was already sealed).
    pub async fn run(mut self, mut jobs: mpsc::Receiver<BackfillJob>, cancel: CancellationToken) {
        self.stop = cancel.clone();
        let mut later: VecDeque<(Instant, Work)> = VecDeque::new();
        let mut open = true;
        loop {
            if !open && later.is_empty() {
                return;
            }
            let due = later.iter().position(|(at, _)| *at <= Instant::now());
            let work = if let Some(i) = due {
                later.remove(i).map(|(_, w)| w)
            } else {
                let wake = later.iter().map(|(at, _)| *at).min();
                tokio::select! {
                    () = cancel.cancelled() => return,
                    job = jobs.recv(), if open => match job {
                        Some(job) => Some(Work::Plan(job)),
                        None => {
                            open = false;
                            None
                        }
                    },
                    () = sleep_until_opt(wake) => None,
                }
            };
            let Some(work) = work else { continue };
            // Not raced with `cancel`: the job sees the stop itself, so the
            // read in flight can release its continuation point.
            match self.work(work).await {
                Ok(Some((wait, work))) => later.push_back((Instant::now() + wait, work)),
                Ok(None) => {}
                Err(Halt) => return,
            }
            if cancel.is_cancelled() {
                return;
            }
        }
    }

    /// Does one job until it is closed or must wait.
    async fn work(&mut self, work: Work) -> Result<Option<(Duration, Work)>, Halt> {
        let mut running = match work {
            Work::Resume(running) => *running,
            Work::Plan(job) => {
                if !self.channels.contains_key(&job.gap.channel) {
                    tracing::warn!(channel = %job.gap.channel, "backfill: gap of a channel this device no longer has; left pending");
                    return Ok(None);
                }
                let support = self.support.support(&job.gap.channel);
                let now = self.clock.wall();
                let plan = match self.plan_capacity {
                    Some(limit) => match plan_backfill_bounded(
                        &job.gap,
                        support,
                        now,
                        &self.settings.plan,
                        limit,
                    ) {
                        Ok(plan) => plan,
                        Err(error) => {
                            tracing::warn!(gap=%job.at.seq,%error,"backfill plan exceeds allocation budget; gap remains pending; review policy and restart to reconsider");
                            return Ok(None);
                        }
                    },
                    None => plan_backfill(&job.gap, support, now, &self.settings.plan),
                };
                match plan {
                    BackfillPlan::Close(reason) => {
                        self.link(&job, None, RecoveryOutcome::NotRecoverable(reason), None)
                            .await?;
                        return Ok(None);
                    }
                    BackfillPlan::Defer => {
                        return Ok(Some((self.settings.retry_after, Work::Plan(job))));
                    }
                    BackfillPlan::Recover(chunks) => Running {
                        job,
                        chunks,
                        next_chunk: 0,
                        reasons: Vec::new(),
                        recovered: None,
                        dedupe: DedupeSummary::default(),
                        sealed_in_chunk: HashSet::new(),
                        retries: 0,
                    },
                }
            }
        };
        let Some(target) = self.channels.get(&running.job.gap.channel).cloned() else {
            return Ok(None);
        };
        let mut failure: Option<PartialReason> = None;
        while running.next_chunk < running.chunks.len() {
            let span = running.chunks[running.next_chunk];
            match self.read_chunk(&mut running, &target, span).await? {
                ChunkResult::Done(None) => {}
                ChunkResult::Done(Some(reason)) => running.reasons.push(reason),
                ChunkResult::Unsupported if running.recovered.is_none() => {
                    let outcome = RecoveryOutcome::NotRecoverable(NotRecoverableReason::NoHistory);
                    self.link(&running.job, None, outcome, None).await?;
                    return Ok(None);
                }
                ChunkResult::Unsupported => {
                    failure = Some(PartialReason::Failed);
                    break;
                }
                ChunkResult::Failed(reason) => {
                    failure = Some(reason);
                    break;
                }
            }
            running.sealed_in_chunk.clear();
            running.next_chunk += 1;
        }
        if let Some(reason) = failure {
            if running.retries < self.retry_limit.get() {
                running.retries += 1;
                tracing::warn!(device_gap = %running.job.at.seq, ?reason, attempt = running.retries, "backfill read failed; bounded retry pending");
                return Ok(Some((
                    self.settings.retry_after,
                    Work::Resume(Box::new(running)),
                )));
            }
            running.reasons.push(reason);
        }
        let outcome = link_outcome(&running.reasons);
        let dedupe = Some(std::mem::take(&mut running.dedupe));
        self.link(&running.job, running.recovered, outcome, dedupe)
            .await?;
        Ok(None)
    }

    /// Reads one chunk and seals what is new. Values of an interrupted read
    /// are kept; the failure is reported for the retry.
    async fn read_chunk(
        &mut self,
        running: &mut Running,
        target: &BackfillChannel,
        span: TimeSpan,
    ) -> Result<ChunkResult, Halt> {
        self.wait_for_capacity(&running.job.at).await?;
        self.wait_turn().await?;
        let query = RawHistoryQuery {
            node: target.node.clone(),
            start: span.start,
            end: span.end,
            chunk_values: self.settings.chunk_values,
            max_values: self.settings.max_values_per_chunk,
            request_timeout: self.settings.request_timeout,
            overall_timeout: self.settings.overall_timeout,
            min_interval: self.min_interval(),
            stop: self.stop.clone(),
        };
        let answer = self.history.read(&query).await;
        self.last_request = Some(Instant::now());
        // Shutdown: nothing of this read is handed over, and no link follows.
        if self.stop.is_cancelled() || matches!(answer, Err(HistoryError::Stopped)) {
            return Err(Halt);
        }
        let (values, result) = match answer {
            Ok(RawHistory { values, end }) => {
                let result = match end {
                    HistoryEnd::Complete => ChunkResult::Done(None),
                    HistoryEnd::Truncated => ChunkResult::Done(Some(PartialReason::CutShort)),
                    HistoryEnd::Interrupted(e) => ChunkResult::Failed(reason_of(&e)),
                };
                (values, result)
            }
            Err(HistoryError::NotSupported { .. }) => (Vec::new(), ChunkResult::Unsupported),
            Err(e) => (Vec::new(), ChunkResult::Failed(reason_of(&e))),
        };
        // What is already there, a skew beyond the chunk each side, so a
        // value at the chunk's edge still meets its neighbour.
        let skew = self.settings.dedupe_skew;
        let skew_ms = i64::try_from(skew.as_millis()).unwrap_or(i64::MAX);
        let near = TimeSpan {
            start: TimestampMs::new(span.start.get().saturating_sub(skew_ms)),
            end: TimestampMs::new(span.end.get().saturating_add(skew_ms)),
        };
        let channel = target.channel.id();
        let mut window: DedupeWindow = self
            .stored
            .keys_in(&channel, near)
            .await
            .into_iter()
            .collect();
        for key in running
            .sealed_in_chunk
            .iter()
            .chain(self.emitted.in_span(&channel, near))
        {
            window.insert(key.clone());
        }
        let mut skipped = 0_u64;
        let mut conflicts = 0_u64;
        for value in &values {
            let Some(reading) = self.map(value, target, &running.job.at) else {
                continue;
            };
            if let Some(key) = DedupeKey::of(&reading) {
                let origin = key.t_origin();
                match window.classify(&key, skew) {
                    DedupeMatch::Exact => {
                        skipped += 1;
                        continue;
                    }
                    // Same value a few ms away (a server that rounds or
                    // re-stamps): a duplicate; the live copy is kept.
                    DedupeMatch::WithinSkew => {
                        skipped += 1;
                        running.dedupe.skew_duplicates += 1;
                        continue;
                    }
                    // A different value within the skew: both are stored,
                    // and the conflict is counted, the first one kept in
                    // the link record (decision 3). Never dropped.
                    DedupeMatch::Conflict {
                        origin: stored_origin,
                        payload: stored,
                    } => {
                        conflicts += 1;
                        tracing::warn!(
                            channel = %channel,
                            t_origin = origin.get(),
                            stored_origin = stored_origin.get(),
                            "backfill: history holds a different value within the dedupe skew of one already stored; both kept"
                        );
                        running.dedupe.note_conflict(|| ConflictExample {
                            channel,
                            encoding: target.channel.encoding,
                            stored_origin,
                            stored,
                            recovered_origin: origin,
                            recovered: reading.payload.clone(),
                        });
                    }
                    DedupeMatch::New => {}
                }
                // Keep the bounded, already-read page while waiting. Re-reading
                // could lose an observed value if server history expires meanwhile.
                self.wait_for_capacity(&running.job.at).await?;
                window.insert(key.clone());
                self.emitted.insert(channel, key.clone());
                running.sealed_in_chunk.insert(key);
            }
            let origin = reading.t_origin;
            self.send(BackfillOutput::Value(Box::new(reading))).await?;
            note_recovered(&mut running.recovered, origin);
        }
        if skipped > 0 || conflicts > 0 {
            tracing::info!(
                skipped,
                conflicts,
                "backfill: duplicates of stored readings skipped"
            );
        }
        Ok(result)
    }

    fn map(
        &self,
        value: &DataValue,
        target: &BackfillChannel,
        gap: &RecordRef,
    ) -> Option<RawReading> {
        let received = Received {
            run: self.run,
            t_wall: self.clock.wall(),
            t_mono: self.clock.mono(),
        };
        let mapped = {
            let context = self.context.read();
            map_data_value(value, &target.channel, received, &context.context())
        };
        match mapped {
            Ok(mapped) => {
                let mut reading = mapped.reading;
                reading.late = Some(LateDelivery::Backfill { gap: gap.clone() });
                Some(reading)
            }
            Err(e) => {
                tracing::warn!(error = %e, "backfill: a history value could not be encoded; skipped");
                None
            }
        }
    }

    async fn link(
        &self,
        job: &BackfillJob,
        recovered: Option<RecoveredValues>,
        outcome: RecoveryOutcome,
        dedupe: Option<DedupeSummary>,
    ) -> Result<(), Halt> {
        tracing::info!(gap = %job.at.seq, ?outcome, recovered = recovered.map(|r| r.count.get()), conflicts = dedupe.as_ref().map(DedupeSummary::conflict_count), "backfill: gap closed");
        self.send(BackfillOutput::Link(GapRecovery {
            gap: job.at.clone(),
            recovered,
            outcome,
            dedupe,
        }))
        .await
    }

    async fn wait_for_capacity(&mut self, gap: &RecordRef) -> Result<(), Halt> {
        let mut warned = false;
        while self.emitted.keys.len() >= self.settings.emitted_key_capacity.get() {
            let confirmed = tokio::select! {
                biased;
                () = self.stop.cancelled() => return Err(Halt),
                () = self.out.closed() => return Err(Halt),
                confirmed = self.stored.confirmed_keys(&self.emitted.keys) => confirmed,
            };
            self.emitted.keys.retain(|key| !confirmed.contains(key));
            if self.emitted.keys.len() >= self.settings.emitted_key_capacity.get() {
                if !warned {
                    tracing::warn!(gap = %gap.seq, capacity = self.settings.emitted_key_capacity.get(), "backfill pending-key budget reached; waiting for durable confirmation, gap remains open");
                    warned = true;
                }
                tokio::select! {
                    biased;
                    () = self.stop.cancelled() => return Err(Halt),
                    () = self.out.closed() => return Err(Halt),
                    () = tokio::time::sleep(self.settings.pause_poll) => {}
                }
            }
        }
        Ok(())
    }

    /// Hands `output` to the sealing stage, unless shutdown comes first.
    async fn send(&self, output: BackfillOutput) -> Result<(), Halt> {
        tokio::select! {
            biased;
            () = self.stop.cancelled() => Err(Halt),
            sent = self.out.send(output) => sent.map_err(|_| Halt),
        }
    }

    fn min_interval(&self) -> Duration {
        Duration::from_secs(1) / self.settings.max_requests_per_s.get()
    }

    /// Live first: waits while the live queue is busy, then until the rate
    /// limit allows the next request. Ends early on shutdown.
    async fn wait_turn(&self) -> Result<(), Halt> {
        let wait = async {
            while self.live.busy() {
                tokio::time::sleep(self.settings.pause_poll).await;
            }
            if let Some(last) = self.last_request {
                tokio::time::sleep_until(last + self.min_interval()).await;
            }
        };
        tokio::select! {
            biased;
            () = self.stop.cancelled() => Err(Halt),
            () = wait => Ok(()),
        }
    }
}

enum ChunkResult {
    /// Read to the end (`None`) or cut short.
    Done(Option<PartialReason>),
    Unsupported,
    Failed(PartialReason),
}

fn reason_of(error: &HistoryError) -> PartialReason {
    match error {
        HistoryError::Bad { .. } => PartialReason::BadResult,
        _ => PartialReason::Failed,
    }
}

fn note_recovered(recovered: &mut Option<RecoveredValues>, origin: Option<TimestampMs>) {
    let origin = origin.unwrap_or(TimestampMs::new(0));
    *recovered = Some(match recovered.take() {
        None => RecoveredValues {
            count: NonZeroU64::MIN,
            first_origin: origin,
            last_origin: origin,
        },
        Some(r) => RecoveredValues {
            count: r.count.saturating_add(1),
            first_origin: r.first_origin.min(origin),
            last_origin: r.last_origin.max(origin),
        },
    });
}

async fn sleep_until_opt(at: Option<Instant>) {
    match at {
        Some(at) => tokio::time::sleep_until(at).await,
        None => std::future::pending().await,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, Ordering};

    use kyubi_core::{ChannelAddress, DeviceId, EdgeId, LogId, MonoNs, PayloadEncoding, SeqId};
    use opcua::types::{DateTime, StatusCode, Variant};

    use super::*;

    fn secs(s: i64) -> TimestampMs {
        TimestampMs::new(s * 1000)
    }

    fn source_channel() -> SourceChannel {
        SourceChannel {
            device: DeviceId::new("plc1").unwrap(),
            adapter: "opcua".into(),
            address: ChannelAddress::new("ns=2;s=A").unwrap(),
            encoding: PayloadEncoding::F32Be,
        }
    }

    fn gap_at() -> RecordRef {
        RecordRef {
            log: LogId::raw(EdgeId::new("e1").unwrap()),
            seq: SeqId::new(7).unwrap(),
        }
    }

    fn job(cause: kyubi_core::GapCause) -> BackfillJob {
        BackfillJob {
            at: gap_at(),
            gap: DataGap {
                channel: source_channel().id(),
                cause,
                last_seen: secs(500),
                detected_at: secs(600),
                lost: None,
            },
        }
    }

    /// A value `n` stamped at `at` seconds of source time.
    fn value(at: i64, n: f32) -> DataValue {
        value_ms(at * 1000, n)
    }

    /// A value `n` stamped at `ms` milliseconds of source time.
    fn value_ms(ms: i64, n: f32) -> DataValue {
        let ticks = (ms + 11_644_473_600_000) * 10_000;
        DataValue {
            value: Some(Variant::from(n)),
            status: Some(StatusCode::Good),
            source_timestamp: Some(DateTime::from(ticks)),
            ..Default::default()
        }
    }

    fn history(values: Vec<DataValue>, end: HistoryEnd) -> Result<RawHistory, HistoryError> {
        Ok(RawHistory { values, end })
    }

    fn io_error() -> HistoryError {
        HistoryError::TimedOut {
            after: Duration::from_secs(1),
        }
    }

    struct FixedClock;

    impl Clock for FixedClock {
        fn wall(&self) -> TimestampMs {
            secs(700)
        }

        fn mono(&self) -> MonoNs {
            MonoNs::new(1)
        }
    }

    #[derive(Clone, Default)]
    struct FakeHistory {
        answers: Arc<Mutex<VecDeque<Result<RawHistory, HistoryError>>>>,
        calls: Arc<Mutex<Vec<(TimestampMs, Instant)>>>,
        queries: Arc<Mutex<Vec<RawHistoryQuery>>>,
    }

    impl FakeHistory {
        fn scripted(answers: Vec<Result<RawHistory, HistoryError>>) -> Self {
            Self {
                answers: Arc::new(Mutex::new(answers.into())),
                ..Default::default()
            }
        }

        fn calls(&self) -> Vec<(TimestampMs, Instant)> {
            self.calls.lock().unwrap().clone()
        }
    }

    impl HistoryReader for FakeHistory {
        async fn read(&self, query: &RawHistoryQuery) -> Result<RawHistory, HistoryError> {
            self.queries.lock().unwrap().push(query.clone());
            self.calls
                .lock()
                .unwrap()
                .push((query.start, Instant::now()));
            self.answers
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or_else(|| history(Vec::new(), HistoryEnd::Complete))
        }
    }

    #[derive(Clone)]
    struct FakeSupport(Arc<Mutex<HistorySupport>>);

    impl HistorySupportLookup for FakeSupport {
        fn support(&self, _: &ChannelId) -> HistorySupport {
            *self.0.lock().unwrap()
        }
    }

    #[derive(Clone, Default)]
    struct FakeStored(Arc<Mutex<HashSet<DedupeKey>>>);

    impl StoredReadings for FakeStored {
        async fn keys_in(&self, _: &ChannelId, _: TimeSpan) -> HashSet<DedupeKey> {
            self.0.lock().unwrap().clone()
        }
        async fn confirmed_keys(
            &self,
            candidates: &HashSet<(ChannelId, DedupeKey)>,
        ) -> HashSet<(ChannelId, DedupeKey)> {
            let stored = self.0.lock().unwrap();
            candidates
                .iter()
                .filter(|(_, key)| stored.contains(key))
                .cloned()
                .collect()
        }
    }

    #[derive(Clone, Default)]
    struct FakeLive(Arc<AtomicBool>);

    impl LiveLoad for FakeLive {
        fn busy(&self) -> bool {
            self.0.load(Ordering::SeqCst)
        }
    }

    struct Rig {
        history: FakeHistory,
        support: FakeSupport,
        stored: FakeStored,
        live: FakeLive,
    }

    impl Rig {
        fn new(support: HistorySupport, answers: Vec<Result<RawHistory, HistoryError>>) -> Self {
            Self {
                history: FakeHistory::scripted(answers),
                support: FakeSupport(Arc::new(Mutex::new(support))),
                stored: FakeStored::default(),
                live: FakeLive::default(),
            }
        }

        /// Runs `jobs` to the end and returns everything sealed, in order.
        async fn run(&self, jobs: Vec<BackfillJob>) -> Vec<BackfillOutput> {
            let settings = BackfillSettings {
                plan: BackfillConfig {
                    max_age: Duration::from_secs(1000),
                    skew_margin: Duration::from_secs(5),
                    chunk_span: Duration::from_secs(60),
                },
                ..BackfillSettings::default()
            };
            self.run_with_settings(jobs, settings).await
        }

        async fn run_with_settings(
            &self,
            jobs: Vec<BackfillJob>,
            settings: BackfillSettings,
        ) -> Vec<BackfillOutput> {
            let (out, mut sealed) = mpsc::channel(1000);
            let (send, recv) = mpsc::channel(10);
            let worker = self.worker(settings, out);
            let task = tokio::spawn(worker.run(recv, CancellationToken::new()));
            for job in jobs {
                send.send(job).await.unwrap();
            }
            drop(send);
            task.await.unwrap();
            let mut all = Vec::new();
            while let Ok(item) = sealed.try_recv() {
                all.push(item);
            }
            all
        }

        fn worker(
            &self,
            settings: BackfillSettings,
            out: mpsc::Sender<BackfillOutput>,
        ) -> BackfillWorker<FakeHistory, FakeSupport, FakeStored, FakeLive> {
            BackfillWorker::new(
                self.history.clone(),
                self.support.clone(),
                self.stored.clone(),
                self.live.clone(),
                [BackfillChannel {
                    channel: source_channel(),
                    node: NodeId::new(2, "A"),
                }],
                Arc::new(FixedClock),
                RunId::new(1),
                Arc::new(RwLock::new(ContextOwned::default())),
                settings,
                out,
            )
        }
    }

    fn links(out: &[BackfillOutput]) -> Vec<&GapRecovery> {
        out.iter()
            .filter_map(|o| match o {
                BackfillOutput::Link(l) => Some(l),
                BackfillOutput::Value(_) => None,
            })
            .collect()
    }

    #[tokio::test(start_paused = true)]
    async fn a_tiny_pending_cache_waits_without_eviction_reread_or_false_completion() {
        for ending in ["confirm", "cancel", "closed"] {
            let rig = Rig::new(
                HistorySupport::Supported,
                vec![history(
                    vec![value(500, 1.0), value(501, 2.0)],
                    HistoryEnd::Complete,
                )],
            );
            let settings = BackfillSettings {
                emitted_key_capacity: NonZeroUsize::MIN,
                plan: BackfillConfig {
                    max_age: Duration::from_secs(1000),
                    chunk_span: Duration::from_secs(1000),
                    ..Default::default()
                },
                ..Default::default()
            };
            let (out, mut received) = mpsc::channel(4);
            let mut worker = rig.worker(settings, out);
            let stop = worker.stop.clone();
            let task = tokio::spawn(async move {
                let result = worker
                    .work(Work::Plan(job(kyubi_core::GapCause::Silence)))
                    .await;
                (
                    result.is_ok_and(|work| work.is_none()),
                    worker.emitted.keys.len(),
                )
            });
            let first = match received.recv().await.unwrap() {
                BackfillOutput::Value(value) => value,
                other => panic!("unexpected {other:?}"),
            };
            tokio::time::sleep(settings.pause_poll * 3).await;
            assert!(
                !task.is_finished(),
                "no false link while sealing is delayed"
            );
            assert!(
                received.try_recv().is_err(),
                "budget cannot admit a second value yet"
            );
            assert_eq!(rig.history.calls().len(), 1);
            if ending == "closed" {
                drop(received);
                assert_eq!(
                    task.await.unwrap(),
                    (false, 1),
                    "closed delivery must release the wait"
                );
            } else if ending == "cancel" {
                stop.cancel();
                assert_eq!(task.await.unwrap(), (false, 1));
                assert!(
                    received.try_recv().is_err(),
                    "cancellation keeps the gap open"
                );
            } else {
                rig.stored
                    .0
                    .lock()
                    .unwrap()
                    .insert(DedupeKey::of(&first).unwrap());
                let second = received.recv().await.unwrap();
                assert!(
                    matches!(second, BackfillOutput::Value(value) if value.t_origin == Some(secs(501)))
                );
                let link = received.recv().await.unwrap();
                assert!(
                    matches!(link, BackfillOutput::Link(link) if link.outcome == RecoveryOutcome::Full && link.recovered.unwrap().count.get() == 2)
                );
                assert_eq!(task.await.unwrap(), (true, 1));
                assert_eq!(
                    rig.history.calls().len(),
                    1,
                    "resume the retained page, never re-request it"
                );
                assert!(received.try_recv().is_err(), "no duplicate first value");
            }
        }
    }

    #[tokio::test(start_paused = true)]
    async fn captured_history_settings_reach_requests_pause_rate_and_retry() {
        let rig = Rig::new(
            HistorySupport::Supported,
            vec![
                Err(io_error()),
                history(vec![value(500, 1.0)], HistoryEnd::Complete),
                history(vec![value(560, 2.0)], HistoryEnd::Complete),
            ],
        );
        let policy: crate::opcua::HistoryReadPolicy = toml::from_str(
            "chunk_values = 17\nmax_requests_per_s = 4\nmax_values_per_chunk = 47\nretry_after_ms = 750\npause_poll_ms = 5\nrequest_timeout_ms = 11\noverall_timeout_ms = 29"
        ).unwrap();
        let settings = policy.settings(
            BackfillConfig {
                max_age: Duration::from_secs(1000),
                skew_margin: Duration::from_secs(5),
                chunk_span: Duration::from_secs(60),
            },
            Duration::ZERO,
        );
        rig.live.0.store(true, Ordering::SeqCst);
        let live = rig.live.clone();
        let release = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(13)).await;
            live.0.store(false, Ordering::SeqCst);
        });
        let began = Instant::now();
        let output = rig
            .run_with_settings(vec![job(kyubi_core::GapCause::Disconnected)], settings)
            .await;
        release.await.unwrap();
        let calls = rig.history.calls();
        assert_eq!(calls.len(), 3);
        assert!(calls[0].1 - began >= Duration::from_millis(15));
        assert!(calls[0].1 - began < Duration::from_millis(30));
        assert!(calls[1].1 - calls[0].1 >= Duration::from_millis(750));
        assert!(calls[1].1 - calls[0].1 < Duration::from_millis(800));
        assert!(calls[2].1 - calls[1].1 >= Duration::from_millis(250));
        assert!(calls[2].1 - calls[1].1 < Duration::from_millis(300));
        for query in rig.history.queries.lock().unwrap().iter() {
            assert_eq!(query.chunk_values.get(), 17);
            assert_eq!(query.max_values.get(), 47);
            assert_eq!(query.request_timeout, Duration::from_millis(11));
            assert_eq!(query.overall_timeout, Duration::from_millis(29));
            assert_eq!(query.min_interval, Duration::from_millis(250));
        }
        assert_eq!(origins(&output), [500, 560]);
        assert!(matches!(output.last(), Some(BackfillOutput::Link(_))));
    }

    fn origins(out: &[BackfillOutput]) -> Vec<i64> {
        out.iter()
            .filter_map(|o| match o {
                BackfillOutput::Value(r) => r.t_origin.map(|t| t.get() / 1000),
                BackfillOutput::Link(_) => None,
            })
            .collect()
    }

    #[tokio::test]
    async fn an_over_budget_plan_stays_pending_without_reads_or_a_false_link() {
        let rig = Rig::new(HistorySupport::Supported, vec![]);
        let (out, mut results) = mpsc::channel(1);
        let settings = BackfillSettings {
            plan: BackfillConfig {
                max_age: Duration::from_secs(1000),
                skew_margin: Duration::ZERO,
                chunk_span: Duration::from_secs(1),
            },
            ..BackfillSettings::default()
        };
        let mut worker = BackfillWorker::new(
            rig.history.clone(),
            rig.support.clone(),
            rig.stored.clone(),
            rig.live.clone(),
            [BackfillChannel {
                channel: source_channel(),
                node: NodeId::new(2, "A"),
            }],
            Arc::new(FixedClock),
            RunId::new(1),
            Arc::new(RwLock::new(ContextOwned::default())),
            settings,
            out,
        )
        .with_plan_capacity(NonZeroUsize::new(1).unwrap());
        let original = job(kyubi_core::GapCause::Disconnected);
        let Ok(None) = worker.work(Work::Plan(original)).await else {
            panic!("over-budget gap must remain pending");
        };

        assert!(rig.history.calls().is_empty());
        assert!(matches!(
            results.try_recv(),
            Err(mpsc::error::TryRecvError::Empty)
        ));
    }

    #[tokio::test(start_paused = true)]
    async fn recovers_every_chunk_then_links_full_after_the_values() {
        let rig = Rig::new(
            HistorySupport::Supported,
            vec![
                history(vec![value(500, 1.0), value(510, 2.0)], HistoryEnd::Complete),
                history(vec![value(560, 3.0)], HistoryEnd::Complete),
            ],
        );
        let out = rig.run(vec![job(kyubi_core::GapCause::Disconnected)]).await;
        assert_eq!(origins(&out), [500, 510, 560]);
        let BackfillOutput::Value(first) = &out[0] else {
            panic!("value first");
        };
        assert_eq!(first.late, Some(LateDelivery::Backfill { gap: gap_at() }));
        let BackfillOutput::Link(link) = out.last().unwrap() else {
            panic!("link last");
        };
        assert_eq!(link.outcome, RecoveryOutcome::Full);
        assert_eq!(link.gap, gap_at());
        let recovered = link.recovered.unwrap();
        assert_eq!(recovered.count.get(), 3);
        assert_eq!(recovered.first_origin, secs(500));
        assert_eq!(recovered.last_origin, secs(560));
        assert_eq!(rig.history.calls().len(), 2);
    }

    #[tokio::test(start_paused = true)]
    async fn no_history_closes_the_gap_without_asking_the_server() {
        let rig = Rig::new(HistorySupport::Unsupported, vec![]);
        let out = rig.run(vec![job(kyubi_core::GapCause::Silence)]).await;
        assert_eq!(out.len(), 1);
        assert_eq!(
            links(&out)[0].outcome,
            RecoveryOutcome::NotRecoverable(NotRecoverableReason::NoHistory)
        );
        assert!(rig.history.calls().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn a_server_that_says_unsupported_on_the_first_read_is_no_history() {
        let rig = Rig::new(
            HistorySupport::Supported,
            vec![Err(HistoryError::NotSupported {
                status: StatusCode::BadHistoryOperationUnsupported,
            })],
        );
        let out = rig.run(vec![job(kyubi_core::GapCause::Downtime)]).await;
        assert_eq!(
            links(&out)[0].outcome,
            RecoveryOutcome::NotRecoverable(NotRecoverableReason::NoHistory)
        );
        assert_eq!(rig.history.calls().len(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn an_interrupted_read_is_retried_once_after_60_s_without_duplicates() {
        let rig = Rig::new(
            HistorySupport::Supported,
            vec![
                history(vec![value(500, 1.0)], HistoryEnd::Interrupted(io_error())),
                // The retry reads the same chunk again, then the next one.
                history(vec![value(500, 1.0), value(520, 2.0)], HistoryEnd::Complete),
                history(vec![value(560, 3.0)], HistoryEnd::Complete),
            ],
        );
        let out = rig.run(vec![job(kyubi_core::GapCause::Disconnected)]).await;
        assert_eq!(origins(&out), [500, 520, 560]);
        assert_eq!(links(&out).len(), 1);
        assert_eq!(links(&out)[0].outcome, RecoveryOutcome::Full);
        let calls = rig.history.calls();
        assert_eq!(calls.len(), 3);
        assert!(calls[1].1 - calls[0].1 >= Duration::from_secs(60));
    }

    #[tokio::test(start_paused = true)]
    async fn captured_retry_budget_preserves_partial_reads_and_deduplication() {
        let rig = Rig::new(
            HistorySupport::Supported,
            vec![
                history(vec![value(500, 1.0)], HistoryEnd::Interrupted(io_error())),
                history(
                    vec![value(500, 1.0), value(520, 2.0)],
                    HistoryEnd::Interrupted(io_error()),
                ),
                history(vec![value(500, 1.0), value(520, 2.0)], HistoryEnd::Complete),
                history(vec![value(560, 3.0)], HistoryEnd::Complete),
            ],
        );
        let policy: super::super::ReadLimits = toml::from_str("history_retry_count = 2").unwrap();
        let settings = BackfillSettings {
            plan: BackfillConfig {
                max_age: Duration::from_secs(1000),
                skew_margin: Duration::from_secs(5),
                chunk_span: Duration::from_secs(60),
            },
            ..BackfillSettings::default()
        };
        let (out, mut sealed) = mpsc::channel(1000);
        let (send, recv) = mpsc::channel(10);
        let worker = rig
            .worker(settings, out)
            .with_retry_limit(policy.history_retry_count);
        let task = tokio::spawn(worker.run(recv, CancellationToken::new()));
        send.send(job(kyubi_core::GapCause::Disconnected))
            .await
            .unwrap();
        drop(send);
        task.await.unwrap();
        let mut out = Vec::new();
        while let Ok(item) = sealed.try_recv() {
            out.push(item);
        }
        assert_eq!(origins(&out), [500, 520, 560]);
        assert_eq!(links(&out).len(), 1);
        assert_eq!(links(&out)[0].outcome, RecoveryOutcome::Full);
        let calls = rig.history.calls();
        assert_eq!(calls.len(), 4);
        assert!(calls[2].1 - calls[0].1 >= Duration::from_secs(120));
    }

    #[tokio::test(start_paused = true)]
    async fn a_second_failure_closes_the_gap_partial() {
        let rig = Rig::new(
            HistorySupport::Supported,
            vec![
                history(vec![value(500, 1.0)], HistoryEnd::Interrupted(io_error())),
                Err(io_error()),
            ],
        );
        let out = rig.run(vec![job(kyubi_core::GapCause::Disconnected)]).await;
        assert_eq!(origins(&out), [500]);
        let link = links(&out)[0];
        assert_eq!(
            link.outcome,
            RecoveryOutcome::Partial(PartialReason::Failed)
        );
        assert_eq!(link.recovered.unwrap().count.get(), 1);
        assert_eq!(rig.history.calls().len(), 2);
    }

    #[tokio::test(start_paused = true)]
    async fn a_cut_short_chunk_is_partial_and_is_not_retried() {
        let rig = Rig::new(
            HistorySupport::Supported,
            vec![
                history(vec![value(500, 1.0)], HistoryEnd::Truncated),
                history(vec![value(560, 2.0)], HistoryEnd::Complete),
            ],
        );
        let out = rig.run(vec![job(kyubi_core::GapCause::Overflow)]).await;
        assert_eq!(
            links(&out)[0].outcome,
            RecoveryOutcome::Partial(PartialReason::CutShort)
        );
        assert_eq!(rig.history.calls().len(), 2);
    }

    #[tokio::test(start_paused = true)]
    async fn values_already_stored_or_repeated_by_history_are_skipped() {
        let rig = Rig::new(
            HistorySupport::Supported,
            vec![history(
                vec![
                    value(500, 1.0),
                    value(510, 2.0),
                    value(510, 2.0),
                    value(510, 9.0),
                ],
                HistoryEnd::Complete,
            )],
        );
        let stored = DedupeKey::of(&{
            let ctx = ContextOwned::default();
            map_data_value(
                &value(500, 1.0),
                &source_channel(),
                Received {
                    run: RunId::new(1),
                    t_wall: secs(1),
                    t_mono: MonoNs::new(1),
                },
                &ctx.context(),
            )
            .unwrap()
            .reading
        })
        .unwrap();
        rig.stored.0.lock().unwrap().insert(stored);
        let out = rig.run(vec![job(kyubi_core::GapCause::Silence)]).await;
        // 500 is stored; 510 once; the same time with another value is kept.
        assert_eq!(origins(&out), [510, 510]);
        let link = links(&out)[0];
        assert_eq!(link.recovered.unwrap().count.get(), 2);
        // The conflict is in the link record: count and the first one in full.
        let conflicts = link.dedupe.as_ref().unwrap().conflicts.as_ref().unwrap();
        assert_eq!(conflicts.count.get(), 1);
        let first = &conflicts.first;
        assert_eq!(first.channel, source_channel().id());
        assert_eq!(first.encoding, PayloadEncoding::F32Be);
        assert_eq!(
            (first.stored_origin, first.recovered_origin),
            (secs(510), secs(510))
        );
        assert_eq!(first.stored.as_bytes(), 2.0_f32.to_be_bytes());
        assert_eq!(first.recovered.as_bytes(), 9.0_f32.to_be_bytes());
    }

    #[tokio::test(start_paused = true)]
    async fn conflicts_with_stored_readings_count_across_chunks_and_keep_the_first() {
        let rig = Rig::new(
            HistorySupport::Supported,
            vec![
                history(vec![value(500, 7.0)], HistoryEnd::Complete),
                history(vec![value(560, 8.0)], HistoryEnd::Complete),
            ],
        );
        for (at, n) in [(500, 1.0), (560, 2.0)] {
            let ctx = ContextOwned::default();
            let reading = map_data_value(
                &value(at, n),
                &source_channel(),
                Received {
                    run: RunId::new(1),
                    t_wall: secs(1),
                    t_mono: MonoNs::new(1),
                },
                &ctx.context(),
            )
            .unwrap()
            .reading;
            rig.stored
                .0
                .lock()
                .unwrap()
                .insert(DedupeKey::of(&reading).unwrap());
        }
        let out = rig.run(vec![job(kyubi_core::GapCause::Silence)]).await;
        // Both differing values are sealed, never dropped.
        assert_eq!(origins(&out), [500, 560]);
        let dedupe = links(&out)[0].dedupe.clone().unwrap();
        assert_eq!(dedupe.conflict_count(), 2);
        assert_eq!(dedupe.skew_duplicates, 0);
        let first = dedupe.conflicts.unwrap().first;
        assert_eq!(first.stored_origin, secs(500));
        assert_eq!(first.stored.as_bytes(), 1.0_f32.to_be_bytes());
        assert_eq!(first.recovered.as_bytes(), 7.0_f32.to_be_bytes());
    }

    /// Stores a live reading of `n` at `ms` milliseconds of source time.
    fn store_live(rig: &Rig, ms: i64, n: f32) {
        let ctx = ContextOwned::default();
        let reading = map_data_value(
            &value_ms(ms, n),
            &source_channel(),
            Received {
                run: RunId::new(1),
                t_wall: secs(1),
                t_mono: MonoNs::new(1),
            },
            &ctx.context(),
        )
        .unwrap()
        .reading;
        rig.stored
            .0
            .lock()
            .unwrap()
            .insert(DedupeKey::of(&reading).unwrap());
    }

    #[tokio::test(start_paused = true)]
    async fn a_history_source_that_rounds_timestamps_repeats_nothing_live() {
        // Live values at odd milliseconds; this history rounds source times to 10 ms.
        let live = [
            (510_003, 1.0),
            (510_108, 2.0),
            (510_195, 3.0),
            (510_301, 4.0),
        ];
        let rounded = live
            .iter()
            .map(|&(ms, n)| value_ms((ms + 5) / 10 * 10, n))
            .chain([value_ms(520_000, 5.0)])
            .collect();
        let rig = Rig::new(
            HistorySupport::Supported,
            vec![history(rounded, HistoryEnd::Complete)],
        );
        for (ms, n) in live {
            store_live(&rig, ms, n);
        }
        let out = rig.run(vec![job(kyubi_core::GapCause::Silence)]).await;
        // Only the value that was never stored live is sealed.
        assert_eq!(origins(&out), [520]);
        let dedupe = links(&out)[0].dedupe.clone().unwrap();
        assert_eq!(dedupe.skew_duplicates, 4);
        assert_eq!(dedupe.conflicts, None);
    }

    #[tokio::test(start_paused = true)]
    async fn a_1_ms_offset_is_a_duplicate_with_the_same_value_and_a_conflict_with_another() {
        let rig = Rig::new(
            HistorySupport::Supported,
            vec![history(
                vec![value_ms(510_001, 1.0), value_ms(530_001, 9.0)],
                HistoryEnd::Complete,
            )],
        );
        store_live(&rig, 510_000, 1.0);
        store_live(&rig, 530_000, 2.0);
        let out = rig.run(vec![job(kyubi_core::GapCause::Silence)]).await;
        // The same value 1 ms away is the live copy, kept; the other value is sealed too.
        let sealed: Vec<_> = out
            .iter()
            .filter_map(|o| match o {
                BackfillOutput::Value(r) => r.t_origin.map(TimestampMs::get),
                BackfillOutput::Link(_) => None,
            })
            .collect();
        assert_eq!(sealed, [530_001]);
        let dedupe = links(&out)[0].dedupe.clone().unwrap();
        assert_eq!(dedupe.skew_duplicates, 1);
        let conflicts = dedupe.conflicts.unwrap();
        assert_eq!(conflicts.count.get(), 1);
        assert_eq!(
            (
                conflicts.first.stored_origin,
                conflicts.first.recovered_origin
            ),
            (TimestampMs::new(530_000), TimestampMs::new(530_001))
        );
        assert_eq!(conflicts.first.stored.as_bytes(), 2.0_f32.to_be_bytes());
        assert_eq!(conflicts.first.recovered.as_bytes(), 9.0_f32.to_be_bytes());
    }

    #[tokio::test(start_paused = true)]
    async fn a_recovery_with_no_conflict_records_zero_and_a_close_without_reading_records_none() {
        let rig = Rig::new(
            HistorySupport::Supported,
            vec![history(vec![value(500, 1.0)], HistoryEnd::Complete)],
        );
        let out = rig.run(vec![job(kyubi_core::GapCause::Silence)]).await;
        assert_eq!(
            links(&out)[0].dedupe,
            Some(kyubi_history_contract::DedupeSummary::default())
        );
        let rig = Rig::new(HistorySupport::Unsupported, vec![]);
        let out = rig.run(vec![job(kyubi_core::GapCause::Silence)]).await;
        assert_eq!(links(&out)[0].dedupe, None);
    }

    #[tokio::test(start_paused = true)]
    async fn waits_while_the_live_queue_is_busy() {
        let rig = Rig::new(HistorySupport::Supported, vec![]);
        rig.live.0.store(true, Ordering::SeqCst);
        let live = rig.live.clone();
        let started = Instant::now();
        let release = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(5)).await;
            live.0.store(false, Ordering::SeqCst);
        });
        let out = rig.run(vec![job(kyubi_core::GapCause::Silence)]).await;
        release.await.unwrap();
        assert_eq!(links(&out)[0].outcome, RecoveryOutcome::Full);
        assert!(rig.history.calls()[0].1 - started >= Duration::from_secs(5));
    }

    #[tokio::test(start_paused = true)]
    async fn requests_are_spaced_by_the_rate_limit() {
        let rig = Rig::new(HistorySupport::Supported, vec![]);
        rig.run(vec![job(kyubi_core::GapCause::Silence)]).await;
        let calls = rig.history.calls();
        assert_eq!(calls.len(), 2);
        // Default 2 requests per second.
        assert!(calls[1].1 - calls[0].1 >= Duration::from_millis(500));
    }

    #[tokio::test(start_paused = true)]
    async fn unknown_support_waits_and_asks_again() {
        let rig = Rig::new(
            HistorySupport::Unknown,
            vec![history(vec![value(500, 1.0)], HistoryEnd::Complete)],
        );
        let support = rig.support.0.clone();
        let flip = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(90)).await;
            *support.lock().unwrap() = HistorySupport::Supported;
        });
        let out = rig.run(vec![job(kyubi_core::GapCause::Silence)]).await;
        flip.await.unwrap();
        assert_eq!(links(&out)[0].outcome, RecoveryOutcome::Full);
        assert_eq!(origins(&out), [500]);
    }

    /// A read that never ends by itself: it waits for the stop, as
    /// `read_raw` does with a request in flight.
    #[derive(Clone, Default)]
    struct HangingHistory {
        started: Arc<tokio::sync::Notify>,
        stopped: Arc<AtomicBool>,
    }

    impl HistoryReader for HangingHistory {
        async fn read(&self, query: &RawHistoryQuery) -> Result<RawHistory, HistoryError> {
            self.started.notify_one();
            query.stop.cancelled().await;
            self.stopped.store(true, Ordering::SeqCst);
            Err(HistoryError::Stopped)
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_shutdown_mid_read_stops_the_read_and_seals_no_link() {
        let history = HangingHistory::default();
        let (out, mut sealed) = mpsc::channel(10);
        let (jobs, recv) = mpsc::channel(10);
        let worker = BackfillWorker::new(
            history.clone(),
            FakeSupport(Arc::new(Mutex::new(HistorySupport::Supported))),
            FakeStored::default(),
            FakeLive::default(),
            [BackfillChannel {
                channel: source_channel(),
                node: NodeId::new(2, "A"),
            }],
            Arc::new(FixedClock),
            RunId::new(1),
            Arc::new(RwLock::new(ContextOwned::default())),
            BackfillSettings::default(),
            out,
        );
        let stop = CancellationToken::new();
        let task = tokio::spawn(worker.run(recv, stop.clone()));
        jobs.send(job(kyubi_core::GapCause::Disconnected))
            .await
            .unwrap();
        history.started.notified().await;
        stop.cancel();
        // Ends promptly, without a panic, though the job channel is still open.
        tokio::time::timeout(Duration::from_secs(1), task)
            .await
            .expect("the worker stops at once")
            .unwrap();
        assert!(
            history.stopped.load(Ordering::SeqCst),
            "the read saw the stop"
        );
        // Nothing handed over: no values, and above all no link, so the gap
        // stays pending for the next run.
        assert!(sealed.try_recv().is_err());
        drop(jobs);
    }

    #[tokio::test(start_paused = true)]
    async fn encode_failure_gaps_are_closed_unencodable() {
        let rig = Rig::new(HistorySupport::Supported, vec![]);
        let out = rig
            .run(vec![job(kyubi_core::GapCause::EncodeFailure)])
            .await;
        assert_eq!(
            links(&out)[0].outcome,
            RecoveryOutcome::NotRecoverable(NotRecoverableReason::Unencodable)
        );
        assert!(rig.history.calls().is_empty());
    }
}
