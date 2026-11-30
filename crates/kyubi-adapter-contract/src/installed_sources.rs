//! Reviewed installed connection configuration. No runtime, filesystem or driver dependency.

/// Failure while validating installed sources.
#[derive(Debug, thiserror::Error)]
pub enum SourceConfigError {
    /// The connection identity is invalid.
    #[error("Invalid source connection ID")]
    Identity(#[source] kyubi_core::ValueError),
    /// A channel cannot be represented.
    #[error("Invalid declared channel representation")]
    Channel(#[source] kyubi_core::ValueError),
    /// The captured source catalogue lacks the required runtime.
    #[error("Source runtime is missing from its captured catalogue")]
    CapturedRuntime,

    /// Source policy exceeds admission or has inconsistent byte budgets.
    #[error("Source policy exceeds admission or has inconsistent byte budgets")]
    Policy,
    /// Recovery policy exceeds configured admission.
    #[error("Recovery policy exceeds configured admission")]
    RecoveryPolicy,
    /// RuntimeProfile validation failed.
    #[error(
        "Invalid runtime identity, fingerprint or invocation; use one {{artifact}} or {{artifact_absolute}} argument"
    )]
    RuntimeProfile,
    /// Invalid installed connection identity, pin or selection budget.
    #[error("Invalid installed connection identity, pin or selection budget")]
    Connection,
    /// Duplicate selected channel identity.
    #[error("Duplicate selected channel identity")]
    DuplicateChannel,
    /// Duplicate runtime profile ID.
    #[error("Duplicate runtime profile ID")]
    DuplicateRuntime,
    /// Duplicate installed connection ID.
    #[error("Duplicate installed connection ID")]
    DuplicateConnection,
    /// Installed connection requires an unavailable runtime profile.
    #[error("Installed connection requires an unavailable runtime profile")]
    MissingRuntime,
    /// Readiness validation failed.
    #[error(
        "Source {id} readiness budget {whole_ms} ms is below its exchange budget {exchange_ms} ms"
    )]
    Readiness {
        /// Captured source identity.
        id: String,
        /// Whole-startup readiness budget in milliseconds.
        whole_ms: NonZeroU64,
        /// Per-exchange timeout in milliseconds.
        exchange_ms: NonZeroU64,
    },
}

use crate::{
    adapter_source::WireChannel, configuration::AdmissionPolicy, connection_setup::SetupDraft,
};
use kyubi_core::{DeviceId, Hash32, SourceChannel};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    num::{NonZeroU64, NonZeroUsize},
};

/// Captured source-process budgets. Missing budgets are errors, never live defaults.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourcePolicy {
    /// Required first observations before activation. Existing configurations
    /// retain their all-selected contract; partial readiness is explicit review data.
    #[serde(default, skip_serializing_if = "SourceReadiness::is_all")]
    pub readiness: SourceReadiness,
    /// Physical device address for host-wide pacing; independent of connection ID.
    /// Optional override; otherwise derived from the pinned package's declared settings.
    /// Ports and URI paths do not split a network device.
    pub device_address: Option<String>,
    /// Host-owned historical recovery budgets, captured with this connection.
    pub recovery: RecoveryReadPolicy,
    /// Delay after a completed read, ms.
    pub interval_ms: NonZeroU64,
    /// The device's own read cap: the smallest interval between read starts it
    /// tolerates, ms. Absent: the host minimum read interval is the cap.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read_cap_interval_ms: Option<NonZeroU64>,
    /// Faster reading for the first reads of a new connection. Absent: none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub onboarding: Option<Onboarding>,
    /// Reconnect delay, ms.
    pub reconnect_ms: NonZeroU64,
    /// Source-wide still-down evidence interval, milliseconds.
    pub outage_heartbeat_ms: NonZeroU64,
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

/// Onboarding read: a faster interval for a counted number of reads, then the normal rate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Onboarding {
    /// Delay after a completed read while onboarding, ms.
    pub interval_ms: NonZeroU64,
    /// Completed reads after the connection starts that use it.
    pub reads: NonZeroU64,
}

/// Protocol-neutral source readiness, independent of connection/session attestation.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceReadiness {
    /// Every selected channel must have produced a reading.
    #[default]
    All,
    /// A selected channel may establish readiness; unseen channels stay explicit.
    Any,
}
impl SourceReadiness {
    /// Preserve the serialized meaning and revision bindings of existing policies.
    pub const fn is_all(&self) -> bool {
        matches!(self, Self::All)
    }
    /// Never admit an empty or foreign observation as partial readiness.
    pub const fn satisfied(self, selected: usize, observed: usize) -> bool {
        observed > 0
            && match self {
                Self::All => observed >= selected,
                Self::Any => true,
            }
    }
}

#[cfg(test)]
mod readiness_tests {
    use super::*;

    #[test]
    fn all_is_preserved_and_partial_readiness_requires_an_explicit_choice() {
        assert!(SourceReadiness::default().is_all());
        assert!(!SourceReadiness::All.satisfied(20_000, 19_999));
        assert!(SourceReadiness::All.satisfied(20_000, 20_000));
        assert!(!SourceReadiness::Any.satisfied(20_000, 0));
        assert!(SourceReadiness::Any.satisfied(20_000, 1));
        assert_eq!(
            serde_json::to_string(&SourceReadiness::Any).unwrap(),
            "\"any\""
        );
        assert!(serde_json::from_str::<SourceReadiness>("\"majority\"").is_err());
    }
}
impl SourcePolicy {
    /// The interval to wait after `completed_reads` reads of one connection. The cap
    /// is the slower of the host `floor` and the device's `read_cap_interval_ms`.
    /// While onboarding (fewer than `onboarding.reads` completed reads) this is the
    /// onboarding interval, raised to the cap when it is faster than the cap; a too
    /// fast onboarding interval is clamped here, not refused. Afterwards it is the
    /// normal `interval_ms`, also never faster than the cap.
    #[must_use]
    pub fn read_interval(&self, floor: NonZeroU64, completed_reads: u64) -> NonZeroU64 {
        let cap = self
            .read_cap_interval_ms
            .map_or(floor, |cap| cap.max(floor));
        match self.onboarding {
            Some(onboarding) if completed_reads < onboarding.reads.get() => onboarding.interval_ms,
            _ => self.interval_ms,
        }
        .max(cap)
    }
    /// Apply the existing operator-selected global admission ceiling to each field.
    ///
    /// # Errors
    /// The pacing, timer, capacity or byte budgets exceed admission or are inconsistent.
    pub fn validate(&self, admission: AdmissionPolicy) -> Result<(), SourceConfigError> {
        self.recovery.validate(admission)?;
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
                self.outage_heartbeat_ms,
                self.request_timeout_ms,
                self.close_timeout_ms,
                self.read_cap_interval_ms.unwrap_or(self.interval_ms),
            ]
            .iter()
            .any(|n| n.get() > admission.max_timer_ms.get())
            || self.interval_ms.get() > admission.max_timer_ms.get()
            || self.io_buffer_bytes > self.response_bytes
            || self.payload_bytes > self.response_bytes
            || self.recovery.max_values_per_chunk < self.values
        {
            return Err(SourceConfigError::Policy);
        }
        Ok(())
    }
}

#[cfg(test)]
pub(crate) mod read_interval_tests {
    use super::*;

    const STORED: &str = r#"{"device_address":null,"recovery":{"max_values_per_chunk":1000,"max_requests_per_s":2,"retry_after_ms":60000,"pause_poll_ms":250,"overall_timeout_ms":300000,"emitted_key_capacity":1000,"retry_limit":1},"interval_ms":1000,"reconnect_ms":1000,"outage_heartbeat_ms":60000,"request_timeout_ms":10000,"close_timeout_ms":5000,"request_bytes":4096,"response_bytes":4096,"io_buffer_bytes":64,"channels":8,"values":8,"payload_bytes":64,"cursor_bytes":128,"json_depth":16}"#;
    fn ms(n: u64) -> NonZeroU64 {
        NonZeroU64::new(n).unwrap()
    }
    /// Normal interval 1000 ms, with an optional device cap and onboarding (interval, reads).
    pub(crate) fn policy(cap: Option<u64>, onboarding: Option<(u64, u64)>) -> SourcePolicy {
        let mut policy: SourcePolicy = serde_json::from_str(STORED).unwrap();
        policy.read_cap_interval_ms = cap.map(ms);
        policy.onboarding = onboarding.map(|(interval, reads)| Onboarding {
            interval_ms: ms(interval),
            reads: ms(reads),
        });
        policy
    }

    #[test]
    fn a_stored_policy_without_the_new_fields_parses_and_keeps_its_bytes() {
        let stored: SourcePolicy = serde_json::from_str(STORED).unwrap();
        assert_eq!(stored, policy(None, None));
        assert_eq!(serde_json::to_string(&stored).unwrap(), STORED);
        let with = serde_json::to_string(&policy(Some(200), Some((250, 3)))).unwrap();
        assert_eq!(
            serde_json::from_str::<SourcePolicy>(&with).unwrap(),
            policy(Some(200), Some((250, 3)))
        );
        assert!(
            serde_json::from_str::<SourcePolicy>(&with.replace("\"reads\"", "\"seconds\""))
                .is_err()
        );
    }
    #[test]
    fn without_onboarding_the_normal_interval_is_used() {
        for reads in [0, 1, u64::MAX] {
            assert_eq!(policy(None, None).read_interval(ms(100), reads), ms(1000));
        }
    }
    #[test]
    fn onboarding_faster_than_the_cap_is_raised_to_the_cap() {
        let p = policy(Some(400), Some((50, 3)));
        assert_eq!(p.read_interval(ms(100), 0), ms(400));
        assert_eq!(
            policy(None, Some((50, 3))).read_interval(ms(100), 0),
            ms(100)
        );
    }
    #[test]
    fn onboarding_within_the_cap_lasts_exactly_its_reads_then_the_normal_rate_returns() {
        let p = policy(Some(200), Some((250, 3)));
        let seen: Vec<_> = (0..5).map(|n| p.read_interval(ms(100), n).get()).collect();
        assert_eq!(seen, [250, 250, 250, 1000, 1000]);
        assert_eq!(p.read_interval(ms(100), u64::MAX), ms(1000));
    }
    #[test]
    fn a_device_cap_slower_than_the_host_floor_is_honoured_even_at_the_normal_rate() {
        let p = policy(Some(2000), Some((250, 3)));
        assert_eq!(p.read_interval(ms(100), 0), ms(2000));
        assert_eq!(p.read_interval(ms(100), 3), ms(2000));
    }
    #[test]
    fn a_device_cap_faster_than_the_host_floor_does_not_lower_the_floor() {
        let p = policy(Some(10), Some((20, 3)));
        assert_eq!(p.read_interval(ms(100), 0), ms(100));
        assert_eq!(p.read_interval(ms(100), 3), ms(1000));
    }
}

/// Recovery admission and scheduling; protocol request options remain adapter-owned.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecoveryReadPolicy {
    /// Maximum retained values in one planned recovery chunk.
    pub max_values_per_chunk: NonZeroUsize,
    /// Maximum capability pages requested per second, including continuations.
    pub max_requests_per_s: std::num::NonZeroU32,
    /// Delay before a failed read or unknown eligibility is reconsidered, ms.
    pub retry_after_ms: NonZeroU64,
    /// Poll interval while live delivery or durable dedupe admission is busy, ms.
    pub pause_poll_ms: NonZeroU64,
    /// Total wall-clock budget for one planned chunk, ms.
    pub overall_timeout_ms: NonZeroU64,
    /// Keys handed to sealing but not yet durably confirmed; never evicted.
    pub emitted_key_capacity: NonZeroUsize,
    /// Additional attempts after a failed chunk read.
    pub retry_limit: std::num::NonZeroU32,
}
impl RecoveryReadPolicy {
    fn validate(&self, admission: AdmissionPolicy) -> Result<(), SourceConfigError> {
        if [self.max_values_per_chunk, self.emitted_key_capacity]
            .iter()
            .any(|v| v.get() > admission.max_capacity.get())
            || [
                self.retry_after_ms,
                self.pause_poll_ms,
                self.overall_timeout_ms,
            ]
            .iter()
            .any(|v| v.get() > admission.max_timer_ms.get())
            || u64::from(self.max_requests_per_s.get()) > admission.max_capacity.get() as u64
            || u64::from(self.retry_limit.get()) > admission.max_capacity.get() as u64
        {
            return Err(SourceConfigError::RecoveryPolicy);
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
    /// Fixed argv with exactly one {artifact} or {artifact_absolute}; host budget tokens allowed.
    pub arguments: Vec<String>,
}
impl RuntimeProfile {
    /// Validate pure identity, digest and argument shape without executing a program.
    ///
    /// # Errors
    /// The runtime identity, executable, arguments or budget is invalid.
    pub fn validate(&self) -> Result<(), SourceConfigError> {
        if self.id.trim().is_empty()
            || self.id.chars().any(char::is_control)
            || self.executable.trim().is_empty()
            || self.executable.chars().any(char::is_control)
            || self.sha256.parse::<Hash32>().is_err()
            || self.sha256 != self.sha256.to_ascii_lowercase()
            || self
                .arguments
                .iter()
                .filter(|a| matches!(a.as_str(), "{artifact}" | "{artifact_absolute}"))
                .count()
                != 1
            || self
                .arguments
                .iter()
                .any(|a| a.chars().any(char::is_control))
        {
            return Err(SourceConfigError::RuntimeProfile);
        }
        Ok(())
    }
}

/// Explicit selection for one independently installed adapter implementation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InstalledConnection {
    /// Explicit resource capability; source declarations from earlier versions default to signals.
    #[serde(default)]
    pub resource: crate::adapter::ResourceKind,
    /// Stable source/device identity, independent of protocol or adapter identity.
    pub id: String,
    /// Installed package manifest `id`; must equal `settings.adapter`, and with `version` picks the package launched.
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
    ///
    /// # Errors
    /// The connection identity, pin, selection or policy is invalid.
    pub fn validate(
        &self,
        admission: AdmissionPolicy,
    ) -> Result<Vec<SourceChannel>, SourceConfigError> {
        self.policy.validate(admission)?;
        if self.adapter != self.settings.adapter
            || self.version.trim().is_empty()
            || self.digest.parse::<Hash32>().is_err()
            || self.digest != self.digest.to_ascii_lowercase()
            || self.channels.len() > self.policy.channels.get()
        {
            return Err(SourceConfigError::Connection);
        }
        self.declared_channels()
    }

    /// Admit exact channel identities without inventing a deployment admission
    /// policy while the bootstrap file is being parsed. Startup/review must also
    /// call `validate` with their captured policy before executing a source.
    ///
    /// # Errors
    /// A declared channel is invalid or its identity is duplicated.
    pub fn declared_channels(&self) -> Result<Vec<SourceChannel>, SourceConfigError> {
        let device = DeviceId::new(&self.id).map_err(SourceConfigError::Identity)?;
        let channels = self
            .channels
            .iter()
            .map(|c| {
                c.source_channel(&device)
                    .map_err(SourceConfigError::Channel)
            })
            .collect::<Result<Vec<_>, _>>()?;
        let mut ids = BTreeSet::new();
        if channels.iter().any(|c| !ids.insert(c.id())) {
            return Err(SourceConfigError::DuplicateChannel);
        }
        Ok(channels)
    }
}

/// Existing revision bundle's optional installed-source section; absence is legacy-empty.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InstalledSources {
    /// Reviewed runtime profiles.
    #[serde(rename = "runtime")]
    pub runtimes: Vec<RuntimeProfile>,
    /// Reviewed connections; each declares its independent resource capability.
    #[serde(rename = "source")]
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
    #[serde(default, rename = "runtime")]
    pub runtimes: Vec<RuntimeProfile>,
    /// Desired installed connection catalogue, serialized as `[[source]]` for existing callers.
    #[serde(rename = "source")]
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
    /// The enclosing readiness deadline must admit at least one complete adapter exchange.
    /// Individual request budgets remain connection-owned; this does not extend any request.
    ///
    /// # Errors
    /// The whole-startup readiness budget is below a connection's exchange timeout.
    pub fn validate_readiness(&self, whole_ms: NonZeroU64) -> Result<(), SourceConfigError> {
        for connection in &self.connections {
            if whole_ms < connection.policy.request_timeout_ms {
                return Err(SourceConfigError::Readiness {
                    id: connection.id.clone(),
                    whole_ms,
                    exchange_ms: connection.policy.request_timeout_ms,
                });
            }
        }
        Ok(())
    }

    /// Capture the exact runtime associated with each source before starting or
    /// replacing workers. Unrelated runtime edits do not alter other sources;
    /// a missing reviewed runtime is an error, never a native-entry fallback.
    ///
    /// # Errors
    /// A selected source requires a runtime missing from the captured catalogue.
    pub fn definitions(
        &self,
        security: crate::configuration::SecurityPolicy,
    ) -> Result<Vec<crate::adapter_capabilities::SourceDefinition>, SourceConfigError> {
        self.definitions_for(crate::adapter::ResourceKind::Signals, security)
    }

    /// Capture one resource family with its pinned runtime and security policy.
    /// Callers choose a declared capability family; session ownership stays local.
    ///
    /// # Errors
    /// A selected source requires a runtime missing from the captured catalogue.
    pub fn definitions_for(
        &self,
        resource: crate::adapter::ResourceKind,
        security: crate::configuration::SecurityPolicy,
    ) -> Result<Vec<crate::adapter_capabilities::SourceDefinition>, SourceConfigError> {
        self.connections
            .iter()
            .filter(|connection| connection.resource == resource)
            .map(|connection| {
                let runtime_profile = connection
                    .runtime
                    .as_ref()
                    .map(|id| {
                        self.runtimes
                            .iter()
                            .find(|runtime| &runtime.id == id)
                            .cloned()
                            .ok_or(SourceConfigError::CapturedRuntime)
                    })
                    .transpose()?;
                Ok(crate::adapter_capabilities::SourceDefinition {
                    connection: connection.clone(),
                    runtime_profile,
                    security,
                })
            })
            .collect()
    }

    /// Effective configuration comparison excludes immutable submitted-text evidence.
    pub fn same_configuration(&self, other: &Self) -> bool {
        self.runtimes == other.runtimes && self.connections == other.connections
    }
    /// Validate all entries, including disabled connections, without inventing live values.
    ///
    /// # Errors
    /// A connection or runtime is invalid, duplicated, over budget, or refers to a missing runtime.
    pub fn validate(&self, admission: AdmissionPolicy) -> Result<(), SourceConfigError> {
        let mut runtimes = BTreeSet::new();
        for runtime in &self.runtimes {
            runtime.validate()?;
            if !runtimes.insert(&runtime.id) {
                return Err(SourceConfigError::DuplicateRuntime);
            }
        }
        let mut connections = BTreeSet::new();
        for connection in &self.connections {
            connection.validate(admission)?;
            if !connections.insert(&connection.id) {
                return Err(SourceConfigError::DuplicateConnection);
            }
            if connection
                .runtime
                .as_ref()
                .is_some_and(|id| !runtimes.contains(id))
            {
                return Err(SourceConfigError::MissingRuntime);
            }
        }
        Ok(())
    }
}
