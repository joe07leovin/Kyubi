//! Engine-owned recovery through neutral history results (ADR 0015).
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
use tokio::sync::mpsc;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

/// Host clock; independent of package/runtime identity.
pub trait Clock: Send + Sync {
    fn wall(&self) -> TimestampMs;
    fn mono(&self) -> kyubi_core::MonoNs;
}
/// Bounded history response already normalized by its capability boundary.
pub struct RawHistory {
    pub values: Vec<RawReading>,
    pub end: HistoryEnd,
}
#[derive(Debug, Clone, Copy)]
pub enum HistoryEnd {
    Complete,
    Truncated,
    Interrupted,
}
#[derive(Debug, Clone, Copy)]
pub enum HistoryError {
    Stopped,
    NotSupported,
    Unknown,
    Failed,
}
/// One independently owned historical session, never the collection session.
pub trait HistoryReader: Send {
    fn close(&mut self) -> impl Future<Output = ()> + Send {
        async {}
    }
    fn read(
        &mut self,
        channel: &SourceChannel,
        span: TimeSpan,
        stop: &CancellationToken,
    ) -> impl Future<Output = Result<RawHistory, HistoryError>> + Send;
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

/// The worker's settings (ADR 0015, decision 7).
#[derive(Debug, Clone, Copy)]
pub struct BackfillSettings {
    /// Planner settings: `max_age`, `skew_margin`, chunk span.
    pub plan: BackfillConfig,
    /// At most this many requests per second, continuation requests included.
    pub max_requests_per_s: NonZeroU32,
    /// Wait before each bounded retry of a failed read, and before asking again
    /// while support is unknown.
    pub retry_after: Duration,
    /// History values with the same payload as a stored one up to this far
    /// away in source time are duplicates; a different payload that close is
    /// a conflict (`dedupe_skew_ms`, ADR 0015).
    pub dedupe_skew: Duration,
    /// How often to look at the live queue while paused.
    pub pause_poll: Duration,
    /// Maximum cross-chunk keys retained pending durable confirmation.
    pub emitted_key_capacity: NonZeroUsize,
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
pub struct BackfillWorker<H, W, L> {
    history: H,
    stored: W,
    live: L,
    channels: HashMap<ChannelId, SourceChannel>,
    clock: Arc<dyn Clock>,
    run: RunId,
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

impl<H, W, L> BackfillWorker<H, W, L>
where
    H: HistoryReader,
    W: StoredReadings,
    L: LiveLoad,
{
    /// A worker for one device. `out` is its own bounded channel into the
    /// sealing stage, never the live one.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        history: H,
        stored: W,
        live: L,
        channels: impl IntoIterator<Item = SourceChannel>,
        clock: Arc<dyn Clock>,
        run: RunId,
        settings: BackfillSettings,
        out: mpsc::Sender<BackfillOutput>,
        retry_limit: NonZeroU32,
    ) -> Self {
        let channels = channels.into_iter().map(|c| (c.id(), c)).collect();
        Self {
            history,
            stored,
            live,
            channels,
            clock,
            run,
            settings,
            plan_capacity: None,
            retry_limit,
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

    /// Works through `jobs` one at a time until `cancel` fires, or the job
    /// channel is closed and nothing is waiting for a retry.
    ///
    /// On `cancel` mid-job the history read in flight is stopped (its
    /// continuation point released), nothing more is handed over, and no
    /// link record is sent: the gap stays pending and the next run reads it
    /// again (dedupe skips what was already sealed).
    pub async fn run(mut self, jobs: mpsc::Receiver<BackfillJob>, cancel: CancellationToken) {
        self.run_jobs(jobs, cancel).await;
        self.history.close().await;
    }
    async fn run_jobs(&mut self, mut jobs: mpsc::Receiver<BackfillJob>, cancel: CancellationToken) {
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
                // Eligibility is checked by the independent capability on each request.
                let support = HistorySupport::Supported;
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
                ChunkResult::Defer => {
                    return Ok(Some((
                        self.settings.retry_after,
                        Work::Resume(Box::new(running)),
                    )));
                }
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
        target: &SourceChannel,
        span: TimeSpan,
    ) -> Result<ChunkResult, Halt> {
        self.wait_for_capacity(&running.job.at).await?;
        self.wait_turn().await?;
        let answer = self.history.read(target, span, &self.stop).await;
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
                    HistoryEnd::Interrupted => ChunkResult::Failed(PartialReason::Failed),
                };
                (values, result)
            }
            Err(HistoryError::NotSupported) => (Vec::new(), ChunkResult::Unsupported),
            Err(HistoryError::Unknown) => (Vec::new(), ChunkResult::Defer),
            Err(_) => (Vec::new(), ChunkResult::Failed(PartialReason::Failed)),
        };
        // What is already there, a skew beyond the chunk each side, so a
        // value at the chunk's edge still meets its neighbour.
        let skew = self.settings.dedupe_skew;
        let skew_ms = i64::try_from(skew.as_millis()).unwrap_or(i64::MAX);
        let near = TimeSpan {
            start: TimestampMs::new(span.start.get().saturating_sub(skew_ms)),
            end: TimestampMs::new(span.end.get().saturating_add(skew_ms)),
        };
        let channel = target.id();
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
            let mut reading = value.clone();
            reading.run = self.run;
            reading.late = Some(LateDelivery::Backfill {
                gap: running.job.at.clone(),
            });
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
                            encoding: target.encoding,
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

    async fn link(
        &mut self,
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
    async fn send(&mut self, output: BackfillOutput) -> Result<(), Halt> {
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
    async fn wait_turn(&mut self) -> Result<(), Halt> {
        let live = &self.live;
        let pause_poll = self.settings.pause_poll;
        let last_request = self.last_request;
        let min_interval = self.min_interval();
        let wait = async {
            while live.busy() {
                tokio::time::sleep(pause_poll).await;
            }
            if let Some(last) = last_request {
                tokio::time::sleep_until(last + min_interval).await;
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
    /// Unknown eligibility leaves the job pending without a terminal link.
    Defer,
    /// Read to the end (`None`) or cut short.
    Done(Option<PartialReason>),
    Unsupported,
    Failed(PartialReason),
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
mod tests;
