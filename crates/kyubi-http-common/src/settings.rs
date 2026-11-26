//! Every limit of the client as data (a `[http]`-style TOML table). Nothing has a default
//! in code: a package ships its own settings file and a site may replace it.
use crate::Error;
use serde::Deserialize;
use std::num::{NonZeroU32, NonZeroU64, NonZeroUsize};

/// Time, byte and count budgets.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limits {
    /// Longest wait for a connection (and TLS handshake); below `timeout_ms`.
    pub connect_timeout_ms: NonZeroU64,
    /// Longest whole exchange, answer body included.
    pub timeout_ms: NonZeroU64,
    /// Largest answer body kept.
    pub response_bytes: NonZeroUsize,
    /// Largest sum of answer header names and values.
    pub response_header_bytes: NonZeroUsize,
    /// Largest request body sent.
    pub request_body_bytes: NonZeroUsize,
    /// Largest encoded path and query.
    pub request_target_bytes: NonZeroUsize,
    /// Most requests on the wire at once; more wait their turn.
    pub max_in_flight: NonZeroUsize,
    /// Most pages one walk follows; one more is refused, not silently dropped.
    pub max_pages: NonZeroUsize,
    /// Same-origin redirects followed (0: none). Another origin is always refused.
    pub max_redirects: usize,
    /// Largest resolved secret value.
    pub secret_bytes: NonZeroUsize,
    /// Largest token endpoint answer.
    pub token_bytes: NonZeroUsize,
    /// Token lifetime assumed when the token endpoint states none.
    pub token_lifetime_ms: NonZeroU64,
    /// A token is renewed this long before it expires.
    pub token_refresh_before_ms: u64,
}

/// Bounded retry for transient failures only.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RetrySettings {
    /// Attempts in all, the first included (1: never retry).
    pub max_attempts: NonZeroU32,
    /// First wait after a failed connection.
    pub initial_ms: u64,
    /// Longest wait after a failed connection.
    pub max_ms: u64,
    /// Random share added to each wait, in percent (0..=100).
    pub jitter_percent: u8,
    /// Longest `Retry-After` honoured; a longer one is answered as the status itself.
    pub max_retry_after_ms: u64,
}

/// Rate limit toward the far side: at most `requests` per `window_ms`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RateSettings {
    /// Requests per window.
    pub requests: NonZeroUsize,
    /// Window length.
    pub window_ms: NonZeroU64,
    /// Longest a request waits for a slot before it is refused.
    pub max_wait_ms: u64,
}

/// The client's settings.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HttpSettings {
    /// Budgets.
    pub limits: Limits,
    /// Retry.
    pub retry: RetrySettings,
    /// Rate limit.
    pub rate: RateSettings,
}
impl HttpSettings {
    /// Read and check a settings TOML document.
    ///
    /// # Errors
    /// Not TOML, an unknown or missing key, or numbers that contradict each other.
    pub fn from_toml(text: &str) -> Result<Self, Error> {
        let settings: Self =
            toml::from_str(text).map_err(|_| Error::Config("HTTP settings are not valid"))?;
        settings.check()?;
        Ok(settings)
    }
    /// Check numbers that depend on each other.
    ///
    /// # Errors
    /// Which rule is broken.
    pub fn check(&self) -> Result<(), Error> {
        if self.limits.connect_timeout_ms >= self.limits.timeout_ms {
            return Err(Error::Config("connect_timeout_ms must be below timeout_ms"));
        }
        if self.retry.initial_ms > self.retry.max_ms {
            return Err(Error::Config("retry initial_ms must not exceed max_ms"));
        }
        if self.retry.jitter_percent > 100 {
            return Err(Error::Config("retry jitter_percent is 0..=100"));
        }
        if self.limits.max_in_flight.get() > tokio::sync::Semaphore::MAX_PERMITS {
            return Err(Error::Config("max_in_flight is too large"));
        }
        Ok(())
    }
}
