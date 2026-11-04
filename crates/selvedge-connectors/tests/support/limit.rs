//! A hard time limit on each test against `opc-plc`, so that a hang fails
//! the gate in minutes instead of blocking it.
//!
//! A test takes a [`TimeLimit`] first thing and holds it to its end. If the
//! test is still running after [`LIMIT`], the whole test binary prints
//! which test it was and exits with a failure: a hung test cannot be
//! cancelled from outside, and a failed binary is what the gate needs.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// How long one test may run, Docker start-up included.
pub const LIMIT: Duration = Duration::from_secs(120);

/// Held for the length of a test; dropping it (at the end, or in a panic)
/// stops the watch.
#[must_use = "the limit lasts as long as this is held"]
pub struct TimeLimit {
    done: Arc<AtomicBool>,
}

/// Starts the limit for the current test.
pub fn time_limit() -> TimeLimit {
    time_limit_of(LIMIT)
}

/// Starts a limit of `limit` for the current test: for long runs (chaos,
/// ADR 0013) that are not part of the per-commit gate.
pub fn time_limit_of(limit: Duration) -> TimeLimit {
    let test = std::thread::current()
        .name()
        .unwrap_or("an unnamed test")
        .to_owned();
    let done = Arc::new(AtomicBool::new(false));
    let watched = done.clone();
    std::thread::spawn(move || {
        let started = Instant::now();
        while started.elapsed() < limit {
            if watched.load(Ordering::SeqCst) {
                return;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        eprintln!(
            "TIME LIMIT: {test} was still running after {limit:?}; failing the test binary. \
             Rerun it alone with SELVEDGE_TEST_LOG=1 to see where it waits."
        );
        std::process::exit(124);
    });
    TimeLimit { done }
}

impl Drop for TimeLimit {
    fn drop(&mut self) {
        self.done.store(true, Ordering::SeqCst);
    }
}
