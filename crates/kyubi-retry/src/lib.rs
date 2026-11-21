//! Shared clock-injected retry scheduling and bounded admission (moved from kyubi-core
//! unchanged; core split, leaves).
//!
//! Reconnect delays promoted from the existing transport backoff. No source,
//! destination, wall clock or runtime knowledge: callers inject time and policy.
use std::{
    collections::{VecDeque, hash_map::RandomState},
    hash::{BuildHasher, Hasher},
    num::{NonZeroU32, NonZeroUsize},
    time::Duration,
};

/// Monotonic elapsed time supplied by the caller, including deterministic tests.
pub trait Clock: Send + Sync {
    /// Current elapsed time, never wall-clock time.
    fn now(&self) -> Duration;
}
/// A random share added to spread concurrent retries apart. Not cryptography.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Jitter(u8);
impl Jitter {
    /// No random share.
    pub const NONE: Self = Self(0);
    /// A percentage in the physical range 0..=100.
    pub fn percent(value: u8) -> Option<Self> {
        (value <= 100).then_some(Self(value))
    }
    /// Fraction in 0..=1.
    pub fn fraction(self) -> f64 {
        f64::from(self.0) / 100.0
    }
}
/// One delay and deadline on the caller's monotonic clock.
#[derive(Debug)]
pub struct ScheduledRetry {
    /// Delay chosen from captured policy.
    pub delay: Duration,
    /// Deadline relative to the injected clock's origin.
    pub at: Duration,
}
/// Bounded growing delays, reset only after recovery. The caller owns sleeping.
#[derive(Debug, Clone)]
pub struct Backoff {
    initial: Duration,
    max: Duration,
    jitter: Jitter,
    multiplier: NonZeroU32,
    next: Duration,
}
impl Backoff {
    /// Capture validated numbers. `initial` must not exceed `max`.
    pub fn new(initial: Duration, max: Duration, jitter: Jitter, multiplier: NonZeroU32) -> Self {
        Self {
            initial,
            max,
            jitter,
            multiplier,
            next: initial.min(max),
        }
    }
    /// Preserve the existing transport's doubling behavior.
    pub fn doubling(initial: Duration, max: Duration, jitter: Jitter) -> Self {
        Self::new(
            initial,
            max,
            jitter,
            NonZeroU32::new(2).unwrap_or(NonZeroU32::MIN),
        )
    }
    /// Existing transport helper: no waiting or jitter.
    pub fn without_jitter() -> Self {
        Self::doubling(Duration::ZERO, Duration::ZERO, Jitter::NONE)
    }
    /// Random share of the next base delay, counting the attempt once.
    pub fn next_jitter(&mut self) -> Duration {
        let jitter = self
            .next
            .mul_f64(self.jitter.fraction() * random_fraction());
        self.next = self
            .next
            .saturating_mul(self.multiplier.get())
            .min(self.max);
        jitter
    }
    /// Base delay plus its random share, counting the attempt once.
    pub fn next_delay(&mut self) -> Duration {
        let base = self.next;
        base.saturating_add(self.next_jitter())
    }
    /// Absolute retry deadline on the injected monotonic clock.
    pub fn retry_at(&mut self, clock: &dyn Clock) -> Option<Duration> {
        self.schedule(clock).map(|s| s.at)
    }
    /// Schedule exactly once without rounding the selected delay.
    pub fn schedule(&mut self, clock: &dyn Clock) -> Option<ScheduledRetry> {
        let delay = self.next_delay();
        Some(ScheduledRetry {
            delay,
            at: clock.now().checked_add(delay)?,
        })
    }
    /// Begin again after recovery. This never resets a separate restart budget.
    pub fn reset(&mut self) {
        self.next = self.initial.min(self.max);
    }
}
fn random_fraction() -> f64 {
    let bits = RandomState::new().build_hasher().finish() >> 11;
    bits as f64 / (1u64 << 53) as f64
}
/// Bounded rolling-window admission. At most `limit` timestamps are retained.
#[derive(Debug)]
pub struct WindowBudget {
    limit: NonZeroUsize,
    window: Duration,
    entries: VecDeque<Duration>,
    last: Duration,
}
impl WindowBudget {
    /// Capture the count and window; callers choose their unit and meaning.
    pub fn new(limit: NonZeroUsize, window: Duration) -> Self {
        Self {
            limit,
            window,
            entries: VecDeque::new(),
            last: Duration::ZERO,
        }
    }
    /// False if the limit is reached or the injected monotonic clock regressed.
    pub fn admit(&mut self, clock: &dyn Clock) -> bool {
        if !self.has_capacity(clock) {
            return false;
        }
        self.entries.push_back(clock.now());
        true
    }
    /// Check the rolling window without charging an attempt that has not begun.
    pub fn has_capacity(&mut self, clock: &dyn Clock) -> bool {
        let now = clock.now();
        if now < self.last {
            return false;
        }
        self.last = now;
        while self
            .entries
            .front()
            .is_some_and(|at| now.saturating_sub(*at) >= self.window)
        {
            self.entries.pop_front();
        }
        self.entries.len() < self.limit.get()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn backoff(initial_ms: u64, max_ms: u64, jitter: u8) -> Backoff {
        Backoff::doubling(
            Duration::from_millis(initial_ms),
            Duration::from_millis(max_ms),
            Jitter::percent(jitter).unwrap(),
        )
    }

    #[test]
    fn without_jitter_the_delay_doubles_up_to_the_maximum() {
        let mut b = backoff(500, 3_000, 0);
        let delays: Vec<u128> = (0..6).map(|_| b.next_delay().as_millis()).collect();
        assert_eq!(delays, [500, 1_000, 2_000, 3_000, 3_000, 3_000]);
        b.reset();
        assert_eq!(b.next_delay(), Duration::from_millis(500));
    }

    #[test]
    fn jitter_adds_up_to_its_share_and_varies() {
        let mut seen = Vec::new();
        for _ in 0..200 {
            let mut b = backoff(1_000, 30_000, 50);
            let delay = b.next_delay();
            assert!(delay >= Duration::from_millis(1_000), "{delay:?}");
            assert!(delay < Duration::from_millis(1_500), "{delay:?}");
            seen.push(delay);
        }
        seen.sort();
        seen.dedup();
        assert!(seen.len() > 100, "only {} distinct delays", seen.len());
    }

    #[test]
    fn the_jitter_alone_follows_the_attempt() {
        let mut b = backoff(100, 10_000, 100);
        for attempt in 0..5u32 {
            let ceiling = Duration::from_millis(100 * 2u64.pow(attempt));
            let jitter = b.next_jitter();
            assert!(jitter < ceiling, "attempt {attempt}: {jitter:?}");
        }
    }

    #[test]
    fn huge_attempt_counts_do_not_overflow() {
        let mut b = backoff(1, 60_000, 100);
        for _ in 0..100 {
            assert!(b.next_delay() <= Duration::from_secs(120));
        }
    }
}

#[cfg(test)]
mod clock_tests {
    use super::*;
    struct Time(Duration);
    impl Clock for Time {
        fn now(&self) -> Duration {
            self.0
        }
    }
    #[test]
    fn injected_clock_controls_deadlines_and_a_month_of_admission_stays_bounded() {
        let mut clock = Time(Duration::from_secs(10));
        let mut backoff =
            Backoff::doubling(Duration::from_secs(1), Duration::from_secs(4), Jitter::NONE);
        assert_eq!(backoff.retry_at(&clock), Some(Duration::from_secs(11)));
        clock.0 = Duration::from_secs(100);
        assert_eq!(backoff.retry_at(&clock), Some(Duration::from_secs(102)));
        let limit = NonZeroUsize::new(10).unwrap();
        let mut budget = WindowBudget::new(limit, Duration::from_secs(3600));
        for second in 0..(31 * 24 * 60 * 60) {
            clock.0 = Duration::from_secs(second);
            let _ = budget.admit(&clock);
            assert!(budget.entries.len() <= limit.get());
        }
        clock.0 = Duration::ZERO;
        assert!(!budget.admit(&clock));
    }
}
