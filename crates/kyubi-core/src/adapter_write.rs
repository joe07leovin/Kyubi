//! Installed write contract. Packages perform one bounded native attempt; the
//! gateway owns approval, audit, retry identity and normal-source readback.
use crate::connection_setup::SetupDraft;
use serde::{Deserialize, Serialize};
use std::num::NonZeroUsize;

/// Immutable contract name, independent of deployment settings.
pub const CONTRACT: &str = "write-v1";
/// Immutable frame representation version.
pub const VERSION: u32 = 1;

/// How the gateway confirms what an accepted attempt changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Readback {
    /// A newer reading of the same channel from the normal read path, sealed
    /// in the raw log under the declared namespace. Never the package itself.
    NormalSource,
}

/// Package-owned write declaration, returned by [`Operation::Declare`]. The
/// installed artifact is digest-pinned, so the declaration is fixed per digest.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Declaration {
    /// Namespace of the written channel, matching the normal source's namespace.
    pub namespace: String,
    /// Value encoding names (`PayloadEncoding::name`) this package can write.
    pub encodings: Vec<String>,
    /// Smallest native value the package accepts.
    pub minimum: i64,
    /// Largest native value the package accepts.
    pub maximum: i64,
    /// Shortest single-attempt deadline the package accepts (ms).
    pub deadline_min_ms: u32,
    /// Longest single-attempt deadline the package accepts (ms).
    pub deadline_max_ms: u32,
    /// How an accepted attempt is confirmed.
    pub readback: Readback,
    /// Bound on one encoded frame in either direction, delimiter included.
    pub frame_bytes: NonZeroUsize,
    /// Workspace settings owner whose reviewed document the package resolves.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings_owner: Option<String>,
}
impl Declaration {
    /// Refuse an empty, inverted or unbounded declaration.
    pub fn validate(&self) -> Result<(), &'static str> {
        let text = |value: &str| !value.trim().is_empty() && !value.chars().any(char::is_control);
        if !text(&self.namespace)
            || self.encodings.is_empty()
            || self
                .encodings
                .iter()
                .any(|name| crate::PayloadEncoding::from_name(name).is_none())
            || self.minimum > self.maximum
            || self.deadline_min_ms == 0
            || self.deadline_min_ms > self.deadline_max_ms
            || self.settings_owner.as_deref().is_some_and(|id| !text(id))
        {
            return Err("invalid write declaration");
        }
        Ok(())
    }
    /// Whether this native value lies in the declared range.
    pub fn accepts(&self, value: i64) -> bool {
        (self.minimum..=self.maximum).contains(&value)
    }
}

/// One person-approved target, captured once when a session opens.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Target {
    /// Plant device identity shared with the normal source.
    pub device: String,
    /// Package-interpreted connection location.
    pub endpoint: String,
    /// Package-interpreted native address.
    pub address: String,
    /// Declared value encoding name.
    pub encoding: String,
}

/// Why the package can establish that nothing was sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NotSent {
    /// No device connection was established.
    NotConnected,
    /// The package does not own or support this target.
    UnsupportedTarget,
    /// The value failed validation or conversion before dispatch.
    InvalidValue,
    /// The deadline expired before dispatch.
    DeadlineExpired,
}

/// Exactly one ordered request, correlated across the private process pipe.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    /// Fixed contract version.
    pub version: u32,
    /// Strictly increasing correlation identity.
    pub request_id: u64,
    /// Requested operation.
    pub operation: Operation,
}
/// Small write capability surface; no approval, audit or retry operation exists.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Operation {
    /// Return the package's write declaration.
    Declare {},
    /// Resolve a reviewed workspace settings document into opaque operating data.
    Resolve {
        /// Reviewed settings document text.
        document: String,
        /// Saved owner draft, if the workspace holds one.
        saved: Option<SetupDraft>,
    },
    /// Validate and capture one target. No device I/O happens before Write.
    Open {
        /// Person-approved target.
        target: Target,
        /// Operating data previously returned by Resolve, if any.
        operating: Option<String>,
    },
    /// One bounded native attempt. Never retried by the package.
    Write {
        /// Correlation identity, never a retry instruction.
        id: String,
        /// Native value within the declared range.
        value: i64,
        /// Attempt deadline within the declared range (ms).
        timeout_ms: u32,
    },
    /// Release resources and stop.
    Close {},
}
/// Correlated package response.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reply {
    /// Fixed contract version.
    pub version: u32,
    /// The request this answers.
    pub request_id: u64,
    /// Operation result.
    pub outcome: Outcome,
}
/// Operation results. Accepted is never confirmation.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "outcome", rename_all = "snake_case", deny_unknown_fields)]
pub enum Outcome {
    /// Write declaration.
    Declared {
        /// Package declaration.
        declaration: Declaration,
    },
    /// Opaque, package-validated operating data.
    Resolved {
        /// Canonical text the gateway binds into its policy digest.
        operating: String,
    },
    /// Target captured.
    Opened {},
    /// Native acceptance; normal-source readback is still required.
    Accepted {
        /// Native status code.
        status: u32,
    },
    /// Definite native refusal.
    Rejected {
        /// Native status code.
        status: u32,
    },
    /// The attempt may have reached the device.
    Uncertain {},
    /// Nothing was sent.
    NotSent {
        /// Why.
        reason: NotSent,
    },
    /// Invalid operation or configuration; nothing was sent.
    Refused {
        /// One-line package diagnostic without secrets.
        reason: String,
    },
    /// Resources released.
    Closed {},
}

#[cfg(test)]
mod tests {
    use super::*;
    fn declaration() -> Declaration {
        Declaration {
            namespace: "loopback".into(),
            encodings: vec!["i16be".into()],
            minimum: -10,
            maximum: 10,
            deadline_min_ms: 1,
            deadline_max_ms: 100,
            readback: Readback::NormalSource,
            frame_bytes: NonZeroUsize::MIN,
            settings_owner: None,
        }
    }
    #[test]
    fn declarations_are_bounded_and_ranges_are_inclusive() {
        let valid = declaration();
        assert!(valid.validate().is_ok());
        assert!(valid.accepts(10) && valid.accepts(-10) && !valid.accepts(11));
        for broken in [
            Declaration {
                encodings: vec!["unknown".into()],
                ..declaration()
            },
            Declaration {
                minimum: 11,
                ..declaration()
            },
            Declaration {
                deadline_min_ms: 0,
                ..declaration()
            },
            Declaration {
                namespace: " ".into(),
                ..declaration()
            },
        ] {
            assert!(broken.validate().is_err());
        }
    }
}
