//! Self-adjusting batch size and in-flight window, like TCP congestion control: grow a step
//! while confirmations stay steady (additive increase), cut sharply on a timeout, a refusal,
//! an error or rising latency (multiplicative decrease). Every factor is a host setting.
use kyubi_adapter_contract::{
    adapter_sink::{DeliveryPolicy, HostPolicy},
    operations::DeliverySizes,
};
use std::{sync::Arc, time::Duration};

/// Why a batch held fewer records than the current size allows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Filled {
    /// It held the whole size.
    Full,
    /// The log had no more records yet; nothing is learned about a bigger batch.
    Head,
    /// Its bytes reached the request or the memory budget; the size cannot usefully grow.
    Bytes,
}

/// One destination's current sizes and what it measured.
#[derive(Clone, Debug)]
pub(crate) struct Sizes {
    batch: usize,
    window: usize,
    floor: (usize, usize),
    ceiling: (usize, usize),
    grow: (usize, usize),
    grow_after: u32,
    keep_percent: usize,
    /// Natural log of the rise factor: compared in log space.
    rise: f64,
    weight: f64,
    target: Duration,
    /// Smoothed natural log of seconds per record. In log space one slow first batch (a
    /// connection made inside it) fades in a few confirmations instead of dozens.
    steady: Option<f64>,
    /// Smoothed spread of that log around `steady`: a destination whose confirmations always
    /// vary this much is steady, not rising. One deviation adds at most the rise threshold,
    /// so a one-off outlier or a real change does not widen what counts as normal.
    spread: f64,
    /// Smoothed seconds per batch.
    latency: Option<f64>,
    /// Smoothed records per second.
    rate: Option<f64>,
    /// Steady confirmations since the sizes last changed.
    calm: u32,
    /// Confirmations since the last cut for rising latency.
    since_cut: u32,
}

impl Sizes {
    /// Start from the package's numbers, inside the host's floors and ceilings.
    pub(crate) fn new(start: &DeliveryPolicy, ceiling: &DeliveryPolicy, host: &HostPolicy) -> Self {
        let floor = (host.min_batch_records.get(), host.min_in_flight.get());
        let ceiling = (
            ceiling.batch_records.get().max(floor.0),
            ceiling.in_flight.get().max(floor.1),
        );
        Self {
            batch: start.batch_records.get().clamp(floor.0, ceiling.0),
            window: start.in_flight.get().clamp(floor.1, ceiling.1),
            floor,
            ceiling,
            grow: (host.grow_batch_records.get(), host.grow_in_flight.get()),
            grow_after: host.grow_after.get(),
            keep_percent: usize::from(host.keep_percent),
            rise: (1.0 + f64::from(host.latency_rise_percent.get()) / 100.0).ln(),
            weight: f64::from(host.smoothing_percent) / 100.0,
            target: Duration::from_millis(start.ack_timeout_ms.get())
                .mul_f64(f64::from(host.ack_target_percent) / 100.0),
            steady: None,
            spread: 0.0,
            latency: None,
            rate: None,
            calm: 0,
            since_cut: u32::MAX,
        }
    }
    /// Records the next batch may hold.
    pub(crate) fn batch(&self) -> usize {
        self.batch
    }
    /// Unconfirmed messages the package may keep on the wire; never more than one batch.
    pub(crate) fn window(&self) -> usize {
        self.window.min(self.batch).max(self.floor.1)
    }
    /// The destination used fewer messages in flight than asked: that is its own limit.
    pub(crate) fn native_window(&mut self, applied: usize) {
        if applied < self.window() {
            self.ceiling.1 = applied.max(self.floor.1);
            self.window = self.window.min(self.ceiling.1);
        }
    }
    /// The smallest batch.
    pub(crate) fn smallest(&self) -> usize {
        self.floor.0
    }
    /// Multiplicative decrease, never below the floors.
    pub(crate) fn cut(&mut self, sent: usize) {
        let keep = |size: usize| size.saturating_mul(self.keep_percent) / 100;
        self.batch = keep(self.batch.min(sent.max(1))).max(self.floor.0);
        self.window = keep(self.window).max(self.floor.1);
        self.calm = 0;
    }
    /// A confirmed batch of `records`, acknowledged after `elapsed`.
    pub(crate) fn confirmed(&mut self, records: usize, elapsed: Duration, filled: Filled) {
        let records = records.max(1);
        let seconds = elapsed.as_secs_f64().max(1e-9);
        let per_record = (seconds / records as f64).ln();
        let smooth = |old: Option<f64>, new: f64| {
            Some(old.map_or(new, |old| old + self.weight * (new - old)))
        };
        // Like TCP's retransmission timer: what counts as rising is measured from the
        // steady time plus its usual spread.
        let rising = self
            .steady
            .is_some_and(|steady| per_record > steady + self.spread + self.rise);
        if let Some(steady) = self.steady {
            let deviation = (per_record - steady).abs().min(self.rise);
            self.spread += self.weight * (deviation - self.spread);
        }
        self.steady = smooth(self.steady, per_record);
        self.latency = smooth(self.latency, seconds);
        self.rate = smooth(self.rate, records as f64 / seconds);
        self.since_cut = self.since_cut.saturating_add(1);
        if rising && self.since_cut > self.grow_after {
            self.cut(records);
            self.since_cut = 0;
            return;
        }
        if filled == Filled::Bytes {
            // At the memory ceiling: hold what fits, never past it.
            self.batch = records.clamp(self.floor.0, self.ceiling.0);
            self.calm = 0;
            return;
        }
        if rising || filled == Filled::Head || elapsed >= self.target {
            self.calm = 0;
            return;
        }
        self.calm = self.calm.saturating_add(1);
        if self.calm >= self.grow_after {
            self.calm = 0;
            self.batch = self.batch.saturating_add(self.grow.0).min(self.ceiling.0);
            self.window = self.window.saturating_add(self.grow.1).min(self.ceiling.1);
        }
    }
    /// The normalised baseline for the contract fixture's relative slowdown. A smoothed
    /// batch latency divided by today's batch limit is not this value: earlier batches
    /// may have contained fewer records.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn per_record_latency(&self) -> Option<Duration> {
        self.steady
            .map(|seconds| Duration::from_secs_f64(seconds.exp()))
    }

    /// What status shows.
    pub(crate) fn report(&self, windowed: bool) -> DeliverySizes {
        DeliverySizes {
            batch_records: self.batch,
            in_flight: windowed.then(|| self.window()),
            latency: Duration::from_secs_f64(self.latency.unwrap_or(0.0)),
            records_per_second: self.rate.unwrap_or(0.0).round() as u64,
        }
    }
}

/// Bytes of batches waiting for confirmation, shared by every destination of one host.
/// A batch takes its bytes before it is sent and gives them back when it is answered.
#[derive(Debug)]
pub struct MemoryBudget {
    bytes: usize,
    free: tokio::sync::Semaphore,
}
impl MemoryBudget {
    /// A budget of `bytes`, from the host settings (`delivery_memory_bytes`).
    pub fn new(bytes: std::num::NonZeroUsize) -> Arc<Self> {
        let bytes = bytes.get().min(tokio::sync::Semaphore::MAX_PERMITS);
        Arc::new(Self {
            bytes,
            free: tokio::sync::Semaphore::new(bytes),
        })
    }
    /// The whole budget.
    pub fn bytes(&self) -> usize {
        self.bytes
    }
    /// Bytes no batch holds now.
    pub fn available(&self) -> usize {
        self.free.available_permits()
    }
    /// Hold `bytes` until the returned guard is dropped; waits while other batches hold them.
    pub(crate) async fn take(&self, bytes: usize) -> Option<tokio::sync::SemaphorePermit<'_>> {
        let bytes = u32::try_from(bytes.clamp(1, self.bytes)).ok()?;
        self.free.acquire_many(bytes).await.ok()
    }
}

#[cfg(test)]
mod tests {
    use super::{Filled, Sizes};
    use std::time::Duration;

    fn sizes(start_batch: usize, start_window: usize) -> Sizes {
        let host = kyubi_config::installed_sinks::destination_host(None, "test").unwrap();
        let ceiling: kyubi_adapter_contract::adapter_sink::DeliveryPolicy =
            toml::from_str(include_str!("../../../config/sink-process-defaults.toml")).unwrap();
        let mut start = ceiling.clone();
        start.batch_records = start_batch.try_into().unwrap();
        start.in_flight = start_window.try_into().unwrap();
        start.ack_timeout_ms = 10_000.try_into().unwrap();
        Sizes::new(&start, &ceiling, &host)
    }
    const MS: Duration = Duration::from_millis(1);

    #[test]
    fn steady_confirmations_grow_additively_up_to_the_ceiling_not_past_it() {
        let mut s = sizes(64, 8);
        let mut last = s.batch();
        for _ in 0..1000 {
            let batch = s.batch();
            s.confirmed(
                batch,
                MS * u32::try_from(batch).unwrap() / 100,
                Filled::Full,
            );
            assert!(s.batch() <= last + 32, "one additive step at a time");
            last = s.batch();
        }
        assert_eq!(s.batch(), 1024, "host ceiling");
        assert_eq!(s.window(), 1024);
    }
    #[test]
    fn rising_latency_timeouts_and_errors_cut_sharply_to_the_floor_at_most() {
        let mut s = sizes(512, 64);
        for _ in 0..10 {
            s.confirmed(512, 50 * MS, Filled::Full);
        }
        let before = s.batch();
        s.confirmed(before, 500 * MS, Filled::Full);
        assert_eq!(s.batch(), before / 2, "multiplicative decrease");
        for _ in 0..40 {
            s.cut(s.batch());
        }
        assert_eq!((s.batch(), s.window()), (1, 1), "never below the floors");
    }
    #[test]
    fn settings_that_cannot_work_are_refused_by_name() {
        let ceiling: kyubi_adapter_contract::adapter_sink::DeliveryPolicy =
            toml::from_str(include_str!("../../../config/sink-process-defaults.toml")).unwrap();
        let shipped = kyubi_config::installed_sinks::destination_host(None, "test").unwrap();
        assert!(shipped.validate(&ceiling).is_ok());
        for (change, name) in [
            ("keep_percent = 100", "keep_percent"),
            ("smoothing_percent = 0", "smoothing_percent"),
            ("ack_target_percent = 101", "ack_target_percent"),
            ("min_in_flight = 100000", "min_in_flight"),
            ("delivery_memory_bytes = 1", "delivery_memory_bytes"),
        ] {
            let key = change.split(' ').next().unwrap();
            let site: String = kyubi_config::installed_sinks::DESTINATION_HOST
                .lines()
                .filter(|line| !line.starts_with(key))
                .chain([change])
                .collect::<Vec<_>>()
                .join("\n");
            let host =
                kyubi_config::installed_sinks::destination_host(Some(&site), "test").unwrap();
            let refused = host.validate(&ceiling).unwrap_err();
            assert!(refused.contains(name), "{refused}");
        }
    }
    #[test]
    fn a_slow_first_batch_does_not_hide_a_later_slowdown() {
        // The first batch carries a two-second connection; then 0.2 ms per record.
        let mut s = sizes(256, 64);
        s.confirmed(2, 2000 * MS, Filled::Full);
        for _ in 0..12 {
            let batch = s.batch();
            s.confirmed(batch, MS * u32::try_from(batch).unwrap() / 5, Filled::Full);
        }
        let before = s.batch();
        s.confirmed(
            before,
            MS * u32::try_from(before).unwrap() * 2,
            Filled::Full,
        );
        assert!(s.batch() < before, "{} after {before}", s.batch());
    }

    #[test]
    fn a_relative_slowdown_uses_normalised_samples_when_batch_sizes_change() {
        let mut s = sizes(256, 64);
        // Several small head batches establish the per-record cost, then full batches
        // confirm at the same batch latency. Their different record counts matter.
        for _ in 0..8 {
            s.confirmed(1, 100 * MS, Filled::Head);
        }
        for _ in 0..3 {
            let batch = s.batch();
            s.confirmed(batch, 100 * MS, Filled::Full);
        }
        let before = s.batch();
        let records = u32::try_from(before).unwrap();
        let mixed_units = s.report(false).latency / records;
        let measured = s.per_record_latency().unwrap();
        assert!(measured > mixed_units);
        let mut understated = s.clone();
        understated.confirmed(before, mixed_units * 4 * records, Filled::Full);
        assert!(
            understated.batch() >= before,
            "the old fixture need not cause a rise"
        );
        s.confirmed(before, measured * 4 * records, Filled::Full);
        assert!(
            s.batch() < before,
            "a real measured slowdown must cut the batch"
        );
    }
    #[test]
    fn a_destination_that_uses_a_smaller_window_sets_the_window_ceiling() {
        let mut s = sizes(1024, 64);
        for _ in 0..200 {
            s.confirmed(1024, MS, Filled::Full);
        }
        assert!(s.window() > 100, "{}", s.window());
        // Asked for more, the destination used 100: its own limit.
        s.native_window(100);
        for _ in 0..200 {
            s.confirmed(1024, MS, Filled::Full);
        }
        assert_eq!(s.window(), 100);
        assert_eq!(s.report(true).in_flight, Some(s.window()));
    }
    #[test]
    fn a_batch_cut_by_bytes_holds_at_what_fits() {
        let mut s = sizes(1024, 64);
        s.confirmed(300, MS, Filled::Bytes);
        assert_eq!(s.batch(), 300);
        for _ in 0..20 {
            s.confirmed(300, MS, Filled::Bytes);
        }
        assert_eq!(s.batch(), 300, "never past the memory ceiling");
    }
    #[test]
    fn growth_stops_at_the_latency_target() {
        // 1 ms per record and a target of 20% of 10 s: about 2,000 records, past the
        // 1,024 ceiling, so use 10 ms per record: the target is about 200 records.
        let mut s = sizes(32, 8);
        for _ in 0..500 {
            let batch = s.batch();
            s.confirmed(batch, 10 * MS * u32::try_from(batch).unwrap(), Filled::Full);
        }
        assert!((200..=232).contains(&s.batch()), "{}", s.batch());
    }
    #[test]
    fn flapping_latency_changes_the_sizes_within_a_stated_bound() {
        // Every other batch is three times slower per record. The bound: at most one cut
        // for latency per `grow_after` + 1 confirmations, the batch stays above a quarter of
        // where it settled before the flapping, and once the spread is learned (after the
        // first 50 batches) it no longer cuts at all.
        let mut s = sizes(32, 8);
        for _ in 0..200 {
            let batch = s.batch();
            s.confirmed(batch, MS * u32::try_from(batch).unwrap() / 10, Filled::Full);
        }
        let settled = s.batch();
        let (mut cuts, mut late, mut low) = (0, 0, usize::MAX);
        for i in 0..300_u32 {
            let batch = s.batch();
            let per = if i % 2 == 0 { 1 } else { 3 };
            s.confirmed(
                batch,
                MS * per * u32::try_from(batch).unwrap() / 10,
                Filled::Full,
            );
            if s.batch() < batch {
                cuts += 1;
                late += usize::from(i >= 50);
            }
            low = low.min(s.batch());
        }
        assert!(cuts <= 300 / 3, "cuts {cuts}");
        assert_eq!(late, 0, "cuts after the spread is learned");
        assert!(low >= settled / 4, "low {low} settled {settled}");
    }
}
