//! Free space around the sealing loop (hole 57): the reserve gate from kyubi-fs, measured
//! through the injected free-space port, wrapping the one append path in `run::seal`.
//!
//! Below the reserve intake pauses. Sources acknowledged after sealing (a replay position)
//! and history recovery are simply not served, so they wait and lose nothing. Values from
//! sources that cannot wait are set aside: counted per channel with the receive times of the
//! first and last, and sealed as one `DiskLow` gap per channel when intake resumes (or at the
//! stop) — a few bytes the reserve always holds: start refuses a reserve smaller than one such
//! gap per channel and one full batch more. Every other record (gaps, lifecycle) is still
//! sealed. Outputs read the log independently and keep delivering meanwhile.
//!
//! A pause from a write the disk refused resumes only once a measurement shows the margin free
//! and a probe write of the margin succeeds (a quota can refuse what a measurement reports
//! free); a volume that cannot be measured resumes on the probe alone. One alarm per pause.
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use kyubi_core::{
    Alarm, AlarmKind, AlarmSink, AlarmSite, ChannelId, DataGap, GapCause, LogId, Lost, Record,
    TimestampMs,
};
use kyubi_fs::free_space::{Change, FreeSpace, Gate, Reserve};
use kyubi_wal::BatchPolicy;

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

/// The reserve around the sealing loop.
pub(crate) struct Pressure {
    gate: Gate,
    space: Arc<dyn FreeSpace>,
    directory: PathBuf,
    check: Duration,
    measured: Option<Instant>,
    since: Option<TimestampMs>,
    aside: BTreeMap<ChannelId, Lost>,
    alarms: Option<Arc<dyn AlarmSink>>,
    log: LogId,
    status: Arc<DiskStatus>,
    warned_unmeasured: bool,
    warned_probe: bool,
}

impl Pressure {
    pub(crate) fn new(
        policy: kyubi_adapter_contract::configuration::DiskPolicy,
        space: Arc<dyn FreeSpace>,
        directory: PathBuf,
        log: LogId,
        alarms: Option<Arc<dyn AlarmSink>>,
        status: Arc<DiskStatus>,
    ) -> Self {
        Self {
            gate: Gate::new(Reserve {
                bytes: policy.reserve_bytes.get(),
                percent: policy.reserve_percent.get(),
                resume_margin: policy.resume_margin_bytes.get(),
            }),
            space,
            directory,
            check: Duration::from_millis(policy.check_ms.get()),
            measured: None,
            since: None,
            aside: BTreeMap::new(),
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

    /// Measure when the last measurement is older than the interval (or `now` is forced);
    /// returns the gaps to seal when this resumed intake. A volume that cannot be measured is
    /// said once and leaves an open gate open; a paused one then resumes on a probe write.
    pub(crate) async fn check(&mut self, force: bool, now: TimestampMs) -> Vec<Record> {
        if !force && self.measured.is_some_and(|at| at.elapsed() < self.check) {
            return Vec::new();
        }
        self.measured = Some(Instant::now());
        let space = self.space.clone();
        let directory = self.directory.clone();
        let measured = tokio::task::spawn_blocking(move || space.measure(&directory)).await;
        let change = match measured {
            Ok(Ok(volume)) => {
                self.warned_unmeasured = false;
                self.gate.observe(volume)
            }
            Ok(Err(error)) => {
                if !std::mem::replace(&mut self.warned_unmeasured, true) {
                    tracing::warn!(
                        "free space on the log's volume cannot be measured: {error}; a pause \
                         ends once a probe write of the resume margin succeeds"
                    );
                }
                self.gate.unmeasured()
            }
            Err(_) => self.gate.unmeasured(),
        };
        if let Some(threshold) = self.gate.threshold() {
            self.status
                .threshold_bytes
                .store(threshold, Ordering::Relaxed);
        }
        let change = match change {
            Change::Probe => self.probe().await,
            change => change,
        };
        let available = self.gate.last().map_or(0, |v| v.available);
        match change {
            Change::Paused => {
                self.pause(now, available);
                Vec::new()
            }
            Change::Resumed => self.resume(now, available),
            Change::None | Change::Probe => Vec::new(),
        }
    }

    /// Write the resume margin as a probe; resumes the gate once it is written. A refused probe
    /// is said once per pause.
    async fn probe(&mut self) -> Change {
        let space = self.space.clone();
        let directory = self.directory.clone();
        let bytes = self.gate.probe_bytes();
        let written = tokio::task::spawn_blocking(move || space.probe(&directory, bytes)).await;
        match written {
            Ok(Ok(())) => self.gate.probed(true),
            Ok(Err(error)) => {
                if !std::mem::replace(&mut self.warned_probe, true) {
                    tracing::warn!(
                        probe_bytes = bytes,
                        "the log's volume still refuses a write of the resume margin: {error}; \
                         intake stays paused"
                    );
                }
                self.gate.probed(false)
            }
            Err(_) => self.gate.probed(false),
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

    /// One record while paused: a value is counted and kept out; anything else is kept.
    pub(crate) fn set_aside(&mut self, record: Record) -> Option<Record> {
        if !self.paused() {
            return Some(record);
        }
        let Record::RawPayload(reading) = &record else {
            return Some(record);
        };
        let at = reading.t_wall;
        self.aside
            .entry(reading.channel.id())
            .and_modify(|lost| {
                lost.values = lost.values.saturating_add(1);
                lost.first = lost.first.min(at);
                lost.last = lost.last.max(at);
            })
            .or_insert(Lost {
                values: 1,
                first: at,
                last: at,
            });
        self.status.set_aside.fetch_add(1, Ordering::Relaxed);
        None
    }

    /// The `DiskLow` gaps for everything set aside, one per channel; empties the tally. Sealed
    /// on resume, and at the stop while still paused.
    pub(crate) fn gaps(&mut self, now: TimestampMs) -> Vec<Record> {
        let since = self.since.take().unwrap_or(now);
        std::mem::take(&mut self.aside)
            .into_iter()
            .map(|(channel, lost)| {
                Record::DataGap(DataGap {
                    channel,
                    cause: GapCause::DiskLow,
                    last_seen: since,
                    detected_at: now,
                    lost: Some(lost),
                })
            })
            .collect()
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
            assert_eq!(bytes, 500, "the probe writes the resume margin");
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
            check_ms: 1.try_into().unwrap(),
        }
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
            volume.clone(),
            PathBuf::from("."),
            log.clone(),
            Some(raised.clone()),
            status.clone(),
        );
        let t = TimestampMs::new;
        assert!(disk.check(true, t(1)).await.is_empty());
        assert!(!disk.paused());
        assert_eq!(disk.admit(vec![reading("a", 1)]).len(), 1);

        *volume.0.lock().unwrap() = 999;
        assert!(disk.check(true, t(100)).await.is_empty());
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
        assert!(disk.check(true, t(190)).await.is_empty());
        assert!(disk.paused());

        *volume.0.lock().unwrap() = 1500;
        let gaps = disk.check(true, t(200)).await;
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
    /// number of checks while the probe is refused; the probe written resumes with the gap.
    #[tokio::test]
    async fn a_refused_write_resumes_only_once_the_margin_is_measured_and_probed() {
        let volume = Volume::new(5000);
        volume.1.store(false, Ordering::Relaxed);
        let raised = Arc::new(Raised::default());
        let status = Arc::new(DiskStatus::default());
        let mut disk = Pressure::new(
            policy(),
            volume.clone(),
            PathBuf::from("."),
            LogId::raw(EdgeId::new("e").unwrap()),
            Some(raised.clone()),
            status.clone(),
        );
        let t = TimestampMs::new;
        assert!(disk.check(true, t(1)).await.is_empty());
        disk.full(t(2));
        assert!(disk.paused());
        assert!(disk.admit(vec![reading("a", 3)]).is_empty());
        for at in 4..20 {
            assert!(disk.check(true, t(at)).await.is_empty());
            disk.full(t(at));
            assert!(disk.paused(), "still paused at {at}");
        }
        assert_eq!(volume.2.load(Ordering::Relaxed), 16);
        assert_eq!(raised.0.lock().unwrap().len(), 1, "one alarm for the pause");
        // Below the margin a probe is not even tried.
        *volume.0.lock().unwrap() = 1200;
        assert!(disk.check(true, t(20)).await.is_empty());
        assert_eq!(volume.2.load(Ordering::Relaxed), 16);
        *volume.0.lock().unwrap() = 5000;
        volume.1.store(true, Ordering::Relaxed);
        let gaps = disk.check(true, t(21)).await;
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

    /// Measuring fails for good: an open gate stays open, and a pause from a refused write still
    /// ends once a probe write succeeds, with its gap.
    #[tokio::test]
    async fn a_pause_on_a_volume_that_cannot_be_measured_resumes_on_a_probe() {
        struct Broken(AtomicBool);
        impl FreeSpace for Broken {
            fn measure(&self, _: &std::path::Path) -> std::io::Result<kyubi_fs::VolumeBytes> {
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
        let broken = Arc::new(Broken(AtomicBool::new(false)));
        let mut disk = Pressure::new(
            policy(),
            broken.clone(),
            PathBuf::from("."),
            LogId::raw(EdgeId::new("e").unwrap()),
            None,
            Arc::default(),
        );
        assert!(disk.check(true, TimestampMs::new(1)).await.is_empty());
        assert!(!disk.paused());
        disk.full(TimestampMs::new(2));
        assert!(disk.paused());
        assert!(disk.admit(vec![reading("a", 3)]).is_empty());
        assert!(disk.check(true, TimestampMs::new(4)).await.is_empty());
        assert!(disk.paused(), "the probe is refused");
        broken.0.store(true, Ordering::Relaxed);
        let gaps = disk.check(true, TimestampMs::new(5)).await;
        assert!(!disk.paused());
        assert!(matches!(
            gaps.as_slice(),
            [Record::DataGap(DataGap { cause: GapCause::DiskLow, last_seen, lost: Some(Lost { values: 1, .. }), .. })] if last_seen.get() == 2
        ));
    }
}
