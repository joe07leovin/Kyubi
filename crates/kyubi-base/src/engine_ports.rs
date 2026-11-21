//! What the engine takes from outside, at the composition root (refactor R1): the wall clock
//! (here), the log, the secret store and the record owners. Tests pass their own.
use kyubi_core::TimestampMs;
use std::sync::Arc;

/// Wall-clock time for the timestamps the engine seals and reports.
pub trait WallClock: Send + Sync + std::fmt::Debug {
    /// The time now.
    fn now(&self) -> TimestampMs;
}

/// The machine's clock: the production wall clock.
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemClock;

impl WallClock for SystemClock {
    fn now(&self) -> TimestampMs {
        crate::log_view::now()
    }
}

/// The wall clock as the engine holds it.
pub type Clock = Arc<dyn WallClock>;

/// The production clock.
pub fn system_clock() -> Clock {
    Arc::new(SystemClock)
}
