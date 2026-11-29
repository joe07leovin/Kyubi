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
    pub async fn run(
        &mut self,
        mut start: impl FnMut() -> Result<ProcessSink, Error>,
        log: &mut dyn LogReplay,
        shutdown: impl Fn() -> BoxFuture<'static, ()>,
    ) -> Option<Finished> {
        let clock = Since(Instant::now());
        let mut wait = Backoff::new(
            Duration::from_millis(self.host.wait_initial_ms.get()),
            Duration::from_millis(self.host.wait_max_ms.get()),
            Jitter::percent(self.host.wait_spread_percent).unwrap_or(Jitter::NONE),
            self.host.wait_multiplier,
        );
        let limit = NonZeroUsize::new(
            usize::try_from(self.host.restarts_per_hour.get()).unwrap_or(usize::MAX),
        )
        .unwrap_or(NonZeroUsize::MIN);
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
            let cause = match start() {
                Err(Error::Held(cause)) => {
                    let cause = bounded(cause, self.host.kept_output_bytes.get());
                    let next_check = Duration::from_millis(self.host.wait_max_ms.get());
                    if self.last_cause.as_deref() != Some(cause.as_str()) {
                        eprintln!(
                            "{}: held, not started: {cause}; checking again every {next_check:?}",
                            self.destination
                        );
                    }
                    self.show(DestinationState::Held {
                        cause: cause.clone(),
                        next_check,
                    });
                    self.last_cause = Some(cause);
                    held = true;
                    tokio::select! {
                        () = shutdown() => return finished,
                        () = crate::wait(tokio::time::sleep(next_check)) => {}
                    }
                    continue;
                }
                Err(error) => error.to_string(),
                Ok(mut sink) => {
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
