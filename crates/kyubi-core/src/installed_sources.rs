//! Reviewed installed-source configuration. No runtime, filesystem or driver dependency.
use crate::{
    DeviceId, Hash32, SourceChannel, adapter_source::WireChannel, configuration::AdmissionPolicy,
    connection_setup::SetupDraft,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    num::{NonZeroU64, NonZeroUsize},
};

/// Captured source-process budgets. Missing fields are errors, never live defaults.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourcePolicy {
    /// Delay after a completed read, ms.
    pub interval_ms: NonZeroU64,
    /// Reconnect delay, ms.
    pub reconnect_ms: NonZeroU64,
    /// One request exchange deadline, ms.
    pub request_timeout_ms: NonZeroU64,
    /// Child close/exit deadline, ms.
    pub close_timeout_ms: NonZeroU64,
    /// Maximum outbound frame bytes including newline.
    pub request_bytes: NonZeroUsize,
    /// Maximum inbound frame bytes including newline.
    pub response_bytes: NonZeroUsize,
    /// Pipe read-ahead bytes.
    pub io_buffer_bytes: NonZeroUsize,
    /// Maximum selected channels or discovery page items.
    pub channels: NonZeroUsize,
    /// Maximum values per read.
    pub values: NonZeroUsize,
    /// Maximum bytes per value.
    pub payload_bytes: NonZeroUsize,
    /// Maximum discovery continuation bytes.
    pub cursor_bytes: NonZeroUsize,
    /// Parser nesting levels provided to the child runtime.
    pub json_depth: NonZeroUsize,
}
impl SourcePolicy {
    /// Apply the existing operator-selected global admission ceiling to each field.
    pub fn validate(&self, admission: AdmissionPolicy) -> Result<(), String> {
        if [
            self.request_bytes,
            self.response_bytes,
            self.io_buffer_bytes,
            self.channels,
            self.values,
            self.payload_bytes,
            self.cursor_bytes,
            self.json_depth,
        ]
        .iter()
        .any(|n| n.get() > admission.max_capacity.get())
            || [
                self.reconnect_ms,
                self.request_timeout_ms,
                self.close_timeout_ms,
            ]
            .iter()
            .any(|n| n.get() > admission.max_timer_ms.get())
            || self.interval_ms.get() > admission.max_input_poll_ms.get()
            || self.io_buffer_bytes > self.response_bytes
            || self.payload_bytes > self.response_bytes
        {
            return Err("Source policy exceeds admission or has inconsistent byte budgets".into());
        }
        Ok(())
    }
}

/// Explicitly reviewed local runtime; no PATH lookup or shell command string.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimeProfile {
    /// Workspace-local runtime profile identity.
    pub id: String,
    /// Absolute host executable path, resolved by infrastructure.
    pub executable: String,
    /// Exact executable SHA-256 captured for review.
    pub sha256: String,
    /// Fixed argv with exactly one standalone {artifact}; host budget tokens are allowed.
    pub arguments: Vec<String>,
}
impl RuntimeProfile {
    /// Validate pure identity, digest and argument shape without executing a program.
    pub fn validate(&self) -> Result<(), String> {
        if self.id.trim().is_empty()
            || self.id.chars().any(char::is_control)
            || self.executable.trim().is_empty()
            || self.executable.chars().any(char::is_control)
            || self.sha256.parse::<Hash32>().is_err()
            || self.sha256 != self.sha256.to_ascii_lowercase()
            || self
                .arguments
                .iter()
                .filter(|a| a.as_str() == "{artifact}")
                .count()
                != 1
            || self
                .arguments
                .iter()
                .any(|a| a.chars().any(char::is_control))
        {
            return Err(
                "Invalid runtime identity, fingerprint or invocation; use one {artifact} argument"
                    .into(),
            );
        }
        Ok(())
    }
}

/// Explicit selection for one independently installed adapter implementation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InstalledConnection {
    /// Stable source/device identity, independent of protocol or adapter identity.
    pub id: String,
    /// Adapter implementation ID.
    pub adapter: String,
    /// Exact installed version.
    pub version: String,
    /// Exact package digest.
    pub digest: String,
    /// Required runtime profile for an interpreted entry; None only for native entries.
    pub runtime: Option<String>,
    /// Collection intent, separate from successful runtime activation.
    pub enabled: bool,
    /// Declared credential-free settings or references, never resolved secret values.
    pub settings: SetupDraft,
    /// Explicit selected addresses and encodings; empty means no collection.
    pub channels: Vec<WireChannel>,
    /// Captured host operating policy.
    pub policy: SourcePolicy,
}
impl InstalledConnection {
    /// Validate identity, selection and bounds without protocol-specific interpretation.
    pub fn validate(&self, admission: AdmissionPolicy) -> Result<Vec<SourceChannel>, String> {
        self.policy.validate(admission)?;
        let device = DeviceId::new(&self.id).map_err(|_| "Invalid installed connection ID")?;
        if self.adapter != self.settings.adapter
            || self.version.trim().is_empty()
            || self.digest.parse::<Hash32>().is_err()
            || self.digest != self.digest.to_ascii_lowercase()
            || self.channels.len() > self.policy.channels.get()
        {
            return Err("Invalid installed connection identity, pin or selection budget".into());
        }
        let channels = self
            .channels
            .iter()
            .map(|c| {
                c.source_channel(&device)
                    .map_err(|_| "Invalid declared channel representation".to_owned())
            })
            .collect::<Result<Vec<_>, _>>()?;
        let mut ids = BTreeSet::new();
        if channels.iter().any(|c| !ids.insert(c.id())) {
            return Err("Duplicate selected channel identity".into());
        }
        Ok(channels)
    }
}

/// Existing revision bundle's optional installed-source section; absence is legacy-empty.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InstalledSources {
    /// Reviewed runtime profiles.
    pub runtimes: Vec<RuntimeProfile>,
    /// Reviewed source connections.
    pub connections: Vec<InstalledConnection>,
    /// Exact submitted UTF-8 candidate text for this immutable revision's evidence.
    pub submitted: String,
}

/// File candidate, never an automatically active override of a stored revision.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceCandidate {
    /// Candidate representation version.
    pub version: u32,
    /// Exact collection head captured at export.
    pub expected: String,
    /// Desired complete runtime catalogue.
    pub runtimes: Vec<RuntimeProfile>,
    /// Desired complete installed-source catalogue; native sources remain separate.
    pub connections: Vec<InstalledConnection>,
}
impl SourceCandidate {
    /// Build immutable stored evidence from exact operator-submitted UTF-8 text.
    pub fn sources(&self, submitted: String) -> InstalledSources {
        InstalledSources {
            runtimes: self.runtimes.clone(),
            connections: self.connections.clone(),
            submitted,
        }
    }
}
impl InstalledSources {
    /// Effective configuration comparison excludes immutable submitted-text evidence.
    pub fn same_configuration(&self, other: &Self) -> bool {
        self.runtimes == other.runtimes && self.connections == other.connections
    }
    /// Validate all entries, including disabled connections, without inventing live values.
    pub fn validate(&self, admission: AdmissionPolicy) -> Result<(), String> {
        let mut runtimes = BTreeSet::new();
        for runtime in &self.runtimes {
            runtime.validate()?;
            if !runtimes.insert(&runtime.id) {
                return Err("Duplicate runtime profile ID".into());
            }
        }
        let mut connections = BTreeSet::new();
        for connection in &self.connections {
            connection.validate(admission)?;
            if !connections.insert(&connection.id) {
                return Err("Duplicate installed connection ID".into());
            }
            if connection
                .runtime
                .as_ref()
                .is_some_and(|id| !runtimes.contains(id))
            {
                return Err("Installed connection requires an unavailable runtime profile".into());
            }
        }
        Ok(())
    }
}
