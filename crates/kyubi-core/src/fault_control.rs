//! Host-owned limits. No protocol dispatch or connection-local identity here.

/// Failure while validating fault control.
#[derive(Debug, thiserror::Error)]
pub enum FaultControlError {
    /// The physical address has a forbidden or missing component.
    #[error("Invalid device address: use a host, IP literal or credential-free URI")]
    Address,
    /// URI/host parsing failed; the diagnostic deliberately omits the input.
    #[error("Invalid device address: use a host, IP literal or credential-free URI")]
    AddressParse(#[source] url::ParseError),

    /// Invalid host fault controls: durations, backoff or restart count exceed admission.
    #[error("Invalid host fault controls: durations, backoff or restart count exceed admission")]
    Policy,
    /// ReadInterval validation failed.
    #[error(
        "Source {id}: read interval {interval_ms} ms is below host minimum {minimum_ms} ms; choose a slower interval"
    )]
    ReadInterval {
        /// Captured source identity.
        id: String,
        /// Requested read interval in milliseconds.
        interval_ms: NonZeroU64,
        /// Host minimum read interval in milliseconds.
        minimum_ms: NonZeroU64,
    },
    /// The onboarding read interval is slower than the normal read interval.
    #[error(
        "Source {id}: onboarding read interval is slower than the normal read interval; choose a faster one or remove it"
    )]
    OnboardingInterval {
        /// Captured source identity.
        id: String,
    },
    /// Source {id}: reconnect wait exceeds host maximum fault wait.
    #[error("Source {id}: reconnect wait exceeds host maximum fault wait")]
    ReconnectDelay {
        /// Captured source identity.
        id: String,
    },
}

use crate::{configuration::AdmissionPolicy, installed_sources::InstalledSources};
use serde::{Deserialize, Serialize};
use std::num::{NonZeroU32, NonZeroU64};

/// Explicit startup policy; durations are milliseconds, counts are attempts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FaultControls {
    /// Smallest allowed interval between read starts for one device address.
    pub min_read_interval_ms: NonZeroU64,
    /// Maximum growing transient failure wait.
    pub max_fault_wait_ms: NonZeroU64,
    /// Multiplication of the wait after another consecutive fault.
    pub backoff_multiplier: NonZeroU32,
    /// Long wait before trying malformed far-side data again.
    pub malformed_retry_ms: NonZeroU64,
    /// Maximum child crash restarts in a rolling hour.
    pub restart_limit_per_hour: NonZeroU32,
    /// Time an uncertain target remains claimed before manual inspection is required.
    pub uncertain_release_ms: NonZeroU64,
}
impl FaultControls {
    /// Refuse impossible policies rather than rewriting operator choices.
    ///
    /// # Errors
    /// A duration, backoff factor or restart count violates admission or the host policy ordering.
    pub fn validate(self, admission: AdmissionPolicy) -> Result<(), FaultControlError> {
        if [
            self.min_read_interval_ms,
            self.max_fault_wait_ms,
            self.malformed_retry_ms,
            self.uncertain_release_ms,
        ]
        .iter()
        .any(|v| v.get() > admission.max_timer_ms.get())
            || self.backoff_multiplier.get() < 2
            || self.restart_limit_per_hour.get() as usize > admission.max_capacity.get()
            || self.max_fault_wait_ms < self.min_read_interval_ms
            || self.malformed_retry_ms < self.max_fault_wait_ms
        {
            return Err(FaultControlError::Policy);
        }
        Ok(())
    }
    /// Check before launching any live connection, including replacement workers.
    ///
    /// # Errors
    /// An enabled signal source violates the host pacing or reconnect policy.
    pub fn validate_sources(self, sources: &InstalledSources) -> Result<(), FaultControlError> {
        for c in &sources.connections {
            if !c.enabled
                || c.resource != crate::adapter::ResourceKind::Signals
                || c.channels.is_empty()
            {
                continue;
            }
            self.validate_source(&c.id, &c.policy)?;
        }
        Ok(())
    }
    /// A profile may increase the interval but cannot lower the host floor. An onboarding
    /// interval faster than the read cap is not refused: `SourcePolicy::read_interval`
    /// raises it to the cap.
    ///
    /// # Errors
    /// The source interval is below the host floor, its onboarding interval is slower than its
    /// normal interval, its reconnect delay exceeds the ceiling, or its device address is invalid.
    pub fn validate_source(
        self,
        id: &str,
        p: &crate::installed_sources::SourcePolicy,
    ) -> Result<(), FaultControlError> {
        if p.interval_ms < self.min_read_interval_ms {
            return Err(FaultControlError::ReadInterval {
                id: id.to_owned(),
                interval_ms: p.interval_ms,
                minimum_ms: self.min_read_interval_ms,
            });
        }
        if p.onboarding.is_some_and(|o| o.interval_ms > p.interval_ms) {
            return Err(FaultControlError::OnboardingInterval { id: id.to_owned() });
        }
        if p.reconnect_ms > self.max_fault_wait_ms {
            return Err(FaultControlError::ReconnectDelay { id: id.to_owned() });
        }
        if let Some(address) = &p.device_address {
            canonical_device_address(address)?;
        }
        Ok(())
    }
}

/// Canonical physical address: URI host, IP literal or DNS name. A network port,
/// scheme or resource path never creates a second budget for the same machine.
/// DNS aliases require the same explicit address; no network lookup is performed.
///
/// # Errors
/// The address is empty, malformed, control-bearing, or contains credentials, a query or a fragment.
pub fn canonical_device_address(value: &str) -> Result<String, FaultControlError> {
    let invalid = || FaultControlError::Address;
    let value = value.trim();
    if value.is_empty() || value.chars().any(char::is_control) {
        return Err(invalid());
    }
    if let Ok(ip) = value.parse::<std::net::IpAddr>() {
        return Ok(ip_key(ip));
    }
    let uri = if value.contains("://") {
        value.to_owned()
    } else {
        format!("device://{value}")
    };
    let url = url::Url::parse(&uri).map_err(FaultControlError::AddressParse)?;
    if !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(invalid());
    }
    match url.host() {
        Some(url::Host::Ipv4(ip)) => Ok(ip.to_string()),
        Some(url::Host::Ipv6(ip)) => Ok(ip_key(ip.into())),
        Some(url::Host::Domain(name)) => {
            let name = match url::Host::parse(name).map_err(FaultControlError::AddressParse)? {
                url::Host::Ipv4(ip) => return Ok(ip.to_string()),
                url::Host::Ipv6(ip) => return Ok(ip_key(ip.into())),
                url::Host::Domain(name) => name.trim_end_matches('.').to_ascii_lowercase(),
            };
            if name.is_empty() {
                Err(invalid())
            } else {
                Ok(name)
            }
        }
        None => Err(invalid()),
    }
}
fn ip_key(ip: std::net::IpAddr) -> String {
    match ip {
        std::net::IpAddr::V6(ip) => ip
            .to_ipv4_mapped()
            .map_or_else(|| ip.to_string(), |v| v.to_string()),
        _ => ip.to_string(),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn aliases_of_an_address_share_a_device_despite_ports_and_paths() {
        for v in [
            "PLC.Example.",
            "tcp://plc.example:502/path",
            "https://PLC.EXAMPLE:443/other",
        ] {
            assert_eq!(canonical_device_address(v).unwrap(), "plc.example");
        }
        for v in [
            "127.0.0.1",
            "tcp://127.0.0.1:502",
            "tcp://127.1:80",
            "127.000.000.001:502",
            "[::ffff:127.0.0.1]:80",
        ] {
            assert_eq!(canonical_device_address(v).unwrap(), "127.0.0.1");
        }
        for v in ["::1", "[0:0:0:0:0:0:0:1]:502"] {
            assert_eq!(canonical_device_address(v).unwrap(), "::1");
        }
        assert!(canonical_device_address("tcp://user:secret@host").is_err());
    }
    #[test]
    fn onboarding_slower_than_the_normal_interval_is_refused_and_a_fast_one_is_left_to_the_cap() {
        use crate::installed_sources::read_interval_tests::policy;
        let controls: FaultControls = serde_json::from_str(
            r#"{"min_read_interval_ms":100,"max_fault_wait_ms":60000,"backoff_multiplier":2,"malformed_retry_ms":60000,"restart_limit_per_hour":3,"uncertain_release_ms":1000}"#,
        )
        .unwrap();
        assert!(matches!(
            controls.validate_source("s", &policy(None, Some((1001, 3)))),
            Err(FaultControlError::OnboardingInterval { id }) if id == "s"
        ));
        for onboarding in [None, Some((1000, 3)), Some((1, 3))] {
            controls
                .validate_source("s", &policy(Some(1), onboarding))
                .unwrap();
        }
    }
}
