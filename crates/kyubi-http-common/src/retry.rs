//! Which failures are retried, how long to wait, and the rate limit. A retry is a protocol
//! feature for a far side that said "not now" or could not be reached; it is bounded by
//! settings and never used to paper over a race.
use crate::{
    Error,
    settings::{RateSettings, RetrySettings},
};
use kyubi_retry::{Backoff, Clock, Jitter, WindowBudget};
use std::time::{Duration, Instant, SystemTime};

/// The process's monotonic clock.
#[derive(Debug)]
pub struct MonotonicClock(Instant);
impl Default for MonotonicClock {
    fn default() -> Self {
        Self(Instant::now())
    }
}
impl Clock for MonotonicClock {
    fn now(&self) -> Duration {
        self.0.elapsed()
    }
}

/// What to do after one attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// Give the outcome to the caller.
    Done,
    /// Wait this long and send again.
    After(Duration),
}

/// `Retry-After` as seconds or an HTTP date (RFC 9110 10.2.3), relative to `now`.
pub fn retry_after(value: &[u8], now: SystemTime) -> Option<Duration> {
    let text = std::str::from_utf8(value).ok()?.trim();
    if !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit()) {
        return text.parse::<u64>().ok().map(Duration::from_secs);
    }
    let at = httpdate::parse_http_date(text).ok()?;
    Some(at.duration_since(now).unwrap_or(Duration::ZERO))
}

/// One request's retry state.
#[derive(Debug)]
pub struct Retry {
    settings: RetrySettings,
    attempts: u32,
    backoff: Backoff,
}
impl Retry {
    /// Start counting attempts.
    pub fn new(settings: &RetrySettings) -> Self {
        Self {
            backoff: Backoff::doubling(
                Duration::from_millis(settings.initial_ms),
                Duration::from_millis(settings.max_ms),
                Jitter::percent(settings.jitter_percent).unwrap_or(Jitter::NONE),
            ),
            settings: settings.clone(),
            attempts: 0,
        }
    }
    fn spend(&mut self) -> bool {
        self.attempts += 1;
        self.attempts < self.settings.max_attempts.get()
    }
    /// After a transport failure: only a connection that never opened is retried (nothing
    /// reached the far side). TLS, timeouts and broken answers are not retried.
    pub fn after_error(&mut self, error: &Error) -> Verdict {
        if matches!(error, Error::Connect) && self.spend() {
            Verdict::After(self.backoff.next_delay())
        } else {
            Verdict::Done
        }
    }
    /// After an answer: only 429 or 503 that state `Retry-After` within the allowed wait.
    pub fn after_status(&mut self, status: u16, retry_after: Option<Duration>) -> Verdict {
        match (status, retry_after) {
            (429 | 503, Some(wait))
                if wait <= Duration::from_millis(self.settings.max_retry_after_ms)
                    && self.spend() =>
            {
                Verdict::After(wait)
            }
            _ => Verdict::Done,
        }
    }
}

/// Requests per window toward one far side, with a bounded wait for a slot.
#[derive(Debug)]
pub struct RateLimit {
    budget: tokio::sync::Mutex<WindowBudget>,
    step: Duration,
    max_wait: Duration,
}
impl RateLimit {
    /// From settings.
    pub fn new(settings: &RateSettings) -> Self {
        let window = Duration::from_millis(settings.window_ms.get());
        let step = (window / u32::try_from(settings.requests.get()).unwrap_or(u32::MAX))
            .max(Duration::from_millis(1));
        Self {
            budget: tokio::sync::Mutex::new(WindowBudget::new(settings.requests, window)),
            step,
            max_wait: Duration::from_millis(settings.max_wait_ms),
        }
    }
    /// Take one slot, waiting at most the allowed time.
    ///
    /// # Errors
    /// [`Error::RateLimited`] when no slot opened in time.
    pub async fn acquire(&self, clock: &dyn Clock) -> Result<(), Error> {
        let mut waited = Duration::ZERO;
        loop {
            if self.budget.lock().await.admit(clock) {
                return Ok(());
            }
            if waited >= self.max_wait {
                return Err(Error::RateLimited);
            }
            let step = self.step.min(self.max_wait - waited);
            tokio::time::sleep(step).await;
            waited += step;
        }
    }
}
