//! Free space around the sealing loop (hole 57): the reserve gate from kyubi-fs, measured
//! through the injected free-space port, wrapping the one append path in `run::seal`.
//!
//! Below the reserve intake pauses. Sources acknowledged after sealing (a replay position)
//! and history recovery are simply not served, so they wait and lose nothing. Values from
//! sources that cannot wait are set aside: counted per channel with the receive times of the
//! first and last, and sealed as one `DiskLow` gap per channel when intake resumes (or at the
//! stop) — a few bytes the reserve holds for the configured channels: start refuses a reserve
//! smaller than one such gap per configured channel and one full batch more. At most
//! `disk.set_aside_channels` channels are counted one gap each; values of further channels
//! (runtime or wildcard ones) are counted into one `Overflow` gap. Every other record (gaps,
//! lifecycle) is still sealed. Outputs read the log independently and keep delivering.
//!
//! A pause from a write the disk refused resumes only once a measurement shows the margin free
//! and a probe write succeeds (a quota can refuse what a measurement reports free); a volume
//! that cannot be measured resumes on the probe alone. The probe writes at most one batch and
//! never more than the margin. Measuring and probing run on a blocking task off the sealing
//! loop, which only polls for the result, so a slow or hung volume never holds sealing or the
//! stop; a refused probe and a failed measurement back off, doubling up to
//! `disk.backoff_max_ms`. One alarm per pause.
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::time::Duration;

use kyubi_core::{
    Alarm, AlarmKind, AlarmSink, AlarmSite, ChannelId, DataGap, GapCause, LogId, Lost, Record,
    TimestampMs,
};
use kyubi_fs::VolumeBytes;
use kyubi_fs::free_space::{Change, FreeSpace, Gate, Reserve};
use kyubi_wal::BatchPolicy;
use tokio::task::JoinHandle;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

/// What the status snapshot shows about the reserve; written by the sealing loop only.
#[derive(Debug, Default)]
pub(crate) struct DiskStatus {
    /// When intake paused (ms since the epoch); 0 while open.
    pub(crate) paused_since_ms: AtomicI64,
    /// Free bytes intake waits for (the floor while open).
    pub(crate) threshold_bytes: AtomicU64,
    /// Values set aside unstored in the current pause.
    pub(crate) set_aside: AtomicU64,
}

/// Waits that double after each failure, from `base` up to `max`; a success resets them.
#[derive(Debug)]
struct Backoff {
    base: Duration,
    max: Duration,
    wait: Duration,
    next: Option<Instant>,
}

impl Backoff {
    fn new(base: Duration, max: Duration) -> Self {
        Self {
            base,
            max,
            wait: base,
            next: None,
        }
    }

    fn due(&self, now: Instant) -> bool {
        self.next.is_none_or(|next| now >= next)
    }

    fn failed(&mut self, now: Instant) {
        self.next = Some(now + self.wait);
        self.wait = self.wait.saturating_mul(2).min(self.max);
    }

    fn succeeded(&mut self) {
        self.next = None;
        self.wait = self.base;
    }
}

/// What the blocking task did.
enum Done {
    Measured(std::io::Result<VolumeBytes>),
    Probed(u64, std::io::Result<()>),
}

/// The measurement or probe in flight, on a blocking task.
struct Task {
    handle: JoinHandle<Done>,
    probe: bool,
}

/// The reserve around the sealing loop.
pub(crate) struct Pressure {
    gate: Gate,
    space: Arc<dyn FreeSpace>,
    directory: PathBuf,
    check: Duration,
    probe_at_most: u64,
    measured: Option<Instant>,
    measuring: Backoff,
    probing: Backoff,
    want_probe: bool,
    task: Option<Task>,
    since: Option<TimestampMs>,
    aside: BTreeMap<ChannelId, Lost>,
    aside_max: usize,
    overflow: Option<(ChannelId, Lost)>,
    alarms: Option<Arc<dyn AlarmSink>>,
    log: LogId,
    status: Arc<DiskStatus>,
    warned_unmeasured: bool,
    warned_probe: bool,
}

/// Count one value received at `at` into `lost`.
fn count(lost: &mut Lost, at: TimestampMs) {
    lost.values = lost.values.saturating_add(1);
    lost.first = lost.first.min(at);
    lost.last = lost.last.max(at);
}

impl Pressure {
    pub(crate) fn new(
        policy: kyubi_adapter_contract::configuration::DiskPolicy,
        batch: BatchPolicy,
        space: Arc<dyn FreeSpace>,
        directory: PathBuf,
        log: LogId,
        alarms: Option<Arc<dyn AlarmSink>>,
        status: Arc<DiskStatus>,
    ) -> Self {
        let check = Duration::from_millis(policy.check_ms.get());
        let max = Duration::from_millis(policy.backoff_max_ms.get()).max(check);
        Self {
            gate: Gate::new(Reserve {
                bytes: policy.reserve_bytes.get(),
                percent: policy.reserve_percent.get(),
                resume_margin: policy.resume_margin_bytes.get(),
            }),
            space,
            directory,
            check,
            probe_at_most: u64::try_from(batch.max_bytes).unwrap_or(u64::MAX),
            measured: None,
            measuring: Backoff::new(check, max),
            probing: Backoff::new(check, max),
            want_probe: false,
            task: None,
            since: None,
            aside: BTreeMap::new(),
            aside_max: policy.set_aside_channels.get(),
            overflow: None,
            alarms,
            log,
            status,
            warned_unmeasured: false,
            warned_probe: false,
        }
    }

    /// Whether intake is paused.
    pub(crate) fn paused(&self) -> bool {
        self.gate.paused()
    }

    /// The measuring interval, for the loop's timer.
    pub(crate) fn interval(&self) -> Duration {
        self.check
    }

    /// Never waits: takes the result of a finished measurement or probe (returning the gaps to
    /// seal when it resumed intake), then starts the next one when it is due.
    pub(crate) async fn check(&mut self, now: TimestampMs) -> Vec<Record> {
        let mut gaps = Vec::new();
        if let Some(task) = self.task.take_if(|t| t.handle.is_finished()) {
            // Finished: this await returns at once.
            let done = task.handle.await;
            gaps = self.apply(done, task.probe, now);
        }
        if self.task.is_none() {
            self.start(Instant::now());
        }
        gaps
    }

    /// Measure now (and probe, when that asks for a probe that is due) and wait for the
    /// result, or for `stop`: at the start, so a disk already low pauses before the first
    /// batch.
    pub(crate) async fn settle(
        &mut self,
        now: TimestampMs,
        stop: &CancellationToken,
    ) -> Vec<Record> {
        let mut gaps = Vec::new();
        if self.task.is_none() {
            self.measured = None;
            self.start(Instant::now());
        }
        while let Some(mut task) = self.task.take() {
            let done = tokio::select! {
                biased;
                () = stop.cancelled() => {
                    self.task = Some(task);
                    break;
                }
                done = &mut task.handle => done,
            };
            gaps.extend(self.apply(done, task.probe, now));
            if !task.probe && self.want_probe && self.probing.due(Instant::now()) {
                self.start(Instant::now());
            }
        }
        gaps
    }

    /// Start a probe when one is wanted and due, else a measurement when one is due.
    fn start(&mut self, at: Instant) {
        let space = self.space.clone();
        let directory = self.directory.clone();
        if self.want_probe && self.probing.due(at) {
            let bytes = self.gate.probe_bytes(self.probe_at_most);
            self.want_probe = false;
            self.task = Some(Task {
                handle: tokio::task::spawn_blocking(move || {
                    Done::Probed(bytes, space.probe(&directory, bytes))
                }),
                probe: true,
            });
        } else if self
            .measured
            .is_none_or(|last| at.duration_since(last) >= self.check)
            && self.measuring.due(at)
        {
            self.measured = Some(at);
            self.task = Some(Task {
                handle: tokio::task::spawn_blocking(move || {
                    Done::Measured(space.measure(&directory))
                }),
                probe: false,
            });
        }
    }

    /// What a finished task changes.
    fn apply(
        &mut self,
        done: Result<Done, tokio::task::JoinError>,
        probe: bool,
        now: TimestampMs,
    ) -> Vec<Record> {
        let change = match done {
            Ok(Done::Measured(Ok(volume))) => {
                self.warned_unmeasured = false;
                self.measuring.succeeded();
                self.gate.observe(volume)
            }
            Ok(Done::Measured(Err(error))) => {
                if !std::mem::replace(&mut self.warned_unmeasured, true) {
                    tracing::warn!(
                        "free space on the log's volume cannot be measured: {error}; a pause \
                         ends once a probe write succeeds; measuring backs off"
                    );
                }
                self.measuring.failed(Instant::now());
                self.gate.unmeasured()
            }
            Ok(Done::Probed(_, Ok(()))) => {
                self.probing.succeeded();
                self.gate.probed(true)
            }
            Ok(Done::Probed(bytes, Err(error))) => {
                if !std::mem::replace(&mut self.warned_probe, true) {
                    tracing::warn!(
                        probe_bytes = bytes,
                        "the log's volume still refuses a probe write: {error}; intake stays \
                         paused, probes back off"
                    );
                }
                self.probing.failed(Instant::now());
                self.gate.probed(false)
            }
            Err(_) if probe => {
                self.probing.failed(Instant::now());
                self.gate.probed(false)
            }
            Err(_) => {
                self.measuring.failed(Instant::now());
                self.gate.unmeasured()
            }
        };
        if let Some(threshold) = self.gate.threshold() {
            self.status
                .threshold_bytes
                .store(threshold, Ordering::Relaxed);
        }
        if !probe {
            self.want_probe = change == Change::Probe;
        }
        let available = self.gate.last().map_or(0, |v| v.available);
        match change {
            Change::Paused => {
                self.pause(now, available);
                Vec::new()
            }
            Change::Resumed => {
                self.want_probe = false;
                self.resume(now, available)
            }
            Change::None | Change::Probe => Vec::new(),
        }
    }

    /// The disk refused a write for lack of room: pause at once.
    pub(crate) fn full(&mut self, now: TimestampMs) {
        if self.gate.full() {
            self.pause(now, self.gate.last().map_or(0, |v| v.available));
        }
    }

    fn pause(&mut self, now: TimestampMs, available: u64) {
        self.since = Some(now);
        self.status
            .paused_since_ms
            .store(now.get().max(1), Ordering::Release);
        self.status.set_aside.store(0, Ordering::Relaxed);
        let reserve = self.gate.floor().unwrap_or(0);
        tracing::error!(
            available_bytes = available,
            reserve_bytes = reserve,
            "free space on the log's volume is below the reserve: intake paused, outputs keep \
             delivering; values that cannot wait are counted into a disk-low gap"
        );
        if let Some(alarms) = &self.alarms {
            alarms.raise(Alarm {
                kind: AlarmKind::DiskLow {
                    available_bytes: available,
                    reserve_bytes: reserve,
                },
                location: AlarmSite::Log(self.log.clone()),
                raised_at: now,
            });
        }
    }

    fn resume(&mut self, now: TimestampMs, available: u64) -> Vec<Record> {
        self.warned_probe = false;
        let gaps = self.gaps(now);
        tracing::warn!(
            available_bytes = available,
            gaps = gaps.len(),
            "free space on the log's volume is back above the reserve: intake resumed"
        );
        self.status.paused_since_ms.store(0, Ordering::Release);
        self.status.set_aside.store(0, Ordering::Relaxed);
        gaps
    }

    /// What of `batch` is sealed now: everything while open; while paused, every record but
    /// the values, which are counted instead.
    pub(crate) fn admit(&mut self, batch: Vec<Record>) -> Vec<Record> {
        if !self.paused() {
            return batch;
        }
        batch
            .into_iter()
            .filter_map(|r| self.set_aside(r))
            .collect()
    }

    /// One record while paused: a value is counted and kept out; anything else is kept. Past
    /// `disk.set_aside_channels` channels, values are counted into the one overflow tally.
    pub(crate) fn set_aside(&mut self, record: Record) -> Option<Record> {
        if !self.paused() {
            return Some(record);
        }
        let Record::RawPayload(reading) = &record else {
            return Some(record);
        };
        let at = reading.t_wall;
        let channel = reading.channel.id();
        let first = Lost {
            values: 1,
            first: at,
            last: at,
        };
        if let Some(lost) = self.aside.get_mut(&channel) {
            count(lost, at);
        } else if self.aside.len() < self.aside_max {
            self.aside.insert(channel, first);
        } else if let Some((_, lost)) = &mut self.overflow {
            count(lost, at);
        } else {
            tracing::error!(
                channels = self.aside_max,
                "values of more channels than disk.set_aside_channels were set aside: those \
                 past it are counted into one overflow gap"
            );
            self.overflow = Some((channel, first));
        }
        self.status.set_aside.fetch_add(1, Ordering::Relaxed);
        None
    }

    /// The gaps for everything set aside: one `DiskLow` per counted channel and one `Overflow`
    /// (on the first channel past the bound) counting every value of the channels past it;
    /// empties the tally. Sealed on resume, and at the stop while still paused.
    pub(crate) fn gaps(&mut self, now: TimestampMs) -> Vec<Record> {
        let since = self.since.take().unwrap_or(now);
        let gap = |channel, cause, lost| {
            Record::DataGap(DataGap {
                channel,
                cause,
                last_seen: since,
                detected_at: now,
                lost: Some(lost),
            })
        };
        let mut gaps: Vec<Record> = std::mem::take(&mut self.aside)
            .into_iter()
            .map(|(channel, lost)| gap(channel, GapCause::DiskLow, lost))
            .collect();
        if let Some((channel, lost)) = self.overflow.take() {
            gaps.push(gap(channel, GapCause::Overflow, lost));
        }
        gaps
    }
}

/// The free bytes the reserve must hold: one disk-low gap per channel, framed, and one full
/// batch more (a new segment's header and the batches' framing).
pub(crate) fn reserve_needed(channels: usize, batch: BatchPolicy) -> u64 {
    let gap = Record::DataGap(DataGap {
        channel: ChannelId::from_hash(kyubi_core::Hash32::from_bytes([0; 32])),
        cause: GapCause::DiskLow,
        last_seen: TimestampMs::new(i64::MIN),
        detected_at: TimestampMs::new(i64::MAX),
        lost: Some(Lost {
            values: u64::MAX,
            first: TimestampMs::new(i64::MIN),
            last: TimestampMs::new(i64::MAX),
        }),
    });
    let gap = kyubi_wal::batcher::framed_len(&gap) as u64;
    u64::try_from(channels)
        .unwrap_or(u64::MAX)
        .saturating_mul(gap)
        .saturating_add(batch.max_bytes as u64)
}

/// Start refuses a reserve that cannot hold the disk-low gaps it is kept for.
///
/// # Errors
/// `disk.reserve_bytes` is smaller than [`reserve_needed`] for `channels`.
pub(crate) fn check_reserve(
    policy: &kyubi_adapter_contract::configuration::DiskPolicy,
    channels: usize,
    batch: BatchPolicy,
) -> anyhow::Result<()> {
    let needed = reserve_needed(channels, batch);
    let reserve = policy.reserve_bytes.get();
    if reserve < needed {
        anyhow::bail!(
            "the disk reserve of {reserve} bytes (disk.reserve_bytes) cannot hold a disk-low gap \
             for each of {channels} channels and one batch: it needs at least {needed} bytes"
        );
    }
    Ok(())
}

/// The error of a stop that could not seal what was set aside, saying exactly how much.
pub(crate) fn unstored_at_stop(error: anyhow::Error, gaps: &[Record]) -> anyhow::Error {
    let values: u64 = gaps
        .iter()
        .filter_map(|r| match r {
            Record::DataGap(gap) => gap.lost.map(|l| l.values),
            _ => None,
        })
        .fold(0, u64::saturating_add);
    error.context(format!(
        "{values} values set aside while the log's disk was low, on {} channels, could not be \
         stored as their disk-low gaps before the stop",
        gaps.len()
    ))
}

/// Whether an error, or one of its causes, is a write refused for lack of room.
pub(crate) fn is_full(error: &(dyn std::error::Error + 'static)) -> bool {
    let mut cause = Some(error);
    while let Some(error) = cause {
        if error
            .downcast_ref::<std::io::Error>()
            .is_some_and(kyubi_fs::free_space::is_full)
        {
            return true;
        }
        cause = error.source();
    }
    false
}

/// `error` as its store's owner says it: a write refused for lack of room becomes a typed
/// [`kyubi_fs::free_space::Full`] naming the store and what happened to the change, with the
/// cause kept; any other error is unchanged.
pub(crate) fn owned(error: anyhow::Error, store: &str, outcome: &str) -> anyhow::Error {
    if is_full(error.as_ref()) {
        error.context(kyubi_fs::free_space::Full {
            store: store.to_owned(),
            outcome: outcome.to_owned(),
        })
    } else {
        error
    }
}

#[cfg(test)]
impl Pressure {
    /// A reserve over a volume that always has room, for tests of other things.
    pub(crate) fn roomy() -> Self {
        struct Roomy;
        impl FreeSpace for Roomy {
            fn measure(&self, _: &std::path::Path) -> std::io::Result<kyubi_fs::VolumeBytes> {
                Ok(kyubi_fs::VolumeBytes {
                    total: u64::MAX,
                    free: u64::MAX,
                    available: u64::MAX,
                })
            }
            fn probe(&self, _: &std::path::Path, _: u64) -> std::io::Result<()> {
                Ok(())
            }
        }
        Self::new(
            kyubi_adapter_contract::configuration::DiskPolicy::default(),
            BatchPolicy {
                max_records: 1,
                max_bytes: 1,
                max_wait: Duration::from_millis(1),
            },
            Arc::new(Roomy),
            PathBuf::from("."),
            LogId::raw(kyubi_core::EdgeId::new("test").unwrap_or_else(|_| unreachable!())),
            None,
            Arc::default(),
        )
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use kyubi_core::{
        ChannelAddress, DeviceId, EdgeId, MonoNs, Payload, PayloadEncoding, RawReading, RunId,
        SourceChannel,
    };
    use std::sync::Mutex;
    use std::sync::atomic::AtomicBool;

    /// A volume whose free bytes the test sets, and whether it takes a probe write (a quota
    /// can refuse what the volume reports free); counts the probes.
    struct Volume(Mutex<u64>, AtomicBool, AtomicU64);
    impl Volume {
        fn new(available: u64) -> Arc<Self> {
            Arc::new(Self(
                Mutex::new(available),
                AtomicBool::new(true),
                AtomicU64::new(0),
            ))
        }
    }
    impl FreeSpace for Volume {
        fn measure(&self, _: &std::path::Path) -> std::io::Result<kyubi_fs::VolumeBytes> {
            let available = *self.0.lock().unwrap();
            Ok(kyubi_fs::VolumeBytes {
                total: 10_000,
                free: available,
                available,
            })
        }
        fn probe(&self, _: &std::path::Path, bytes: u64) -> std::io::Result<()> {
            assert_eq!(bytes, 300, "the probe writes one batch, within the margin");
            self.2.fetch_add(1, Ordering::Relaxed);
            if self.1.load(Ordering::Relaxed) {
                Ok(())
            } else {
                Err(std::io::Error::from(std::io::ErrorKind::QuotaExceeded))
            }
        }
    }

    #[derive(Default)]
    struct Raised(Mutex<Vec<Alarm>>);
    impl AlarmSink for Raised {
        fn raise(&self, alarm: Alarm) {
            self.0.lock().unwrap().push(alarm);
        }
    }

    fn policy() -> kyubi_adapter_contract::configuration::DiskPolicy {
        kyubi_adapter_contract::configuration::DiskPolicy {
            reserve_bytes: 1000.try_into().unwrap(),
            reserve_percent: 1.try_into().unwrap(),
            resume_margin_bytes: 500.try_into().unwrap(),
            check_ms: 10.try_into().unwrap(),
            backoff_max_ms: 40.try_into().unwrap(),
            set_aside_channels: 2.try_into().unwrap(),
        }
    }

    /// One batch of 300 bytes: the probe's bound, below the 500-byte margin.
    fn batch() -> BatchPolicy {
        BatchPolicy {
            max_records: 10,
            max_bytes: 300,
            max_wait: Duration::from_millis(1),
        }
    }

    fn go() -> CancellationToken {
        CancellationToken::new()
    }

    fn channel(address: &str) -> SourceChannel {
        SourceChannel {
            device: DeviceId::new("plc").unwrap(),
            adapter: "fixture".into(),
            address: ChannelAddress::new(address).unwrap(),
            encoding: PayloadEncoding::U32Be,
        }
    }

    fn reading(address: &str, at: i64) -> Record {
        Record::RawPayload(RawReading {
            channel: channel(address),
            payload: Payload::from(vec![0u8; 4]),
            run: RunId::new(1),
            t_wall: TimestampMs::new(at),
            t_mono: MonoNs::new(u64::try_from(at).unwrap()),
            t_origin: None,
            source_id: None,
            source_quality: None,
            late: None,
        })
    }

    #[tokio::test]
    async fn pause_counts_values_keeps_other_records_alarms_and_resumes_with_exact_gaps() {
        let volume = Volume::new(5000);
        let raised = Arc::new(Raised::default());
        let status = Arc::new(DiskStatus::default());
        let log = LogId::raw(EdgeId::new("e").unwrap());
        let mut disk = Pressure::new(
            policy(),
            batch(),
            volume.clone(),
            PathBuf::from("."),
            log.clone(),
            Some(raised.clone()),
            status.clone(),
        );
        let t = TimestampMs::new;
        assert!(disk.settle(t(1), &go()).await.is_empty());
        assert!(!disk.paused());
        assert_eq!(disk.admit(vec![reading("a", 1)]).len(), 1);

        *volume.0.lock().unwrap() = 999;
        assert!(disk.settle(t(100), &go()).await.is_empty());
        assert!(disk.paused());
        assert_eq!(status.paused_since_ms.load(Ordering::Acquire), 100);
        let alarms = raised.0.lock().unwrap().clone();
        assert!(matches!(
            alarms.as_slice(),
            [Alarm { kind: AlarmKind::DiskLow { available_bytes: 999, reserve_bytes: 1000 }, location: AlarmSite::Log(l), .. }] if *l == log
        ));

        let lifecycle = Record::DataGap(DataGap {
            channel: channel("a").id(),
            cause: GapCause::Disconnected,
            last_seen: t(1),
            detected_at: t(2),
            lost: None,
        });
        let kept = disk.admit(vec![
            reading("a", 110),
            reading("b", 111),
            lifecycle.clone(),
            reading("a", 150),
            reading("a", 120),
        ]);
        assert_eq!(kept, vec![lifecycle], "only the values are set aside");
        assert_eq!(status.set_aside.load(Ordering::Relaxed), 4);

        // Back to the reserve alone: still paused (margin).
        *volume.0.lock().unwrap() = 1200;
        assert!(disk.settle(t(190), &go()).await.is_empty());
        assert!(disk.paused());

        *volume.0.lock().unwrap() = 1500;
        let gaps = disk.settle(t(200), &go()).await;
        assert!(!disk.paused());
        assert_eq!(status.paused_since_ms.load(Ordering::Acquire), 0);
        let channel = |a: &str| channel(a).id();
        let mut expected = vec![
            Record::DataGap(DataGap {
                channel: channel("a"),
                cause: GapCause::DiskLow,
                last_seen: t(100),
                detected_at: t(200),
                lost: Some(Lost {
                    values: 3,
                    first: t(110),
                    last: t(150),
                }),
            }),
            Record::DataGap(DataGap {
                channel: channel("b"),
                cause: GapCause::DiskLow,
                last_seen: t(100),
                detected_at: t(200),
                lost: Some(Lost {
                    values: 1,
                    first: t(111),
                    last: t(111),
                }),
            }),
        ];
        let mut gaps = gaps;
        let key = |r: &Record| match r {
            Record::DataGap(g) => g.channel,
            _ => unreachable!(),
        };
        gaps.sort_by_key(key);
        expected.sort_by_key(key);
        assert_eq!(gaps, expected);
        assert_eq!(disk.admit(vec![reading("a", 201)]).len(), 1);
        assert_eq!(
            volume.2.load(Ordering::Relaxed),
            0,
            "a measured pause needs no probe"
        );
    }

    /// A refused write with room reported (a quota): paused, one alarm, and no resume at any
    /// number of checks while the probe is refused; refused probes back off, doubling from
    /// `check_ms` up to `backoff_max_ms`; the probe written resumes with the gap.
    #[tokio::test(start_paused = true)]
    async fn a_refused_write_resumes_only_once_probed_and_refused_probes_back_off() {
        let volume = Volume::new(5000);
        volume.1.store(false, Ordering::Relaxed);
        let raised = Arc::new(Raised::default());
        let status = Arc::new(DiskStatus::default());
        let mut disk = Pressure::new(
            policy(),
            batch(),
            volume.clone(),
            PathBuf::from("."),
            LogId::raw(EdgeId::new("e").unwrap()),
            Some(raised.clone()),
            status.clone(),
        );
        let t = TimestampMs::new;
        let probes = || volume.2.load(Ordering::Relaxed);
        let ms = Duration::from_millis;
        assert!(disk.settle(t(1), &go()).await.is_empty());
        disk.full(t(2));
        assert!(disk.paused());
        assert!(disk.admit(vec![reading("a", 3)]).is_empty());
        assert!(disk.settle(t(3), &go()).await.is_empty());
        assert_eq!(probes(), 1);
        for at in 4..20 {
            assert!(disk.settle(t(at), &go()).await.is_empty());
            disk.full(t(at));
            assert!(disk.paused(), "still paused at {at}");
        }
        assert_eq!(probes(), 1, "no probe again inside its backoff");
        for (wait, total) in [(10, 2), (20, 3), (40, 4), (40, 5)] {
            tokio::time::advance(ms(wait - 1)).await;
            assert!(disk.settle(t(20), &go()).await.is_empty());
            assert_eq!(probes(), total - 1, "not before {wait} ms");
            tokio::time::advance(ms(1)).await;
            assert!(disk.settle(t(20), &go()).await.is_empty());
            assert_eq!(probes(), total, "after {wait} ms");
            assert!(disk.paused());
        }
        assert_eq!(raised.0.lock().unwrap().len(), 1, "one alarm for the pause");
        // Below the margin a probe is not even tried, also when one is due.
        tokio::time::advance(ms(40)).await;
        *volume.0.lock().unwrap() = 1200;
        assert!(disk.settle(t(20), &go()).await.is_empty());
        assert_eq!(probes(), 5);
        *volume.0.lock().unwrap() = 5000;
        volume.1.store(true, Ordering::Relaxed);
        let gaps = disk.settle(t(21), &go()).await;
        assert!(!disk.paused());
        assert_eq!(status.paused_since_ms.load(Ordering::Acquire), 0);
        assert!(matches!(
            gaps.as_slice(),
            [Record::DataGap(DataGap {
                cause: GapCause::DiskLow,
                lost: Some(Lost { values: 1, .. }),
                ..
            })]
        ));
    }

    /// A probe that hangs (a stuck volume) never holds a check: it runs on its own task, the
    /// loop only polls; the start's settle returns at the stop.
    #[tokio::test]
    async fn a_hung_probe_never_holds_a_check_or_the_stop() {
        struct Hung(Mutex<std::sync::mpsc::Receiver<()>>, AtomicU64);
        impl FreeSpace for Hung {
            fn measure(&self, _: &std::path::Path) -> std::io::Result<kyubi_fs::VolumeBytes> {
                Ok(kyubi_fs::VolumeBytes {
                    total: 10_000,
                    free: 5000,
                    available: 5000,
                })
            }
            fn probe(&self, _: &std::path::Path, _: u64) -> std::io::Result<()> {
                self.1.fetch_add(1, Ordering::Relaxed);
                let _ = self.0.lock().unwrap().recv();
                Ok(())
            }
        }
        let (release, hold) = std::sync::mpsc::channel();
        let hung = Arc::new(Hung(Mutex::new(hold), AtomicU64::new(0)));
        let mut disk = Pressure::new(
            policy(),
            batch(),
            hung.clone(),
            PathBuf::from("."),
            LogId::raw(EdgeId::new("e").unwrap()),
            None,
            Arc::default(),
        );
        let t = TimestampMs::new;
        let at_once = Duration::from_secs(1);
        assert!(disk.settle(t(1), &go()).await.is_empty());
        disk.full(t(2));
        tokio::time::timeout(Duration::from_secs(10), async {
            while hung.1.load(Ordering::Relaxed) == 0 {
                let checked = tokio::time::timeout(at_once, disk.check(t(3))).await;
                assert!(checked.expect("a check never waits").is_empty());
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        })
        .await
        .expect("the probe starts");
        for at in 4..50 {
            let checked = tokio::time::timeout(at_once, disk.check(t(at))).await;
            assert!(
                checked
                    .expect("a hung probe never holds a check")
                    .is_empty()
            );
            assert!(disk.paused());
        }
        let stopped = go();
        stopped.cancel();
        let settled = tokio::time::timeout(at_once, disk.settle(t(50), &stopped)).await;
        assert!(settled.expect("the stop is served").is_empty());
        assert_eq!(
            hung.1.load(Ordering::Relaxed),
            1,
            "one probe in flight at a time"
        );
        release.send(()).unwrap();
        let gaps = disk.settle(t(51), &go()).await;
        assert!(!disk.paused(), "the probe written resumes");
        assert!(gaps.is_empty(), "nothing was set aside");
    }

    /// Past `set_aside_channels` channels the values are not tracked per channel: they are
    /// counted into one overflow gap on the first channel past the bound.
    #[tokio::test]
    async fn the_set_aside_tally_is_bounded_with_a_counted_overflow_gap() {
        let volume = Volume::new(999);
        let mut disk = Pressure::new(
            policy(),
            batch(),
            volume,
            PathBuf::from("."),
            LogId::raw(EdgeId::new("e").unwrap()),
            None,
            Arc::default(),
        );
        let t = TimestampMs::new;
        assert!(disk.settle(t(1), &go()).await.is_empty());
        assert!(disk.paused());
        let kept = disk.admit(vec![
            reading("a", 10),
            reading("b", 11),
            reading("c", 12),
            reading("a", 13),
            reading("d", 14),
            reading("c", 15),
        ]);
        assert!(kept.is_empty());
        let gaps = disk.gaps(t(20));
        let said: Vec<_> = gaps
            .iter()
            .map(|r| match r {
                Record::DataGap(g) => (
                    g.channel,
                    g.cause,
                    g.lost.map(|l| (l.values, l.first, l.last)),
                ),
                _ => unreachable!(),
            })
            .collect();
        let mut tracked = vec![
            (
                channel("a").id(),
                GapCause::DiskLow,
                Some((2, t(10), t(13))),
            ),
            (
                channel("b").id(),
                GapCause::DiskLow,
                Some((1, t(11), t(11))),
            ),
        ];
        tracked.sort_by_key(|g| g.0);
        tracked.push((
            channel("c").id(),
            GapCause::Overflow,
            Some((3, t(12), t(15))),
        ));
        assert_eq!(said, tracked);
    }

    #[test]
    fn backoff_doubles_to_its_maximum_and_a_success_resets_it() {
        let ms = Duration::from_millis;
        let now = Instant::now();
        let mut backoff = Backoff::new(ms(10), ms(25));
        assert!(backoff.due(now));
        let waits: Vec<_> = (0..4)
            .map(|_| {
                let wait = backoff.wait;
                backoff.failed(now);
                assert!(!backoff.due(now + wait - ms(1)));
                assert!(backoff.due(now + wait));
                wait
            })
            .collect();
        assert_eq!(waits, vec![ms(10), ms(20), ms(25), ms(25)]);
        backoff.succeeded();
        assert!(backoff.due(now));
        assert_eq!(backoff.wait, ms(10));
    }

    #[test]
    fn the_reserve_holds_one_gap_per_channel_and_a_batch_or_start_refuses() {
        let batch = BatchPolicy {
            max_records: 10,
            max_bytes: 4096,
            max_wait: std::time::Duration::from_millis(1),
        };
        let one = reserve_needed(1, batch) - 4096;
        let gap = Record::DataGap(DataGap {
            channel: channel("a").id(),
            cause: GapCause::DiskLow,
            last_seen: TimestampMs::new(1),
            detected_at: TimestampMs::new(2),
            lost: Some(Lost {
                values: 3,
                first: TimestampMs::new(1),
                last: TimestampMs::new(2),
            }),
        });
        assert_eq!(one, kyubi_wal::batcher::framed_len(&gap) as u64);
        let needed = reserve_needed(1000, batch);
        assert_eq!(needed, 1000 * one + 4096);
        let mut sized = policy();
        sized.reserve_bytes = needed.try_into().unwrap();
        check_reserve(&sized, 1000, batch).unwrap();
        sized.reserve_bytes = (needed - 1).try_into().unwrap();
        let refused = check_reserve(&sized, 1000, batch).unwrap_err().to_string();
        assert_eq!(
            refused,
            format!(
                "the disk reserve of {} bytes (disk.reserve_bytes) cannot hold a disk-low gap for \
                 each of 1000 channels and one batch: it needs at least {needed} bytes",
                needed - 1
            )
        );
    }

    #[test]
    fn a_stop_that_cannot_seal_the_set_aside_says_how_many_values() {
        let gap = |values| {
            Record::DataGap(DataGap {
                channel: channel("a").id(),
                cause: GapCause::DiskLow,
                last_seen: TimestampMs::new(1),
                detected_at: TimestampMs::new(2),
                lost: Some(Lost {
                    values,
                    first: TimestampMs::new(1),
                    last: TimestampMs::new(2),
                }),
            })
        };
        let said = unstored_at_stop(anyhow::anyhow!("disk full"), &[gap(3), gap(4)]);
        assert_eq!(
            said.to_string(),
            "7 values set aside while the log's disk was low, on 2 channels, could not be stored \
             as their disk-low gaps before the stop"
        );
    }

    #[test]
    fn a_full_disk_is_found_through_the_error_chain() {
        let full = std::io::Error::from(std::io::ErrorKind::StorageFull);
        let wrapped = kyubi_core::LogStoreError::Storage(Box::new(full));
        assert!(is_full(&wrapped));
        let other = kyubi_core::LogStoreError::Storage(Box::new(std::io::Error::other("eio")));
        assert!(!is_full(&other));
    }

    #[test]
    fn a_store_owner_names_a_full_disk_and_keeps_other_errors() {
        let full = anyhow::Error::new(std::io::Error::from(std::io::ErrorKind::StorageFull));
        let said = owned(full, "mapping store", "the change was not made");
        assert_eq!(
            said.downcast_ref::<kyubi_fs::free_space::Full>()
                .map(ToString::to_string),
            Some("the disk holding the mapping store is full: the change was not made".into())
        );
        assert!(is_full(said.as_ref()), "the cause is kept");
        let other = owned(anyhow::anyhow!("locked"), "mapping store", "x");
        assert!(other.downcast_ref::<kyubi_fs::free_space::Full>().is_none());
    }

    /// Measuring fails for good: an open gate stays open, failed measurements back off, and a
    /// pause from a refused write still ends once a probe write succeeds, with its gap.
    #[tokio::test(start_paused = true)]
    async fn a_pause_on_a_volume_that_cannot_be_measured_resumes_on_a_probe() {
        struct Broken(AtomicBool, AtomicU64);
        impl FreeSpace for Broken {
            fn measure(&self, _: &std::path::Path) -> std::io::Result<kyubi_fs::VolumeBytes> {
                self.1.fetch_add(1, Ordering::Relaxed);
                Err(std::io::Error::other("no statvfs"))
            }
            fn probe(&self, _: &std::path::Path, _: u64) -> std::io::Result<()> {
                if self.0.load(Ordering::Relaxed) {
                    Ok(())
                } else {
                    Err(std::io::Error::from(std::io::ErrorKind::StorageFull))
                }
            }
        }
        let broken = Arc::new(Broken(AtomicBool::new(false), AtomicU64::new(0)));
        let measures = || broken.1.load(Ordering::Relaxed);
        let mut disk = Pressure::new(
            policy(),
            batch(),
            broken.clone(),
            PathBuf::from("."),
            LogId::raw(EdgeId::new("e").unwrap()),
            None,
            Arc::default(),
        );
        let t = TimestampMs::new;
        assert!(disk.settle(t(1), &go()).await.is_empty());
        assert!(!disk.paused());
        assert_eq!(measures(), 1);
        disk.full(t(2));
        assert!(disk.paused());
        assert!(disk.admit(vec![reading("a", 3)]).is_empty());
        assert!(disk.settle(t(3), &go()).await.is_empty());
        assert_eq!(measures(), 1, "a failed measurement backs off");
        tokio::time::advance(Duration::from_millis(10)).await;
        assert!(disk.settle(t(4), &go()).await.is_empty());
        assert_eq!(measures(), 2);
        assert!(disk.paused(), "the probe is refused");
        broken.0.store(true, Ordering::Relaxed);
        assert!(disk.settle(t(5), &go()).await.is_empty());
        assert!(disk.paused(), "nothing is due yet");
        tokio::time::advance(Duration::from_millis(20)).await;
        let gaps = disk.settle(t(6), &go()).await;
        assert_eq!(measures(), 3);
        assert!(!disk.paused());
        assert!(matches!(
            gaps.as_slice(),
            [Record::DataGap(DataGap { cause: GapCause::DiskLow, last_seen, lost: Some(Lost { values: 1, .. }), .. })] if last_seen.get() == 2
        ));
    }
}
