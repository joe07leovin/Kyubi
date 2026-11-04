//! Receive times, from a clock the composition root injects.
//!
//! Connectors stamp each value with wall and monotonic time when they
//! receive it (ADR 0008, "Mapping"). Tests inject a fixed clock.

use std::time::{Instant, SystemTime, UNIX_EPOCH};

use selvedge_core::{MonoNs, TimestampMs};

/// Wall and monotonic time.
pub trait Clock: Send + Sync {
    /// Milliseconds since the Unix epoch, UTC.
    fn wall(&self) -> TimestampMs;
    /// Nanoseconds since an arbitrary start in this process; never goes back.
    fn mono(&self) -> MonoNs;
}

/// The system clocks. Monotonic time counts from when this was created.
#[derive(Debug, Clone, Copy)]
pub struct SystemClock {
    origin: Instant,
}

impl SystemClock {
    /// A clock whose monotonic time starts now.
    pub fn new() -> Self {
        Self {
            origin: Instant::now(),
        }
    }
}

impl Default for SystemClock {
    fn default() -> Self {
        Self::new()
    }
}

impl Clock for SystemClock {
    fn wall(&self) -> TimestampMs {
        // Before 1970 only on a badly set clock; saturate instead of failing.
        let ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX));
        TimestampMs::new(ms)
    }

    fn mono(&self) -> MonoNs {
        MonoNs::new(u64::try_from(self.origin.elapsed().as_nanos()).unwrap_or(u64::MAX))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn monotonic_time_never_goes_back() {
        let clock = SystemClock::new();
        let first = clock.mono();
        let second = clock.mono();
        assert!(second.get() >= first.get());
        assert!(clock.wall().get() > 1_700_000_000_000);
    }
}
