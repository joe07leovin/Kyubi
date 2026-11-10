//! Captured adapter-owned read budgets and operating policy.
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    num::{NonZeroU32, NonZeroUsize},
};
use tokio::sync::mpsc;

/// Per-device read policy; missing legacy fields retain declared defaults.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ReadLimits {
    /// Events waiting for the source consumer, entries.
    pub source_output_capacity: NonZeroUsize,
    /// Entries in each bounded control handoff (session changes or package diagnostics).
    pub source_control_capacity: NonZeroUsize,
    /// Monitored items created in one service call, items.
    pub monitored_items_per_call: NonZeroUsize,
    /// Tags checked for history support in one service call, tags.
    pub history_tags_per_read: NonZeroUsize,
    /// Requested notifications in one Publish response, notifications.
    pub max_notifications_per_publish: NonZeroU32,
    /// Maximum interval between client certificate wall-clock checks, ms.
    pub certificate_check_interval_ms: NonZeroU32,
    /// Warn when the client identity expires within this horizon, days.
    pub certificate_warning_days: NonZeroU32,
    /// Publish intervals between server keepalives; lifetime remains at least three times this count, publishes.
    pub subscription_keep_alive_count: NonZeroU32,
    /// Maximum automatically requested server queue per channel; explicit channel counts remain explicit, values/channel.
    pub channel_queue_cap: NonZeroU32,
    /// References requested per node; continuation points fetch the remainder, references/node.
    pub browse_references_per_node: NonZeroU32,
    /// Nodes per browse or metadata read request, nodes/call.
    pub browse_nodes_per_request: NonZeroUsize,
    /// Type nodes inspected, starting at the declared type, before preserving opaque data.
    pub browse_supertype_depth: NonZeroU32,
    /// Additional failed-read attempts per gap job; does not spend retries on live-load backpressure, retries/job.
    pub history_retry_count: NonZeroU32,
    /// Health probes per dead-session interval; also constrained by the minimum probe interval, probes/interval.
    pub session_probe_divisor: NonZeroU32,
    /// Admission floor for dead-session timeout; explicit timeout must meet this value, ms.
    pub minimum_dead_session_ms: NonZeroU32,
    /// Admission floor for calculated session health polling, ms.
    pub minimum_probe_interval_ms: NonZeroU32,
    /// Skip namespace zero descendants below the selected browse root, boolean.
    pub browse_exclude_namespace_zero: bool,
    /// Default standard-namespace filter for mapping exports; explicit CLI inclusion wins.
    pub mapping_exclude_namespace_zero: bool,
    /// Extra publishing intervals beyond the accepted keepalive count before recording a stall, publishes.
    pub stall_publish_margin: NonZeroU32,
    /// Trigger publishing before replacing a still-stalled subscription; at least two recovery phases, windows.
    pub stall_windows_before_resubscribe: NonZeroU32,
}

impl Default for ReadLimits {
    fn default() -> Self {
        super::config::read_default_limits()
    }
}
impl ReadLimits {
    /// Check allocation representation before a channel can be constructed.
    pub fn validate(self) -> Result<(), String> {
        for (field, capacity) in [
            ("source_output_capacity", self.source_output_capacity),
            ("source_control_capacity", self.source_control_capacity),
        ] {
            if capacity.get() > tokio::sync::Semaphore::MAX_PERMITS {
                return Err(format!(
                    "{field} must be 1..={} entries on this platform",
                    tokio::sync::Semaphore::MAX_PERMITS
                ));
            }
        }
        if self.subscription_keep_alive_count.get()
            > u32::MAX / super::config::LIFETIME_KEEP_ALIVE_RATIO
        {
            return Err(
                "Subscription keepalive count cannot represent the protocol lifetime minimum"
                    .into(),
            );
        }
        if self.stall_windows_before_resubscribe.get() < 2 {
            return Err("Stall recovery needs at least two phases: trigger publishing, then replace the subscription".into());
        }
        Ok(())
    }
    /// Captured certificate clock-check cadence.
    pub fn certificate_check_interval(self) -> std::time::Duration {
        std::time::Duration::from_millis(u64::from(self.certificate_check_interval_ms.get()))
    }
    /// Captured warning horizon; seconds per day is unit conversion.
    pub fn certificate_warning(self) -> std::time::Duration {
        std::time::Duration::from_secs(
            u64::from(self.certificate_warning_days.get()) * 24 * 60 * 60,
        )
    }
    /// Validated liveness cadence, preserving the declared polling floor.
    pub fn probe_interval(
        self,
        dead_session: std::time::Duration,
    ) -> Result<std::time::Duration, String> {
        let interval = dead_session / self.session_probe_divisor.get();
        if interval
            < std::time::Duration::from_millis(u64::from(self.minimum_probe_interval_ms.get()))
        {
            return Err("Session health probe interval is below minimum_probe_interval_ms; lower the divisor or raise the dead-session timeout".into());
        }
        Ok(interval)
    }
    /// Request batching and namespace scope for this device.
    pub fn browse_options(self) -> super::BrowseOptions {
        super::BrowseOptions {
            references_per_node: self.browse_references_per_node,
            nodes_per_request: self.browse_nodes_per_request,
            exclude_namespace_zero: self.browse_exclude_namespace_zero,
        }
    }
    /// Publishing stall admission follows server revisions, never less than the dead-session bound.
    pub fn stall_window(
        self,
        publishing: std::time::Duration,
        dead_session: std::time::Duration,
        revised: Option<(std::time::Duration, u32)>,
    ) -> std::time::Duration {
        let (publishing, count) =
            revised.unwrap_or((publishing, self.subscription_keep_alive_count.get()));
        publishing
            .saturating_mul(count.saturating_add(self.stall_publish_margin.get()))
            .max(dead_session)
    }
    pub(super) fn output_channel<T>(self) -> (mpsc::Sender<T>, mpsc::Receiver<T>) {
        mpsc::channel(self.source_output_capacity.get())
    }
    pub(super) fn control_channel<T>(self) -> (mpsc::Sender<T>, mpsc::Receiver<T>) {
        mpsc::channel(self.source_control_capacity.get())
    }
    pub(super) fn take_settings(
        values: &mut BTreeMap<String, String>,
    ) -> Result<Option<Self>, String> {
        let mut limits = Self::default();
        let mut specified = false;
        macro_rules! take {
            ($key:literal, $field:ident) => {
                if let Some(value) = super::setup::take_parsed(values, $key)? {
                    limits.$field = value;
                    specified = true;
                }
            };
        }
        take!("source_output_capacity", source_output_capacity);
        take!("source_control_capacity", source_control_capacity);
        take!("monitored_items_per_call", monitored_items_per_call);
        take!("history_tags_per_read", history_tags_per_read);
        take!(
            "max_notifications_per_publish",
            max_notifications_per_publish
        );
        take!(
            "certificate_check_interval_ms",
            certificate_check_interval_ms
        );
        take!("certificate_warning_days", certificate_warning_days);
        take!(
            "subscription_keep_alive_count",
            subscription_keep_alive_count
        );
        take!("channel_queue_cap", channel_queue_cap);
        take!("browse_references_per_node", browse_references_per_node);
        take!("browse_nodes_per_request", browse_nodes_per_request);
        take!("browse_supertype_depth", browse_supertype_depth);
        take!("history_retry_count", history_retry_count);
        take!("session_probe_divisor", session_probe_divisor);
        take!("minimum_dead_session_ms", minimum_dead_session_ms);
        take!("minimum_probe_interval_ms", minimum_probe_interval_ms);
        take!(
            "browse_exclude_namespace_zero",
            browse_exclude_namespace_zero
        );
        take!(
            "mapping_exclude_namespace_zero",
            mapping_exclude_namespace_zero
        );
        take!("stall_publish_margin", stall_publish_margin);
        take!(
            "stall_windows_before_resubscribe",
            stall_windows_before_resubscribe
        );
        limits.validate()?;
        Ok(specified.then_some(limits))
    }
    /// Labelled details for the shared review, not a protocol document.
    pub fn summary(self) -> String {
        fn render<const N: usize>(fields: [(&str, &str); N], values: [String; N]) -> String {
            fields
                .into_iter()
                .zip(values)
                .map(|((label, unit), value)| {
                    format!("{label}: {value} {unit}").trim_end().to_owned()
                })
                .collect::<Vec<_>>()
                .join("\n")
        }
        render(
            super::config::READ_LIMIT_FIELDS,
            [
                self.source_output_capacity.to_string(),
                self.source_control_capacity.to_string(),
                self.monitored_items_per_call.to_string(),
                self.history_tags_per_read.to_string(),
                self.max_notifications_per_publish.to_string(),
                self.certificate_check_interval_ms.to_string(),
                self.certificate_warning_days.to_string(),
                self.subscription_keep_alive_count.to_string(),
                self.channel_queue_cap.to_string(),
                self.browse_references_per_node.to_string(),
                self.browse_nodes_per_request.to_string(),
                self.browse_supertype_depth.to_string(),
                self.history_retry_count.to_string(),
                self.session_probe_divisor.to_string(),
                self.minimum_dead_session_ms.to_string(),
                self.minimum_probe_interval_ms.to_string(),
                self.browse_exclude_namespace_zero.to_string(),
                self.mapping_exclude_namespace_zero.to_string(),
                self.stall_publish_margin.to_string(),
                self.stall_windows_before_resubscribe.to_string(),
            ],
        )
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)] // Valid disposable fixtures.
    use super::*;

    #[test]
    fn captured_channels_apply_distinct_budgets_and_preserve_backpressure() {
        let limits = ReadLimits {
            source_output_capacity: NonZeroUsize::MIN,
            source_control_capacity: NonZeroUsize::new(2).expect("fixture"),
            ..Default::default()
        };
        limits.validate().expect("valid fixture");
        let (out, mut events) = limits.output_channel();
        let (control, mut changes) = limits.control_channel();
        out.try_send(1).expect("first event");
        assert!(matches!(
            out.try_send(2),
            Err(mpsc::error::TrySendError::Full(2))
        ));
        control.try_send(1).expect("first change");
        control.try_send(2).expect("second change");
        assert!(matches!(
            control.try_send(3),
            Err(mpsc::error::TrySendError::Full(3))
        ));
        assert_eq!(events.try_recv().expect("event"), 1);
        out.try_send(2).expect("released capacity");
        assert_eq!(changes.try_recv().expect("change"), 1);
        assert_eq!(changes.try_recv().expect("change"), 2);
        drop(events);
        assert!(matches!(
            out.try_send(3),
            Err(mpsc::error::TrySendError::Closed(3))
        ));
    }
}
