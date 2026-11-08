//! Native adapter interpretation of declared discovery settings.
use super::config::OpcUaDeviceBuilder;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, num::NonZeroU32};

/// Optional settings omitted by historical proposals. Present values are explicit.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetupTuning {
    /// Requested publication cadence in milliseconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub publishing_interval_ms: Option<u64>,
    /// Requested subscription lifetime in seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subscription_lifetime_s: Option<u64>,
    /// Session reconnect backoff.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reconnect: Option<SetupReconnect>,
    /// Existing adapter operation budgets.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeouts: Option<SetupTimeouts>,
    /// Gap heartbeat period in seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gap_heartbeat_s: Option<u64>,
    /// Delivery queue memory cap in MiB.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delivery_queue_max_mib: Option<u64>,
    /// Explicit delivery count, or absent for server-revised automatic sizing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delivery_queue_size: Option<u32>,
    /// Automatic sizing count floor; checked against the target platform.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delivery_queue_min_values: Option<usize>,
    /// Positive publishes' worth of buffering.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delivery_queue_publish_margin: Option<usize>,
    /// Optional historical request settings, omitted by older proposals/revisions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub history: Option<super::HistoryReadPolicy>,
    /// Optional read-path budgets; absent in historical proposals.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read_limits: Option<super::ReadLimits>,
    /// Optional strict SDK policy; absence preserves historical serialized tuning.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sdk: Option<super::SdkLimits>,
    /// Public subject metadata for the next explicit certificate creation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub certificate_subject: Option<super::CertificateSubject>,
}
/// Explicit reconnect settings; the existing validator checks their relationship.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetupReconnect {
    /// First retry delay in milliseconds.
    pub initial_ms: u64,
    /// Maximum retry delay in milliseconds.
    pub max_ms: u64,
    /// Jitter as a percentage of the delay.
    pub jitter_percent: u8,
}
/// Explicit operation budgets, all in milliseconds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetupTimeouts {
    /// Socket connection budget.
    pub connect_ms: u64,
    /// Session creation budget.
    pub session_ms: u64,
    /// Subscription deletion budget.
    pub close_ms: u64,
    /// Whole session shutdown budget.
    pub session_close_ms: u64,
    /// Maximum connected silence.
    pub dead_session_ms: u64,
}
/// Resolved adapter-owned options shared by testing and reviewed persistence.
pub struct SetupOptions {
    /// Discovery scope and budgets.
    pub browse: SetupBrowse,
    /// Session, subscription and delivery configuration.
    pub tuning: SetupTuning,
}
impl SetupOptions {
    /// Adapter-labelled before/after details shared by file and terminal reviews.
    pub fn describe_changes(
        before: &BTreeMap<String, String>,
        after: &BTreeMap<String, String>,
    ) -> Result<String, String> {
        describe_declared_changes(super::SETUP_DECLARATION, before, after)
    }

    /// Existing settings retain their original requested values, not server revisions.
    /// Identity and authentication are interpreted only by their existing adapter.
    pub fn values_from_document(device: &toml::Table) -> Result<BTreeMap<String, String>, String> {
        let sdk_values = super::SdkLimits::from_document(device)?.values()?;
        let declaration: toml::Value = toml::from_str(super::SETUP_DECLARATION)
            .map_err(|_| "Invalid bundled adapter declaration")?;
        let fields = declaration["adapter"]["fields"]
            .as_array()
            .ok_or("Missing adapter fields")?;
        let mut values = BTreeMap::new();
        for field in fields {
            let id = field["id"].as_str().ok_or("Missing adapter field ID")?;
            if id.starts_with("sdk_") {
                values.insert(
                    id.into(),
                    sdk_values
                        .get(id)
                        .ok_or("Missing native SDK setting")?
                        .clone(),
                );
                continue;
            }
            let (group, key) = match id {
                "trust_directory" => (None, "pki_dir"),
                "connect_timeout_ms" => (Some("timeouts"), "connect_ms"),
                "session_timeout_ms" => (Some("timeouts"), "session_ms"),
                "subscription_close_timeout_ms" => (Some("timeouts"), "close_ms"),
                "session_close_ms" | "dead_session_ms" => (Some("timeouts"), id),
                _ if super::config::READ_LIMIT_KEYS.contains(&id) => (Some("read_limits"), id),
                _ if id.starts_with("certificate_subject_") => (
                    Some("certificate_subject"),
                    &id["certificate_subject_".len()..],
                ),
                _ if id.starts_with("browse_") => (Some("browse"), &id["browse_".len()..]),
                _ if id.starts_with("history_") => (Some("history"), &id["history_".len()..]),
                _ if id.starts_with("reconnect_") => (Some("reconnect"), &id["reconnect_".len()..]),
                _ => (None, id),
            };
            let value = group.map_or_else(
                || device.get(key),
                |group| device.get(group).and_then(|value| value.get(key)),
            );
            let value = value
                .map(|value| {
                    value
                        .as_str()
                        .map_or_else(|| value.to_string(), str::to_owned)
                })
                .or_else(|| {
                    field
                        .get("default")
                        .and_then(toml::Value::as_str)
                        .map(str::to_owned)
                })
                .unwrap_or_default();
            values.insert(id.into(), value);
        }
        Ok(values)
    }

    /// Change declared read settings without replacing security, identity or channels.
    pub fn apply_to_document(&self, device: &mut toml::Table) -> Result<(), String> {
        device.insert(
            "browse".into(),
            toml::Value::try_from(&self.browse).map_err(|_| "Invalid browse settings")?,
        );
        let tuning = toml::Value::try_from(&self.tuning).map_err(|_| "Invalid adapter settings")?;
        device.extend(tuning.as_table().ok_or("Invalid settings table")?.clone());
        // An empty optional count means automatic sizing, including when editing.
        if self.tuning.delivery_queue_size.is_none() {
            device.remove("delivery_queue_size");
        }
        Ok(())
    }
    /// Interpret declared machine keys without adding protocol fields to core/UI.
    pub fn from_settings(settings: &BTreeMap<String, String>) -> Result<Self, String> {
        let mut remaining = settings.clone();
        let mut browse = BTreeMap::new();
        for key in ["browse_root", "browse_max_depth", "browse_max_nodes"] {
            if let Some(value) = remaining.remove(key) {
                browse.insert(key.into(), value);
            }
        }
        let browse = SetupBrowse::from_settings(&browse)?;
        let publishing_interval_ms = take_number(&mut remaining, "publishing_interval_ms")?;
        let subscription_lifetime_s = take_number(&mut remaining, "subscription_lifetime_s")?;
        let reconnect = match (
            take_number(&mut remaining, "reconnect_initial_ms")?,
            take_number(&mut remaining, "reconnect_max_ms")?,
            take_number(&mut remaining, "reconnect_jitter_percent")?,
        ) {
            (None, None, None) => None,
            (Some(initial_ms), Some(max_ms), Some(jitter)) => Some(SetupReconnect {
                initial_ms,
                max_ms,
                jitter_percent: u8::try_from(jitter).map_err(|_| "Invalid reconnect jitter")?,
            }),
            _ => return Err("Provide the complete reconnect settings group".into()),
        };
        let timeouts = match (
            take_number(&mut remaining, "connect_timeout_ms")?,
            take_number(&mut remaining, "session_timeout_ms")?,
            take_number(&mut remaining, "subscription_close_timeout_ms")?,
            take_number(&mut remaining, "session_close_ms")?,
            take_number(&mut remaining, "dead_session_ms")?,
        ) {
            (None, None, None, None, None) => None,
            (
                Some(connect_ms),
                Some(session_ms),
                Some(close_ms),
                Some(session_close_ms),
                Some(dead_session_ms),
            ) => Some(SetupTimeouts {
                connect_ms,
                session_ms,
                close_ms,
                session_close_ms,
                dead_session_ms,
            }),
            _ => return Err("Provide the complete operation timeout settings group".into()),
        };
        let gap_heartbeat_s = take_number(&mut remaining, "gap_heartbeat_s")?;
        let delivery_queue_max_mib = take_number(&mut remaining, "delivery_queue_max_mib")?;
        let delivery_queue_size = remaining
            .remove("delivery_queue_size")
            .filter(|value| !value.is_empty())
            .map(|value| {
                value
                    .parse::<u32>()
                    .map_err(|_| "Invalid delivery queue size")
            })
            .transpose()?;
        let delivery_queue_min_values = take_number(&mut remaining, "delivery_queue_min_values")?
            .map(usize::try_from)
            .transpose()
            .map_err(|_| "Delivery minimum exceeds this platform's capacity")?;
        let delivery_queue_publish_margin =
            take_number(&mut remaining, "delivery_queue_publish_margin")?
                .map(usize::try_from)
                .transpose()
                .map_err(|_| "Delivery margin exceeds this platform's capacity")?;
        let history = super::HistoryReadPolicy::take_settings(&mut remaining)?;
        let read_limits = super::ReadLimits::take_settings(&mut remaining)?;
        let certificate_subject = super::CertificateSubject::take_settings(&mut remaining)?;
        let sdk = super::SdkLimits::take_settings(&mut remaining)?;
        if !remaining.is_empty() {
            return Err("Unknown OPC UA adapter setting".into());
        }
        Ok(Self {
            browse,
            tuning: SetupTuning {
                publishing_interval_ms,
                subscription_lifetime_s,
                reconnect,
                timeouts,
                gap_heartbeat_s,
                delivery_queue_max_mib,
                delivery_queue_size,
                delivery_queue_min_values,
                delivery_queue_publish_margin,
                history,
                read_limits,
                sdk,
                certificate_subject,
            },
        })
    }
    /// Inject options before the existing complete device validator runs.
    pub fn apply(&self, builder: OpcUaDeviceBuilder) -> OpcUaDeviceBuilder {
        self.tuning.apply(self.browse.apply(builder))
    }
}
fn take_number(settings: &mut BTreeMap<String, String>, key: &str) -> Result<Option<u64>, String> {
    take_parsed(settings, key)
}
pub(super) fn take_parsed<T: std::str::FromStr>(
    settings: &mut BTreeMap<String, String>,
    key: &str,
) -> Result<Option<T>, String> {
    settings
        .remove(key)
        .map(|value| {
            value
                .parse::<T>()
                .map_err(|_| format!("Invalid {key}: use a whole number"))
        })
        .transpose()
}
impl SetupTuning {
    /// Preserve the serialized shape of historical revisions without tuning.
    pub fn is_empty(&self) -> bool {
        self == &Self::default()
    }
    /// Reuse the native builder; no alternate protocol validation engine.
    pub fn apply(&self, mut builder: OpcUaDeviceBuilder) -> OpcUaDeviceBuilder {
        use std::time::Duration;
        if let Some(ms) = self.publishing_interval_ms {
            builder = builder.publishing_interval(Duration::from_millis(ms));
        }
        if let Some(secs) = self.subscription_lifetime_s {
            builder = builder.subscription_lifetime_secs(secs);
        }
        if let Some(reconnect) = &self.reconnect {
            builder = builder
                .reconnect(
                    Duration::from_millis(reconnect.initial_ms),
                    Duration::from_millis(reconnect.max_ms),
                )
                .reconnect_jitter_percent(reconnect.jitter_percent);
        }
        if let Some(timeouts) = &self.timeouts {
            builder = builder
                .timeouts(
                    Duration::from_millis(timeouts.connect_ms),
                    Duration::from_millis(timeouts.session_ms),
                    Duration::from_millis(timeouts.close_ms),
                )
                .session_close_timeout(Duration::from_millis(timeouts.session_close_ms))
                .dead_session(Duration::from_millis(timeouts.dead_session_ms));
        }
        if let Some(secs) = self.gap_heartbeat_s {
            builder = builder.gap_heartbeat_secs(secs);
        }
        if let Some(mib) = self.delivery_queue_max_mib {
            builder = builder.delivery_queue_max_mib(mib);
        }
        if let Some(size) = self.delivery_queue_size {
            builder = builder.delivery_queue_size(size);
        }
        if let Some(values) = self.delivery_queue_min_values {
            builder = builder.delivery_queue_min_values(values);
        }
        if let Some(publishes) = self.delivery_queue_publish_margin {
            builder = builder.delivery_queue_publish_margin(publishes);
        }
        if let Some(history) = self.history {
            builder = builder.history_policy(history);
        }
        if let Some(subject) = &self.certificate_subject {
            builder = builder.certificate_subject(subject.clone());
        }
        if let Some(limits) = self.read_limits {
            builder = builder.read_limits(limits);
        }
        if let Some(sdk) = self.sdk {
            builder = builder.sdk_limits(sdk);
        }
        builder
    }
    /// Plain labelled review details, never a raw transport document.
    pub fn summary(&self) -> String {
        let mut lines = Vec::new();
        for (label, value, unit) in [
            ("Publishing interval", self.publishing_interval_ms, "ms"),
            ("Subscription lifetime", self.subscription_lifetime_s, "s"),
            ("Gap heartbeat", self.gap_heartbeat_s, "s"),
            ("Delivery memory cap", self.delivery_queue_max_mib, "MiB"),
        ] {
            if let Some(value) = value {
                lines.push(format!("{label}: {value} {unit}"));
            }
        }
        if let Some(value) = &self.reconnect {
            lines.push(format!(
                "Reconnect: {}–{} ms; jitter {}%",
                value.initial_ms, value.max_ms, value.jitter_percent
            ));
        }
        if let Some(value) = &self.timeouts {
            lines.push(format!("Timeouts (ms): connect {}; session {}; subscription close {}; session close {}; silent session {}", value.connect_ms, value.session_ms, value.close_ms, value.session_close_ms, value.dead_session_ms));
        }
        for (label, value, unit) in [
            ("Delivery minimum", self.delivery_queue_min_values, "values"),
            (
                "Delivery publish margin",
                self.delivery_queue_publish_margin,
                "publishes",
            ),
        ] {
            if let Some(value) = value {
                lines.push(format!("{label}: {value} {unit}"));
            }
        }
        lines.push(self.delivery_queue_size.map_or_else(
            || "Delivery queue: automatic from server-revised rates".into(),
            |size| format!("Delivery queue: {size} values"),
        ));
        if let Some(history) = self.history {
            lines.push(history.summary());
        }
        if let Some(limits) = self.read_limits {
            lines.push(limits.summary());
        }
        if let Some(subject) = &self.certificate_subject {
            lines.push(subject.summary());
        }
        if let Some(sdk) = self.sdk {
            lines.push(sdk.summary());
        }
        lines.join("\n")
    }
}

/// Reviewed discovery options. Missing historical options retain legacy defaults.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetupBrowse {
    /// Discovery starting address, validated by the adapter's node parser.
    pub root: String,
    /// Maximum levels below the root.
    pub max_depth: NonZeroU32,
    /// Maximum nodes visited.
    pub max_nodes: NonZeroU32,
}
impl SetupBrowse {
    /// Decode only adapter-owned keys; never log submitted values on failure.
    pub fn from_settings(settings: &BTreeMap<String, String>) -> Result<Self, String> {
        if settings.keys().any(|key| {
            !matches!(
                key.as_str(),
                "browse_root" | "browse_max_depth" | "browse_max_nodes"
            )
        }) {
            return Err("Unknown OPC UA adapter setting".into());
        }
        let (root, depth, nodes) = super::config::setup_browse_defaults();
        let number = |key: &str, default| {
            settings.get(key).map_or(Ok(default), |value| {
                value
                    .parse::<NonZeroU32>()
                    .map_err(|_| format!("Invalid {key}: use a positive 32-bit integer"))
            })
        };
        let value = Self {
            root: settings.get("browse_root").cloned().unwrap_or(root),
            max_depth: number(
                "browse_max_depth",
                NonZeroU32::new(depth).ok_or("Invalid adapter depth default")?,
            )?,
            max_nodes: number(
                "browse_max_nodes",
                NonZeroU32::new(nodes).ok_or("Invalid adapter node default")?,
            )?,
        };
        value.validate()?;
        Ok(value)
    }
    /// Adapter syntax check, shared by preview and persistence boundaries.
    pub fn validate(&self) -> Result<(), String> {
        self.root
            .parse::<super::NodeAddress>()
            .map(|_| ())
            .map_err(|_| "Invalid browse root: enter an OPC UA node address".into())
    }
    /// Apply the exact reviewed options before the existing device validator runs.
    pub fn apply(&self, builder: OpcUaDeviceBuilder) -> OpcUaDeviceBuilder {
        builder
            .browse_root(&self.root)
            .browse_limits(self.max_depth.get(), self.max_nodes.get())
    }
    /// Labelled details used in operator review, with no transport representation.
    pub fn summary(&self) -> String {
        format!(
            "Browse root: {}; depth: {} levels; node limit: {} nodes",
            self.root, self.max_depth, self.max_nodes
        )
    }
}

/// Adapter-owned labels shared by connection/resource review consumers.
pub(super) fn describe_declared_changes(
    declaration: &str,
    before: &BTreeMap<String, String>,
    after: &BTreeMap<String, String>,
) -> Result<String, String> {
    let declaration: toml::Value =
        toml::from_str(declaration).map_err(|_| "Invalid adapter declaration")?;
    let fields = declaration["adapter"]["fields"]
        .as_array()
        .ok_or("Missing adapter fields")?;
    let mut lines = Vec::new();
    for field in fields {
        let id = field["id"].as_str().ok_or("Missing field ID")?;
        let (Some(before), Some(after)) = (before.get(id), after.get(id)) else {
            continue;
        };
        if before != after {
            let label = field["label"].as_str().ok_or("Missing field label")?;
            let unit = field
                .get("kind")
                .and_then(|kind| kind.get("unit"))
                .and_then(toml::Value::as_str)
                .unwrap_or("");
            lines.push(
                format!(
                    "{label}: {} → {} {unit}",
                    if before.is_empty() {
                        "automatic"
                    } else {
                        before
                    },
                    if after.is_empty() { "automatic" } else { after }
                )
                .trim_end()
                .to_owned(),
            );
        }
    }
    Ok(lines.join("\n"))
}
