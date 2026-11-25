/// Select the runtime clock for the same delivery cases and destination checks.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ContractClock {
    /// Advance simulated waits while installed packages use live I/O.
    Advanced,
    /// Exercise the production waits in the nightly run.
    Real,
}

tokio::task_local! {
    static CLOCK: ContractClock;
}

/// Whether qualification is advancing runtime timers.
pub fn advances() -> bool {
    CLOCK
        .try_with(|clock| *clock == ContractClock::Advanced)
        .unwrap_or(false)
}

/// Allow Tokio to advance to the next timer while this simulated wait is pending.
/// The guard restores real time on cancellation as well as ordinary completion.
pub async fn timed<T>(future: impl Future<Output = T>) -> T {
    // Multiple joined waits can be pending on the same current-thread runtime.
    thread_local! { static WAITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }
    struct Resume;
    impl Drop for Resume {
        fn drop(&mut self) {
            let remaining = WAITS.get() - 1;
            WAITS.set(remaining);
            if remaining == 0 {
                tokio::time::resume();
            }
        }
    }
    let _resume = advances().then(|| {
        if WAITS.get() == 0 {
            tokio::time::pause();
        }
        WAITS.set(WAITS.get() + 1);
        Resume
    });
    future.await
}

impl ContractClock {
    /// The clock the shared contract uses on this platform. Windows runs installed packages'
    /// stdio on Tokio's blocking threads, and paused time never advances while a blocking task
    /// is running, so a paused wait beside a live package pipe would never end there (the
    /// unregistered-package contract hung for hours on 2026-11-20). Windows keeps real time
    /// until the advanced clock no longer pauses Tokio; elsewhere the waits are advanced.
    pub fn for_this_platform() -> Self {
        if cfg!(windows) {
            ContractClock::Real
        } else {
            ContractClock::Advanced
        }
    }

    /// Run a qualification case with this clock.
    pub async fn run<T>(self, future: impl Future<Output = T>) -> T {
        CLOCK.scope(self, future).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use tokio::time::{Instant, sleep, timeout};

    #[tokio::test]
    async fn overlapping_waits_and_cancelled_deadlines_share_runtime_time() {
        ContractClock::Advanced
            .run(async {
                let start = Instant::now();
                let deadline = Duration::from_secs(3600);
                let wall = std::time::Instant::now();
                let (cancelled, ()) = tokio::join!(
                    timeout(deadline, timed(sleep(deadline * 3))),
                    crate::wait(tokio::time::sleep_until(start + deadline * 2)),
                );
                assert!(cancelled.is_err());
                assert!(start.elapsed() >= deadline * 2);
                assert!(wall.elapsed() < deadline);
                // An independent pause is possible only after the last guard resumed time.
                tokio::time::pause();
                tokio::time::resume();
            })
            .await;
    }
}
