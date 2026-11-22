//! Installed gateway packages: write drivers and command intake, each its own
//! process on a pipe of newline-delimited JSON frames.
//!
//! The gateway owns policy, approvals, audit, "never twice" and read-back; a
//! write package performs one attempt per frame, an intake package carries
//! requests in and results out. Neither knows the other or the gateway's log.
//! Every value here is neutral: addresses, endpoints and settings documents
//! are opaque text interpreted only by the package that declared them.
use crate::connection_setup::SetupDraft;
use serde::{Deserialize, Serialize};
use std::num::{NonZeroU64, NonZeroUsize};

/// Contract of a write-driver package.
pub const WRITE_CONTRACT: &str = "write-v1";
/// Contract of a command-intake package.
pub const INTAKE_CONTRACT: &str = "intake-v1";

/// Manifest-owned declaration of a gateway package.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Declaration {
    /// The adapter id of the channels a write driver owns (the same id its
    /// read-back source records); absent for intake.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adapter: Option<String>,
    /// Largest frame either side writes, newline included.
    pub frame_bytes: NonZeroUsize,
    /// Longest wait for the package's answer to `open`.
    pub open_ms: NonZeroU64,
    /// The driver keeps the fencing rule ([`WriteFrame::fence`]): it takes writes only from the
    /// highest number it has seen, kept across restarts. A driver without it is sent nothing
    /// once this box holds a fencing number (after a takeover).
    #[serde(default, skip_serializing_if = "fenced::is_off")]
    pub fencing: bool,
}
impl Declaration {
    /// Refuse an empty or control-character adapter id.
    ///
    /// # Errors
    /// The adapter id is unusable.
    pub fn validate(&self) -> Result<(), &'static str> {
        if self
            .adapter
            .as_ref()
            .is_some_and(|a| a.is_empty() || a.chars().any(|c| c.is_control() || c == '/'))
        {
            return Err("invalid write-driver adapter id");
        }
        Ok(())
    }
}

/// Host to write-driver package.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum DriverRequest {
    /// First frame: the one target this process owns.
    Open(DriverOpen),
    /// One attempt; answered by exactly one [`DriverReply::Outcome`].
    Write(WriteFrame),
}

/// The target and settings of one driver process.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DriverOpen {
    /// Device id.
    pub device: String,
    /// Channel address, opaque to the host.
    pub address: String,
    /// Far-side endpoint, opaque to the host.
    pub endpoint: String,
    /// Package-private absolute state directory (trust stores and the like).
    pub state: String,
    /// The person's explicit consent to an unsecured simulator connection.
    pub acknowledge_insecure: bool,
    /// The reviewed settings document (TOML text) the package reads its own
    /// table from: the selected workspace configuration, or the driver's file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub document: Option<String>,
    /// The retained settings draft for this package, when the workspace holds one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub saved: Option<SetupDraft>,
    /// What the target holds: a payload encoding's name (`i16be`, `f32be`, `bool`…); `i16be`
    /// when absent (packages and hosts from before typed writes).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub encoding: Option<String>,
    /// Credentials the host resolved for the references its pin names (a package runs with an
    /// empty environment and resolves nothing itself); absent when none are named.
    #[serde(default, skip_serializing_if = "HostSecrets::is_empty")]
    pub secrets: HostSecrets,
}

/// Credential values by their reference (`env:NAME`); shown by reference only, never by value.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct HostSecrets(pub std::collections::BTreeMap<String, String>);
impl HostSecrets {
    /// Whether none are given.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    /// The value for a reference.
    pub fn get(&self, reference: &str) -> Option<&str> {
        self.0.get(reference).map(String::as_str)
    }
}
impl std::fmt::Debug for HostSecrets {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.0.keys()).finish()
    }
}

/// One command attempt.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WriteFrame {
    /// Command id, for correlation only (never a retry instruction).
    pub id: String,
    /// Native value.
    pub value: i64,
    /// The attempt's budget, ms.
    pub timeout_ms: u32,
    /// The sending box's fencing number (warm standby, [`fenced`]): a package takes writes only
    /// from the highest number it has seen. Absent (0) before any takeover, so packages from
    /// before fencing keep working; after a takeover the field is present and such a package
    /// refuses the frame (unknown field) rather than take writes from two boxes.
    #[serde(default, skip_serializing_if = "fenced::is_unset")]
    pub fence: u64,
    /// A business write's sealed parameters (a JSON object as text); absent for a device write.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parameters: Option<String>,
}

/// Fencing numbers on the write pipe.
pub mod fenced {
    /// Whether no takeover has numbered this box yet.
    #[allow(clippy::trivially_copy_pass_by_ref)] // serde's skip_serializing_if passes a reference
    pub fn is_unset(fence: &u64) -> bool {
        *fence == 0
    }

    /// Whether a declaration leaves fencing out.
    #[allow(clippy::trivially_copy_pass_by_ref)] // serde's skip_serializing_if passes a reference
    pub fn is_off(fencing: &bool) -> bool {
        !*fencing
    }
}

/// Write-driver package to host.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum DriverReply {
    /// The target is owned; `settings` is the canonical effective settings
    /// document (JSON text) the gateway binds into its policy digest.
    Ready {
        /// Canonical settings as JSON text.
        settings: String,
    },
    /// Open refused; the reason is shown and nothing was sent.
    Refused {
        /// Bounded plain reason.
        reason: String,
    },
    /// The result of the last write frame.
    Outcome(WireOutcome),
}

/// One attempt's result, mirroring the gateway's write port.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum WireOutcome {
    /// The far side accepted; read-back still decides.
    Accepted(u32),
    /// The far side refused.
    Rejected(u32),
    /// It may have reached the device.
    Uncertain,
    /// Nothing was sent.
    NotSent(WireNotSent),
    /// A business system created the record and named it (its id); read-back still decides.
    Created(String),
}

/// Why nothing was sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WireNotSent {
    /// No connection.
    NotConnected,
    /// Not this driver's target.
    UnsupportedTarget,
    /// The value cannot be represented.
    InvalidValue,
    /// The deadline passed before sending.
    DeadlineExpired,
    /// The frame's fencing number is lower than one the package has seen: another box took over.
    Fenced,
}

/// Host to intake package.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum IntakeRequest {
    /// First frame.
    Open(IntakeOpen),
    /// Publish one result to `actor`; best effort, never awaited for durability.
    Result {
        /// The requester or approver the result is for.
        actor: String,
        /// Result body (JSON text).
        body: String,
    },
}
impl std::fmt::Debug for IntakeRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Open(open) => f.debug_tuple("Open").field(&open.edge).finish(),
            Self::Result { actor, .. } => f.debug_struct("Result").field("actor", actor).finish(),
        }
    }
}

/// Intake identity, login and opaque transport settings.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IntakeOpen {
    /// Collector identity the intake serves.
    pub edge: String,
    /// Client identity on the transport.
    pub client: String,
    /// Login name, resolved by the host's credential provider.
    pub username: String,
    /// Login secret, resolved by the host's credential provider.
    pub password: String,
    /// The package's own settings document (TOML text).
    pub settings: String,
}

impl std::fmt::Debug for IntakeOpen {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IntakeOpen")
            .field("edge", &self.edge)
            .field("client", &self.client)
            .finish_non_exhaustive()
    }
}

/// Intake package to host.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum IntakeReply {
    /// Open accepted.
    Ready,
    /// Open refused.
    Refused {
        /// Bounded plain reason.
        reason: String,
    },
    /// One received message, already split into neutral parts.
    Delivery(Delivery),
    /// A message arrived outside the transport's address contract (an ACL fault).
    Foreign,
    /// The transport is down; the package reconnects by itself.
    Down,
}

/// A received request or approval.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Delivery {
    /// The transport-authenticated principal.
    pub actor: String,
    /// `request` or `approve` (or anything else, which the host refuses).
    pub action: String,
    /// Whether the transport replayed a stored message.
    pub retained: bool,
    /// Raw bounded body; parsing is the host's.
    pub payload: Vec<u8>,
}

/// One command left in a gateway's inbox folder by a screen or a rule: who asks, what (`request`,
/// `approve`, `refuse`) and the action's JSON body. The writer (the front door, the rules runtime)
/// has authenticated the person; the inbox folder is readable and writable by Kyubi only.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InboxCommand {
    /// The signed-in person (or `rule:<id>` for a rule's suggestion).
    pub actor: String,
    /// `request`, `approve` or `refuse`.
    pub action: String,
    /// The action's body, as the gateway reads it.
    pub body: serde_json::Value,
}
impl InboxCommand {
    /// The file name an inbox command is written under: ordered by the time it was left, then
    /// a writer-chosen distinct part. Readers take only names ending `.json`, in name order.
    pub fn file_name(at_ms: u64, distinct: &str) -> String {
        let distinct: String = distinct
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .take(32)
            .collect();
        format!("{at_ms:015}-{distinct}.json")
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "test fixture")]
    use super::*;
    #[test]
    fn frames_round_trip_and_refuse_unknown_fields() {
        let frame = DriverReply::Outcome(WireOutcome::NotSent(WireNotSent::NotConnected));
        let text = serde_json::to_string(&frame).unwrap();
        assert_eq!(text, r#"{"outcome":{"not_sent":"not_connected"}}"#);
        assert_eq!(serde_json::from_str::<DriverReply>(&text).unwrap(), frame);
        assert!(
            serde_json::from_str::<DriverRequest>(
                r#"{"write":{"id":"a","value":1,"timeout_ms":1,"x":1}}"#
            )
            .is_err()
        );
        let declaration = Declaration {
            adapter: Some(String::new()),
            frame_bytes: NonZeroUsize::MIN,
            open_ms: NonZeroU64::MIN,
            fencing: false,
        };
        assert!(declaration.validate().is_err());
        // Before any takeover a frame has no fence, so packages from before fencing read it;
        // a numbered frame carries it, and such a package refuses it (unknown field).
        let plain = WriteFrame {
            id: "a".into(),
            value: 1,
            timeout_ms: 1,
            fence: 0,
            parameters: None,
        };
        assert_eq!(
            serde_json::to_string(&plain).unwrap(),
            r#"{"id":"a","value":1,"timeout_ms":1}"#
        );
        let numbered = WriteFrame { fence: 2, ..plain };
        let text = serde_json::to_string(&numbered).unwrap();
        assert_eq!(text, r#"{"id":"a","value":1,"timeout_ms":1,"fence":2}"#);
        assert_eq!(serde_json::from_str::<WriteFrame>(&text).unwrap(), numbered);
    }
}
