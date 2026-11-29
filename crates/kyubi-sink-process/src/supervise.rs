//! A destination task that ends for any reason (error, panic, incompatible package) is
//! started again through the shared waits, at most a stated number of times per hour; then
//! it stops with one alarm and waits for a person. Other destinations are never touched.
use crate::{Error, ProcessSink, refusal::Refusals};
use futures_util::FutureExt as _;
use kyubi_adapter_contract::{
    adapter_sink::{HostPolicy, SetAsideStore},
    operations::{DestinationState, PublishObserver},
};
use kyubi_core::{AlarmSink, BoxFuture, LogId, LogReplay, SeqId, Sink};
use kyubi_retry::{Backoff, Clock, Jitter, WindowBudget};
use std::{
    num::NonZeroUsize,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use tokio::time::Instant;

const HOUR: Duration = Duration::from_secs(3600);

/// What the last run of a destination left behind, for the shutdown report.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Finished {
    /// Confirmed position when it ended.
    pub position: Option<SeqId>,
    /// The log head it saw then.
    pub head: Option<SeqId>,
    /// The last run ended cleanly when asked to stop.
    pub clean: bool,
}

/// Restarts one destination. Nothing is shared with other destinations except the
/// injected stores, so one destination's restarts never touch another's.
pub struct Supervisor {
    destination: String,
    log: LogId,
    host: HostPolicy,
    last_cause: Option<String>,
    store: Option<Arc<dyn SetAsideStore>>,
    alarms: Option<Arc<dyn AlarmSink>>,
    observer: Option<Arc<dyn PublishObserver>>,
    starts: u64,
}
struct Since(Instant);
impl Clock for Since {
    fn now(&self) -> Duration {
        self.0.elapsed()
    }
}
/// The panic message, or a plain word when it carried none.
fn panicked(payload: &(dyn std::any::Any + Send)) -> String {
    let text = payload
        .downcast_ref::<&str>()
        .map(|text| (*text).to_string())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "no message".into());
    format!("destination task panicked: {text}")
}
/// Keep at most `bytes` of a cause, on a character boundary.
pub(crate) fn bounded(mut text: String, bytes: usize) -> String {
    if text.len() > bytes {
        let mut end = bytes;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
        text.push('…');
    }
    text
}
impl Supervisor {
    /// Capture the destination, the log it delivers and its settings.
    pub fn new(destination: String, log: LogId, host: HostPolicy) -> Self {
        Self {
            destination,
            log,
            host,
            last_cause: None,
            store: None,
            alarms: None,
            observer: None,
            starts: 0,
        }
    }
    /// The stop marker store shared with set-aside records (one "waits for a person" state).
    pub fn stopping(mut self, store: Arc<dyn SetAsideStore>) -> Self {
        self.store = Some(store);
        self
    }
    /// Where the one alarm goes.
    pub fn alarmed(mut self, alarms: Arc<dyn AlarmSink>) -> Self {
        self.alarms = Some(alarms);
        self
    }
    /// Where state, cause and next try are shown.
    pub fn observed(mut self, observer: Arc<dyn PublishObserver>) -> Self {
        self.observer = Some(observer);
        self
    }
    /// Starts so far (saturating).
    pub fn starts(&self) -> u64 {
        self.starts
    }
    fn show(&self, state: DestinationState) {
        if let Some(observer) = &self.observer {
            observer.state(&state);
        }
    }
    /// Run until `shutdown` resolves. `start` makes a fresh destination for every start;
    /// `shutdown` makes a fresh "asked to stop" future for each run and each wait.
    ///
    /// Each start runs on the blocking pool: preparing a held output again reads files and
    /// hashes packages, which never runs on the async workers.
    pub async fn run(
        &mut self,
        start: impl Fn() -> Result<ProcessSink, Error> + Send + Sync + 'static,
        log: &mut dyn LogReplay,
        shutdown: impl Fn() -> BoxFuture<'static, ()>,
    ) -> Option<Finished> {
        let start = Arc::new(start);
        let clock = Since(Instant::now());
        let mut wait = self.backoff();
        let mut limit = self.limit();
        let mut restarts = WindowBudget::new(limit, HOUR);
        let mut finished: Option<Finished> = None;
        let mut first = true;
        // A held output was never started: checking it again is not a restart.
        let mut held = false;
        loop {
            if !first && !held && !restarts.admit(&clock) {
                let cause = format!(
                    "restarted {limit} times within an hour; last cause: {}",
                    self.last_cause.take().unwrap_or_default()
                );
                if !self.wait_for_person(cause, &shutdown).await {
                    return finished;
                }
                restarts = WindowBudget::new(limit, HOUR);
                wait.reset();
            }
            first = false;
            held = false;
            self.starts = self.starts.saturating_add(1);
            let starting = start.clone();
            let check = tokio::task::spawn_blocking(move || starting());
            // A stop during a slow check (a credential store that does not answer) is not
            // waited on: the check's result, when it comes, is dropped and never started.
            let started = tokio::select! {
                biased;
                () = shutdown() => return Some(Self::stopped_held(finished)),
                started = check => started.unwrap_or_else(|e| match e.try_into_panic() {
                    Ok(payload) => Err(Error::Detail(panicked(&*payload))),
                    Err(e) => Err(Error::Detail(e.to_string())),
                }),
            };
            let cause = match started {
                Err(Error::NotHere(why)) => {
                    // Said once, and this host does not deliver to it: nothing is in flight.
                    eprintln!("{}: not delivered here: {why}", self.destination);
                    return Some(Self::stopped_held(finished));
                }
                Err(Error::Held(why)) => {
                    let cause = bounded(why.reason, self.host.kept_output_bytes.get());
                    let next_check = Duration::from_millis(self.host.wait_max_ms.get());
                    if self.last_cause.as_deref() != Some(cause.as_str()) {
                        eprintln!(
                            "{}: held, not started: {cause} ({}); checking again every \
                             {next_check:?}",
                            self.destination,
                            bounded(why.details, self.host.kept_output_bytes.get())
                        );
                    }
                    self.show(DestinationState::Held {
                        cause: cause.clone(),
                        next_check,
                    });
                    self.last_cause = Some(cause);
                    held = true;
                    tokio::select! {
                        // Nothing of a held output is in flight: it stops cleanly.
                        () = shutdown() => return Some(Self::stopped_held(finished)),
                        () = crate::wait(tokio::time::sleep(next_check)) => {}
                    }
                    continue;
                }
                Err(error) => error.to_string(),
                Ok(mut sink) => {
                    // A held output that recovered runs on its own settings (the site's, once
                    // they read), not the ones it was held with.
                    if sink.host_policy() != &self.host {
                        self.host = sink.host_policy().clone();
                        wait = self.backoff();
                        limit = self.limit();
                        restarts = WindowBudget::new(limit, HOUR);
                    }
                    let asked = Arc::new(AtomicBool::new(false));
                    let flag = asked.clone();
                    let stop = shutdown();
                    let stop: BoxFuture<'static, ()> = Box::pin(async move {
                        stop.await;
                        flag.store(true, Ordering::SeqCst);
                    });
                    // A panic ends only this destination's run; the reader stays usable.
                    let result = std::panic::AssertUnwindSafe(sink.run(&mut *log, stop))
                        .catch_unwind()
                        .await;
                    let asked = asked.load(Ordering::SeqCst);
                    let result = match result {
                        Ok(result) => result.map_err(|error| error.to_string()),
                        Err(payload) => Err(panicked(&*payload)),
                    };
                    finished = Some(Finished {
                        position: sink.position(),
                        head: log.head().map(|head| head.id()),
                        clean: asked && result.is_ok(),
                    });
                    match result {
                        Ok(()) if asked => return finished,
                        Ok(()) => "destination task ended without being asked to stop".into(),
                        Err(cause) => cause,
                    }
                }
            };
            let cause = bounded(cause, self.host.kept_output_bytes.get());
            let next_try = wait.next_delay();
            eprintln!(
                "{}: destination task ended: {cause}; starting again in {next_try:?}",
                self.destination
            );
            self.show(DestinationState::Waiting {
                cause: cause.clone(),
                next_try,
            });
            self.last_cause = Some(cause);
            tokio::select! {
                () = shutdown() => return finished,
                () = crate::wait(tokio::time::sleep(next_try)) => {}
            }
        }
    }
    /// Asked to stop while nothing is in flight (held, or checking): the last run's finish
    /// stands, an unclean one included; with no run yet, it stopped cleanly.
    fn stopped_held(finished: Option<Finished>) -> Finished {
        finished.unwrap_or(Finished {
            position: None,
            head: None,
            clean: true,
        })
    }
    fn backoff(&self) -> Backoff {
        Backoff::new(
            Duration::from_millis(self.host.wait_initial_ms.get()),
            Duration::from_millis(self.host.wait_max_ms.get()),
            Jitter::percent(self.host.wait_spread_percent).unwrap_or(Jitter::NONE),
            self.host.wait_multiplier,
        )
    }
    fn limit(&self) -> NonZeroUsize {
        NonZeroUsize::new(usize::try_from(self.host.restarts_per_hour.get()).unwrap_or(usize::MAX))
            .unwrap_or(NonZeroUsize::MIN)
    }
    /// The restart limit is reached: stop durably with the one alarm, then wait until a
    /// person lifts the stop (true) or Kyubi is asked to stop (false).
    async fn wait_for_person(
        &mut self,
        cause: String,
        shutdown: &impl Fn() -> BoxFuture<'static, ()>,
    ) -> bool {
        let mut refusals = Refusals {
            store: self.store.clone(),
            alarms: self.alarms.clone(),
            ..Refusals::default()
        };
        let cause = bounded(cause, self.host.kept_output_bytes.get());
        let _ = refusals
            .stop_at(&self.destination, &self.log, None, cause.clone())
            .await;
        self.show(DestinationState::Stopped { cause });
        let poll = Duration::from_millis(self.host.wait_max_ms.get());
        loop {
            tokio::select! {
                () = shutdown() => return false,
                () = tokio::time::sleep(poll) => {}
            }
            if refusals.resumed(&self.destination, &self.log).await {
                return true;
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[derive(Debug, Default)]
    struct Seen(Mutex<Vec<DestinationState>>);
    impl kyubi_adapter_contract::operations::LinkObserver for Seen {
        fn link(&self, _state: kyubi_adapter_contract::operations::LinkState) {}
    }
    impl PublishObserver for Seen {
        fn state(&self, state: &DestinationState) {
            self.0.lock().unwrap().push(state.clone());
        }
        fn acknowledged(&self, _elapsed: Duration) {}
    }

    /// A held output is checked again on the blocking pool, never on the async worker; its
    /// checks spend no restart budget; asked to stop while held, it says it stopped cleanly.
    #[tokio::test]
    async fn a_held_output_checks_off_the_workers_spends_no_restarts_and_stops_cleanly() {
        let mut host = kyubi_config::installed_sinks::destination_host(None, "held").unwrap();
        host.wait_max_ms = 1.try_into().unwrap();
        // One restart an hour: a second check that spent the budget would stop and alarm.
        host.restarts_per_hour = 1.try_into().unwrap();
        let worker = std::thread::current().id();
        let checks = Arc::new(std::sync::atomic::AtomicU32::new(0));
        let on_worker = Arc::new(AtomicBool::new(false));
        let (counted, seen_worker) = (checks.clone(), on_worker.clone());
        let start = move || -> Result<ProcessSink, Error> {
            counted.fetch_add(1, Ordering::SeqCst);
            if std::thread::current().id() == worker {
                seen_worker.store(true, Ordering::SeqCst);
            }
            Err(Error::Held(crate::Held::new(
                "credential unavailable",
                "credential reference held: credential unavailable",
            )))
        };
        let seen = Arc::new(Seen::default());
        let mut supervisor =
            Supervisor::new("held".into(), kyubi_core::testing::sample_log(), host)
                .observed(seen.clone());
        let (stop, stopped) = tokio::sync::watch::channel(false);
        let shutdown = move || -> BoxFuture<'static, ()> {
            let mut stopped = stopped.clone();
            Box::pin(async move {
                let _ = stopped.wait_for(|stop| *stop).await;
            })
        };
        let mut log = kyubi_core::testing::InMemoryLogStore::new(kyubi_core::testing::sample_log());
        let watch = async {
            while checks.load(Ordering::SeqCst) < 5 {
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
            stop.send(true).unwrap();
        };
        let (finished, ()) = tokio::time::timeout(Duration::from_secs(30), async {
            tokio::join!(supervisor.run(start, &mut log, shutdown), watch)
        })
        .await
        .expect("checks of a held output never stop for a person");
        assert!(
            !on_worker.load(Ordering::SeqCst),
            "a check ran on the async worker"
        );
        let states = seen.0.lock().unwrap();
        assert!(
            states
                .iter()
                .all(|s| matches!(s, DestinationState::Held { .. })),
            "{states:?}"
        );
        assert_eq!(
            finished,
            Some(Finished {
                position: None,
                head: None,
                clean: true,
            }),
            "a held output stops cleanly"
        );
    }

    fn stop_signal() -> (
        tokio::sync::watch::Sender<bool>,
        impl Fn() -> BoxFuture<'static, ()>,
    ) {
        let (stop, stopped) = tokio::sync::watch::channel(false);
        (stop, move || -> BoxFuture<'static, ()> {
            let mut stopped = stopped.clone();
            Box::pin(async move {
                let _ = stopped.wait_for(|stop| *stop).await;
            })
        })
    }

    /// A stop while a check hangs (a credential store that does not answer) is not waited
    /// on: the supervisor returns at once, the check's late result is dropped and nothing
    /// starts or is shown after it; the runtime then closes within its bound, not when the
    /// check ends.
    #[test]
    fn a_stop_during_a_slow_check_returns_at_once_and_starts_nothing() {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        let host = kyubi_config::installed_sinks::destination_host(None, "slow").unwrap();
        let (release, gate) = std::sync::mpsc::channel::<()>();
        // Opens the gate however the test ends, so a failing test never hangs its runtime.
        struct Release(std::sync::mpsc::Sender<()>);
        impl Drop for Release {
            fn drop(&mut self) {
                let _ = self.0.send(());
            }
        }
        let release = Release(release);
        let gate = Mutex::new(gate);
        let entered = Arc::new(AtomicBool::new(false));
        let returned = Arc::new(AtomicBool::new(false));
        let (inside, done) = (entered.clone(), returned.clone());
        let start = move || -> Result<ProcessSink, Error> {
            inside.store(true, Ordering::SeqCst);
            let _ = gate.lock().unwrap().recv();
            done.store(true, Ordering::SeqCst);
            Err(Error::Held(crate::Held::new("late", "late")))
        };
        let seen = Arc::new(Seen::default());
        let mut supervisor =
            Supervisor::new("slow".into(), kyubi_core::testing::sample_log(), host)
                .observed(seen.clone());
        let (stop, shutdown) = stop_signal();
        let finished = runtime.block_on(async {
            let mut log =
                kyubi_core::testing::InMemoryLogStore::new(kyubi_core::testing::sample_log());
            let watch = async {
                while !entered.load(Ordering::SeqCst) {
                    tokio::time::sleep(Duration::from_millis(1)).await;
                }
                stop.send(true).unwrap();
            };
            tokio::time::timeout(Duration::from_secs(30), async {
                tokio::join!(supervisor.run(start, &mut log, shutdown), watch).0
            })
            .await
            .expect("a stop during a slow check is not waited on")
        });
        assert!(
            !returned.load(Ordering::SeqCst),
            "the supervisor waited for the check"
        );
        assert_eq!(
            finished,
            Some(Finished {
                position: None,
                head: None,
                clean: true,
            })
        );
        let bound = Duration::from_millis(host_bound());
        let closing = std::time::Instant::now();
        runtime.shutdown_timeout(bound);
        assert!(
            closing.elapsed() < bound + Duration::from_secs(5),
            "closing waited for the hanging check"
        );
        drop(release);
        assert!(
            seen.0.lock().unwrap().is_empty(),
            "a check that ends after the stop shows and starts nothing"
        );
    }
    /// A short bound for closing the runtime in the test above.
    fn host_bound() -> u64 {
        kyubi_config::installed_sinks::destination_host(None, "slow")
            .unwrap()
            .wait_initial_ms
            .get()
    }

    /// An output that is not this host's (a rules log's output whose package declares no
    /// rules capability) leaves it with the reason, once: no further checks, no held state.
    #[tokio::test]
    async fn an_output_that_is_not_this_hosts_leaves_once() {
        let mut host = kyubi_config::installed_sinks::destination_host(None, "other").unwrap();
        host.wait_max_ms = 1.try_into().unwrap();
        let checks = Arc::new(std::sync::atomic::AtomicU32::new(0));
        let counted = checks.clone();
        let start = move || -> Result<ProcessSink, Error> {
            counted.fetch_add(1, Ordering::SeqCst);
            Err(Error::NotHere("declares no rules capability".into()))
        };
        let seen = Arc::new(Seen::default());
        let mut supervisor =
            Supervisor::new("other".into(), kyubi_core::testing::sample_log(), host)
                .observed(seen.clone());
        let (_stop, shutdown) = stop_signal();
        let mut log = kyubi_core::testing::InMemoryLogStore::new(kyubi_core::testing::sample_log());
        let finished = tokio::time::timeout(
            Duration::from_secs(30),
            supervisor.run(start, &mut log, shutdown),
        )
        .await
        .expect("an output that is not this host's is not held forever");
        assert_eq!(checks.load(Ordering::SeqCst), 1);
        assert!(seen.0.lock().unwrap().is_empty());
        assert!(finished.is_some_and(|f| f.clean));
    }

    /// Stopped while held or checking, an earlier unclean finish stands.
    #[test]
    fn a_stop_while_held_keeps_an_earlier_unclean_finish() {
        let unclean = Finished {
            position: SeqId::new(3).ok(),
            head: SeqId::new(5).ok(),
            clean: false,
        };
        assert_eq!(Supervisor::stopped_held(Some(unclean)), unclean);
        assert!(Supervisor::stopped_held(None).clean);
    }
}
