//! Reconnect delays: exponential backoff with jitter (ADR 0008, "Session,
//! reconnect and subscriptions").
//!
//! Attempt `n` waits `min(initial × 2ⁿ, max)` plus a random share of that,
//! up to the configured jitter. The library's own reconnect loop has no
//! jitter, so the share is added by our transport (`transport.rs`) just
//! before each of its connect attempts, and the connector's own retry of
//! the first connect uses the full delay.

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::time::Duration;

use super::config::{Jitter, Reconnect};

/// The delays of one series of attempts. [`reset`](Self::reset) after a
/// success.
#[derive(Debug, Clone)]
pub(super) struct Backoff {
    initial: Duration,
    max: Duration,
    jitter: Jitter,
    attempt: u32,
}

impl Backoff {
    pub(super) fn new(reconnect: &Reconnect) -> Self {
        Self {
            initial: reconnect.initial,
            max: reconnect.max,
            jitter: reconnect.jitter,
            attempt: 0,
        }
    }

    /// A backoff whose jitter is always zero.
    pub(super) fn without_jitter() -> Self {
        Self {
            initial: Duration::ZERO,
            max: Duration::ZERO,
            jitter: Jitter::NONE,
            attempt: 0,
        }
    }

    /// The exponential delay of the next attempt, without jitter.
    fn base(&self) -> Duration {
        let factor = 1u32.checked_shl(self.attempt.min(31)).unwrap_or(u32::MAX);
        self.initial.saturating_mul(factor).min(self.max)
    }

    /// The random share to add to the next attempt's delay, and counts the
    /// attempt.
    pub(super) fn next_jitter(&mut self) -> Duration {
        let jitter = self
            .base()
            .mul_f64(self.jitter.fraction() * random_fraction());
        self.attempt = self.attempt.saturating_add(1);
        jitter
    }

    /// The whole delay before the next attempt: the exponential delay plus
    /// its jitter. Counts the attempt.
    pub(super) fn next_delay(&mut self) -> Duration {
        let base = self.base();
        base + self.next_jitter()
    }

    /// Starts over after a success.
    pub(super) fn reset(&mut self) {
        self.attempt = 0;
    }
}

/// A uniformly distributed number in `[0, 1)`. Not for cryptography: it
/// only spreads retries apart. `RandomState` is seeded randomly per process
/// and per instance.
fn random_fraction() -> f64 {
    let bits = RandomState::new().build_hasher().finish() >> 11;
    // 53 random bits, the precision of an f64.
    bits as f64 / (1u64 << 53) as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    fn backoff(initial_ms: u64, max_ms: u64, jitter: u8) -> Backoff {
        Backoff::new(&Reconnect {
            initial: Duration::from_millis(initial_ms),
            max: Duration::from_millis(max_ms),
            jitter: Jitter::percent(jitter).unwrap(),
        })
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
