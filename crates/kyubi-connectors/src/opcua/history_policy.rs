//! Adapter-owned request budgets; planner and dedupe context stay host supplied.
use super::BackfillSettings;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    num::{NonZeroU32, NonZeroU64, NonZeroUsize},
    time::Duration,
};

/// Captured native history request settings. Missing fields use declared defaults;
/// supplied invalid values never fall back to them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct HistoryReadPolicy {
    /// Maximum values requested in each protocol page.
    pub chunk_values: NonZeroU32,
    /// Requests per second, including continuation pages.
    pub max_requests_per_s: NonZeroU32,
    /// Maximum values returned for one planned chunk.
    pub max_values_per_chunk: NonZeroUsize,
    /// Delay before retry or rechecking unknown support, milliseconds.
    pub retry_after_ms: NonZeroU64,
    /// Live-load pause polling interval, milliseconds.
    pub pause_poll_ms: NonZeroU64,
    /// One request timeout, milliseconds.
    pub request_timeout_ms: NonZeroU64,
    /// Complete planned chunk timeout, milliseconds.
    pub overall_timeout_ms: NonZeroU64,
    /// Cross-chunk keys retained until durable confirmation, entries.
    pub emitted_key_capacity: NonZeroUsize,
}
impl Default for HistoryReadPolicy {
    fn default() -> Self {
        super::config::history_default_policy()
    }
}
impl HistoryReadPolicy {
    /// Supply only host-owned planning/dedupe context; reuse the existing worker.
    pub fn settings(
        self,
        plan: kyubi_core::BackfillConfig,
        dedupe_skew: Duration,
    ) -> BackfillSettings {
        BackfillSettings {
            plan,
            dedupe_skew,
            chunk_values: self.chunk_values,
            max_requests_per_s: self.max_requests_per_s,
            max_values_per_chunk: self.max_values_per_chunk,
            retry_after: Duration::from_millis(self.retry_after_ms.get()),
            pause_poll: Duration::from_millis(self.pause_poll_ms.get()),
            request_timeout: Duration::from_millis(self.request_timeout_ms.get()),
            overall_timeout: Duration::from_millis(self.overall_timeout_ms.get()),
            emitted_key_capacity: self.emitted_key_capacity,
        }
    }
    pub(super) fn take_settings(
        values: &mut BTreeMap<String, String>,
    ) -> Result<Option<Self>, String> {
        let mut policy = Self::default();
        let mut specified = false;
        macro_rules! take {
            ($key:literal, $field:ident) => {
                if let Some(value) = values.remove($key) {
                    policy.$field = value.parse().map_err(|_| concat!("Invalid ", $key))?;
                    specified = true;
                }
            };
        }
        take!("history_chunk_values", chunk_values);
        take!("history_max_requests_per_s", max_requests_per_s);
        take!("history_max_values_per_chunk", max_values_per_chunk);
        take!("history_retry_after_ms", retry_after_ms);
        take!("history_pause_poll_ms", pause_poll_ms);
        take!("history_request_timeout_ms", request_timeout_ms);
        take!("history_overall_timeout_ms", overall_timeout_ms);
        take!("history_emitted_key_capacity", emitted_key_capacity);
        Ok(specified.then_some(policy))
    }
    /// Structured operator details without a raw protocol document.
    pub fn summary(self) -> String {
        format!(
            "History request batch: {} values\nHistory rate: {} requests/s\nHistory chunk cap: {} values\nHistory retry delay: {} ms\nHistory pause polling: {} ms\nHistory request timeout: {} ms\nHistory chunk timeout: {} ms\nHistory pending-key budget: {} entries; waits for durable confirmation at capacity\nHistory eligibility: checked per tag during collection; settings do not grant history access.",
            self.chunk_values,
            self.max_requests_per_s,
            self.max_values_per_chunk,
            self.retry_after_ms,
            self.pause_poll_ms,
            self.request_timeout_ms,
            self.overall_timeout_ms,
            self.emitted_key_capacity
        )
    }
}
