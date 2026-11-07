//! Captured adapter-owned queue and service-call budgets.
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    num::{NonZeroU32, NonZeroUsize},
};
use tokio::sync::mpsc;

/// Positive per-device read budgets; missing legacy fields retain declared defaults.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ReadLimits {
    /// Events waiting for the source consumer, entries.
    pub source_output_capacity: NonZeroUsize,
    /// Connection changes waiting for the driver, entries.
    pub source_control_capacity: NonZeroUsize,
    /// Monitored items created in one service call, items.
    pub monitored_items_per_call: NonZeroUsize,
    /// Tags checked for history support in one service call, tags.
    pub history_tags_per_read: NonZeroUsize,
    /// Requested notifications in one Publish response, notifications.
    pub max_notifications_per_publish: NonZeroU32,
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
        Ok(())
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
        limits.validate()?;
        Ok(specified.then_some(limits))
    }
    /// Labelled details for the shared review, not a protocol document.
    pub fn summary(self) -> String {
        fn render<const N: usize>(fields: [(&str, &str); N], values: [String; N]) -> String {
            fields
                .into_iter()
                .zip(values)
                .map(|((label, unit), value)| format!("{label}: {value} {unit}"))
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
