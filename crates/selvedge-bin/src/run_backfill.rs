//! Backfill inside `selvedge run` (ADR 0015, M2c step 7): the composition of the connector's
//! `BackfillWorker` with the log.
//!
//! One task per device. It waits until the source has published its session (after a subscribe),
//! then feeds the worker the open gaps of the device's channels from the raw log (the log is the
//! queue), on startup and after each reconnect. What the worker recovers goes to the sealing
//! stage on its own bounded channel, which the stage serves after live records.
//!
//! The log is read through a detached reader, so only what is durable is seen; the readings the
//! sealing stage sealed lately are also kept in a bounded in-memory window ([`Recent`]) so that
//! dedupe does not miss what the reader cannot see yet.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::future::poll_fn;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use selvedge_connectors::SystemClock;
use selvedge_connectors::opcua::{
    BackfillHub, BackfillJob, BackfillSettings, BackfillWorker, LiveLoad, StoredReadings,
};
use selvedge_core::{
    ChannelId, DataGap, DedupeKey, DeviceId, LogId, LogReplay as _, Record, RecordRef, RunId,
    SeqId, TimeSpan, TimestampMs,
};
use selvedge_wal::WalReader;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

pub use selvedge_connectors::opcua::BackfillOutput;

/// How often the log is looked at for new open gaps while connected.
const RESCAN: Duration = Duration::from_secs(2);

/// Gaps are handed to the worker this long after each (re)connect: the values the server queued
/// during the outage arrive live first, so they are stored before backfill looks (dedupe only
/// works on what is stored).
const SETTLE: Duration = Duration::from_secs(5);

/// Jobs waiting for the worker.
const JOBS: usize = 1024;

/// Most keys kept per channel in the recent window.
const RECENT_PER_CHANNEL: usize = 50_000;

/// Receive time and source time differ by at most this much; the log is read from this long
/// before the span.
const READ_SLACK_MS: i64 = 60_000;

/// The keys of the readings the sealing stage sealed lately, per channel.
#[derive(Debug, Default)]
pub struct Recent {
    keys: Mutex<HashMap<ChannelId, VecDeque<(RunId, DedupeKey)>>>,
}

impl Recent {
    /// Remembers a sealed record, if it is a reading with a source time.
    pub fn note(&self, record: &Record) {
        let Record::RawPayload(reading) = record else {
            return;
        };
        let Some(key) = DedupeKey::of(reading) else {
            return;
        };
        let mut keys = self.keys.lock().unwrap_or_else(PoisonError::into_inner);
        let queue = keys.entry(reading.channel.id()).or_default();
        if queue.len() >= RECENT_PER_CHANNEL {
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
        Record::RawPayload(reading) => Some(reading.t_wall),
        Record::DataGap(gap) => Some(gap.detected_at),
        _ => None,
    }
}

/// The time of the first timed record at or after `seq`.
async fn first_time_at(reader: &WalReader, seq: SeqId) -> Option<TimestampMs> {
    let mut replay = reader.replay(seq);
    let mut looked = 0_u32;
    while let Some(item) = poll_fn(|cx| replay.as_mut().poll_next(cx)).await {
        let envelope = item.ok()?;
        if let Some(t) = record_time(envelope.record()) {
            return Some(t);
        }
        looked += 1;
        if looked > 1_000 {
            return None;
        }
    }
    None
}

/// The first id whose time is `target` or later (log order is time order, but for late backfilled
/// readings, which only make the answer earlier, never later).
async fn seq_from_time(reader: &WalReader, target: TimestampMs) -> SeqId {
    let Some(head) = reader.head() else {
        return SeqId::FIRST;
    };
    let (mut lo, mut hi) = (1_u64, head.id().get());
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        let Ok(seq) = SeqId::new(mid) else { break };
        match first_time_at(reader, seq).await {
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
    async fn keys_in(&self, channel: &ChannelId, span: TimeSpan) -> HashSet<DedupeKey> {
        let mut found = self.recent.keys_in_since(channel, span, self.since);
        let from = seq_from_time(
            &self.reader,
            TimestampMs::new(span.start.get().saturating_sub(READ_SLACK_MS)),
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
            if let Record::RawPayload(reading) = envelope.record()
                && reading.channel.id() == *channel
                && let Some(key) = DedupeKey::of(reading)
                && in_span(key.t_origin(), span)
            {
                found.insert(key);
            }
        }
        found
    }
}

/// The live queue is busy while more than half of it is waiting.
struct QueueLoad(mpsc::WeakSender<Record>);

impl LiveLoad for QueueLoad {
    fn busy(&self) -> bool {
        self.0
            .upgrade()
            .is_some_and(|s| s.capacity() * 2 < s.max_capacity())
    }
}

/// The gaps in the raw log no `GapRecovery` closes yet, kept up to date by reading only what is
/// new each time.
struct Pending {
    reader: WalReader,
    log: LogId,
    wanted: HashSet<ChannelId>,
    max_age: Duration,
    next: Option<SeqId>,
    open: BTreeMap<RecordRef, DataGap>,
    since: Option<SeqId>,
}

impl Pending {
    async fn advance(&mut self, now: TimestampMs) {
        let from = match self.next {
            Some(from) => from,
            None => {
                let ago = i64::try_from(self.max_age.as_millis()).unwrap_or(i64::MAX);
                let oldest = now.get().saturating_sub(ago).saturating_sub(READ_SLACK_MS);
                seq_from_time(&self.reader, TimestampMs::new(oldest)).await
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
                    self.open.insert(at, gap.clone());
                }
                Record::GapRecovery(link) => {
                    self.open.remove(&link.gap);
                }
                _ => {}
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
    /// Earliest raw position in this endpoint origin scope; None preserves legacy history.
    pub since: Option<SeqId>,
    /// Shared with the device's source.
    pub hub: Arc<BackfillHub>,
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
}

/// Runs one device's backfill until `stop`.
pub async fn run(b: DeviceBackfill, stop: CancellationToken) {
    let mut published = b.hub.subscribe();
    // Nothing to read from until the source has subscribed once.
    while !b.hub.connected() {
        tokio::select! {
            () = stop.cancelled() => return,
            changed = published.changed() => if changed.is_err() { return },
        }
    }
    let Some(context) = b.hub.context() else {
        return;
    };
    let worker = BackfillWorker::new(
        b.hub.clone(),
        b.hub.clone(),
        StoredWindow {
            reader: b.reader.clone(),
            recent: b.recent.clone(),
            since: b.since,
        },
        QueueLoad(b.live),
        b.hub.channels(),
        Arc::new(SystemClock::new()),
        b.run,
        context,
        b.settings,
        b.out,
    );
    let (jobs, jobs_rx) = mpsc::channel::<BackfillJob>(JOBS);
    let worker = tokio::spawn(worker.run(jobs_rx, stop.clone()));
    let mut pending = Pending {
        reader: b.reader,
        log: b.log,
        wanted: b.channels,
        max_age: b.settings.plan.max_age,
        next: None,
        open: BTreeMap::new(),
        since: b.since,
    };
    let mut sent: HashSet<RecordRef> = HashSet::new();
    let mut ready_at = tokio::time::Instant::now() + SETTLE;
    loop {
        // Only while connected: the open gap of a running outage is not asked for.
        if b.hub.connected() && tokio::time::Instant::now() >= ready_at {
            pending.advance(crate::log_view::now()).await;
            sent.retain(|at| pending.open.contains_key(at));
            let fresh: Vec<(RecordRef, DataGap)> = pending
                .open
                .iter()
                .filter(|(at, _)| !sent.contains(*at))
                .map(|(at, gap)| (at.clone(), gap.clone()))
                .collect();
            if !fresh.is_empty() {
                tracing::info!(device = %b.device, gaps = fresh.len(), "backfill: open gaps to recover");
            }
            for (at, gap) in fresh {
                sent.insert(at.clone());
                if jobs.send(BackfillJob { at, gap }).await.is_err() {
                    return;
                }
            }
        }
        tokio::select! {
            () = stop.cancelled() => break,
            changed = published.changed() => {
                if changed.is_err() {
                    break;
                }
                ready_at = tokio::time::Instant::now() + SETTLE;
            }
            () = tokio::time::sleep(RESCAN.min(SETTLE)) => {}
        }
    }
    drop(jobs);
    let _ = worker.await;
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use selvedge_core::testing::RecordingAlarms;
    use selvedge_core::{
        ChannelAddress, DedupeMatch, DedupeWindow, EdgeId, LateDelivery, LogStore as _, MonoNs,
        Payload, PayloadEncoding, Protocol, RawReading, SourceChannel,
    };
    use selvedge_wal::{LogMode, Sealing, WalConfig, WalWriter};

    use super::*;

    const SKEW: Duration = Duration::from_millis(5);

    fn channel() -> SourceChannel {
        SourceChannel {
            device: DeviceId::new("plc").unwrap(),
            protocol: Protocol::OpcUa,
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
    /// the `selvedge run` worker uses, for a history value near the live one at 510 000 ms.
    async fn window_near_live_value() -> (tempfile::TempDir, WalWriter<Sealing>, DedupeWindow) {
        let dir = tempfile::tempdir().unwrap();
        let log = LogId::raw(EdgeId::new("e").unwrap());
        let config = WalConfig::builder(
            dir.path(),
            log.clone(),
            LogMode::Sealing,
            Arc::new(RecordingAlarms::new()),
        )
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
                cause: selvedge_core::GapCause::Disconnected,
                last_seen: TimestampMs::new(500_000),
                detected_at: TimestampMs::new(505_000),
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
}
