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

/// Contract of a write-driver package. `write-v2`: every write carries the sending box's
/// generation and sequence, the open answer declares the point's fence form or that it has none,
/// and a controller that restarted is re-seeded (docs/designs/write-ownership.md).
pub const WRITE_CONTRACT: &str = "write-v2";
/// Contract of a command-intake package. `intake-v2`: a delivery and an inbox command carry the
/// person's signature ([`Assertion`]); a v1 package carried none, so nothing it hands over can
/// approve.
pub const INTAKE_CONTRACT: &str = "intake-v2";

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
    /// Re-seed a controller that restarted (its fence keeps [`WireKeeps::Reseed`]) with the
    /// lease holder's pair; answered by exactly one [`DriverReply::Outcome`].
    Reseed(ReseedFrame),
    /// Commissioning: one deliberately stale write, carried to the controller past the package's
    /// own fence (which would refuse it) and never kept by it; taken only with a pair below the
    /// last one the package sent. Answered by exactly one [`DriverReply::Outcome`].
    Stale(WriteFrame),
}

/// The lease holder's pair, for a controller that forgot its last one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReseedFrame {
    /// The holder's lease generation.
    pub generation: u64,
    /// The holder's next sequence, sealed before the frame leaves.
    pub sequence: u64,
    /// The attempt's budget, ms.
    pub timeout_ms: u32,
}

/// The target and settings of one driver process.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DriverOpen {
    /// The gateway point's device id; the host refuses any command whose target names another device.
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

/// Whether `host` is a loopback address written as an address: one optional `[` `]` pair is
/// stripped, the rest must parse as an IP address in 127.0.0.0/8 or be `::1`. No name counts,
/// `localhost` included: a hosts file or resolver can send a name anywhere. The one loopback rule
/// every plain-text connection (write drivers, HTTP) applies.
#[must_use]
pub fn is_loopback_host(host: &str) -> bool {
    let bare = host
        .strip_prefix('[')
        .and_then(|h| h.strip_suffix(']'))
        .unwrap_or(host);
    bare.parse::<std::net::IpAddr>()
        .is_ok_and(|address| address.is_loopback())
}

/// The one plain-text rule every write driver applies before it connects without TLS: only with
/// the person's explicit simulator consent ([`DriverOpen::acknowledge_insecure`]) and only to a
/// loopback address ([`is_loopback_host`]). Everything else needs TLS with a login.
///
/// # Errors
/// No consent, or a host that is not a loopback address; the text says which.
pub fn plain_text_allowed(acknowledge_insecure: bool, host: &str) -> Result<(), &'static str> {
    if !acknowledge_insecure {
        return Err("plain text needs explicit simulator consent; otherwise use TLS with a login");
    }
    if !is_loopback_host(host) {
        return Err(
            "plain text goes only to a simulator on this computer (loopback); otherwise use TLS with a login",
        );
    }
    Ok(())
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
    /// The sending box's lease generation (0 on a box without a lease).
    pub generation: u64,
    /// The sending box's sequence within that generation.
    pub sequence: u64,
    /// A business write's sealed parameters (a JSON object as text); absent for a device write.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parameters: Option<String>,
    /// A conditional write's condition, for a point whose package declared one: the controller
    /// applies the value only while the point holds this one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expect: Option<WireExpect>,
}

/// The value a conditional write expects the point to hold, and the point's tolerance.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WireExpect {
    /// The value, raw in the target's encoding.
    pub value: i64,
    /// The point's one tolerance in its own value, an `f64`'s bits.
    pub tolerance: u64,
}

/// How a point's writes prove themselves, declared by the package from its profile when it
/// opens the point.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum WireFencing {
    /// One request carries the pair, the request id and the value; the controller checks it.
    Fenced {
        /// The form's neutral name.
        form: String,
        /// How the controller keeps its last pair across its own restart.
        keeps: WireKeeps,
    },
    /// No fence form for this point.
    Unfenced {
        /// Why, in plain words.
        reason: String,
    },
}

/// How a controller keeps its last pair across its restart.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WireKeeps {
    /// Retentive storage.
    Retentive,
    /// Re-seeded by the lease holder after the restart signal shows a restart.
    Reseed,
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
        /// The point's fence form, or why it has none.
        fencing: WireFencing,
        /// Whether the point's profile declares a conditional write (absent: none).
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        conditional: bool,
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
    /// The controller's program refused, and said why; nothing was applied.
    Refused(WireRefusal),
    /// It may have reached the device.
    Uncertain,
    /// Nothing was sent.
    NotSent(WireNotSent),
    /// A business system created the record and named it (its id); read-back still decides.
    Created(String),
}

/// Why a controller's program refused a request.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WireRefusal {
    /// The pair is not above the last one taken for another request.
    Stale,
    /// A conditional write: the point does not hold the expected value.
    Moved,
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
    /// The frame's pair is not above the last one taken for another request.
    Fenced,
    /// The controller restarted and waits for the lease holder's re-seed.
    Reseed,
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

/// A received request or approval. Every part is the transport's claim: the gateway believes
/// an approval only from its [`Assertion`], verified against the signed approval policy.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Delivery {
    /// The principal the transport names (a label, never an authority).
    pub actor: String,
    /// `request` or `approve` (or anything else, which the host refuses).
    pub action: String,
    /// Whether the transport replayed a stored message.
    pub retained: bool,
    /// Raw bounded body; parsing is the host's.
    pub payload: Vec<u8>,
    /// The person's signature over the action (intake-v2); absent from a transport that carries
    /// none, which can then only ask.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assertion: Option<Assertion>,
}

/// One command left in a gateway's inbox folder by a screen or a rule: who asks, what (`request`,
/// `approve`, `refuse`, ...) and the action's JSON body, with the person's signature when the
/// action needs one. The folder is Kyubi's own, but whoever can write it can still only ask: an
/// approval counts only with a signature from a key in the signed approval policy.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InboxCommand {
    /// The person (or `rule-<id>` for a rule's suggestion) the command names.
    pub actor: String,
    /// `request`, `approve` or `refuse`.
    pub action: String,
    /// The action's body, as the gateway reads it.
    pub body: serde_json::Value,
    /// The person's signature over the action (intake-v2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assertion: Option<Assertion>,
}

/// A person's signature over one action's digest, as a transport carries it. Never trusted by
/// itself: the gateway verifies it against the signed approval policy.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Assertion {
    /// A WebAuthn assertion from the person's own security key.
    Key(KeySignature),
    /// The weaker tier: the front door's countersignature that the signed-in person confirmed.
    /// Taken only where the signed policy allows it for the point's class, and never for
    /// clearing the kill switch or changing the policy.
    FrontDoor(FrontDoorSignature),
}

/// A WebAuthn assertion, each part base64url without padding, exactly as the browser gave it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KeySignature {
    /// The credential id.
    pub credential: String,
    /// The authenticator data.
    pub authenticator_data: String,
    /// The client data JSON.
    pub client_data: String,
    /// The signature over the authenticator data and the client data's SHA-256.
    pub signature: String,
}

/// The front door's countersignature: the person it signed in, and its Ed25519 signature (hex)
/// over the action's digest.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FrontDoorSignature {
    /// The signed-in person.
    pub person: String,
    /// Ed25519 signature, hex.
    pub signature: String,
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
    fn plain_text_needs_consent_and_a_loopback_address() {
        for host in ["127.0.0.1", "127.0.0.2", "127.255.255.254", "::1", "[::1]"] {
            assert_eq!(plain_text_allowed(true, host), Ok(()), "{host}");
            assert!(plain_text_allowed(false, host).is_err(), "{host}");
        }
        // A name is never trusted, `localhost` included: the hosts file can redirect it.
        for host in [
            "localhost",
            "LOCALHOST",
            "localhost.",
            "10.0.0.5",
            "broker.plant",
            "127.0.0.1.evil",
            "localhost.evil",
            "0.0.0.0",
            "::",
            "[::]",
            "::ffff:127.0.0.1",
            "[[::1]]",
            "[127.0.0.1",
            "128.0.0.1",
            "",
        ] {
            assert!(plain_text_allowed(true, host).is_err(), "{host}");
        }
    }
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
        };
        assert!(declaration.validate().is_err());
        // Every write carries the pair; a frame without it (write-v1) is refused, never taken
        // as generation 0.
        let frame = WriteFrame {
            id: "a".into(),
            value: 1,
            timeout_ms: 1,
            generation: 2,
            sequence: 9,
            parameters: None,
            expect: None,
        };
        let text = serde_json::to_string(&frame).unwrap();
        assert_eq!(
            text,
            r#"{"id":"a","value":1,"timeout_ms":1,"generation":2,"sequence":9}"#
        );
        assert_eq!(serde_json::from_str::<WriteFrame>(&text).unwrap(), frame);
        assert!(
            serde_json::from_str::<WriteFrame>(r#"{"id":"a","value":1,"timeout_ms":1}"#).is_err()
        );
        for malformed in [
            r#""generation":-1"#,
            r#""generation":"2""#,
            r#""generation":1e40"#,
        ] {
            assert!(
                serde_json::from_str::<WriteFrame>(&format!(
                    r#"{{"id":"a","value":1,"timeout_ms":1,{malformed},"sequence":0}}"#
                ))
                .is_err(),
                "a malformed generation is refused: {malformed}"
            );
        }
        let ready = DriverReply::Ready {
            settings: "{}".into(),
            fencing: WireFencing::Fenced {
                form: "register-block".into(),
                keeps: WireKeeps::Reseed,
            },
            conditional: false,
        };
        let text = serde_json::to_string(&ready).unwrap();
        assert_eq!(
            text,
            r#"{"ready":{"settings":"{}","fencing":{"fenced":{"form":"register-block","keeps":"reseed"}}}}"#
        );
        assert_eq!(serde_json::from_str::<DriverReply>(&text).unwrap(), ready);
        assert!(
            serde_json::from_str::<DriverReply>(r#"{"ready":{"settings":"{}"}}"#).is_err(),
            "a package that declares nothing is refused"
        );
        assert_eq!(WRITE_CONTRACT, "write-v2");
        // A conditional point says so; its write carries the condition, its refusal the reason.
        let conditional: DriverReply = serde_json::from_str(
            r#"{"ready":{"settings":"{}","fencing":{"unfenced":{"reason":"r"}},"conditional":true}}"#,
        )
        .unwrap();
        assert!(matches!(
            conditional,
            DriverReply::Ready {
                conditional: true,
                ..
            }
        ));
        let frame: WriteFrame = serde_json::from_str(
            r#"{"id":"a","value":1,"timeout_ms":1,"generation":2,"sequence":9,"expect":{"value":5,"tolerance":0}}"#,
        )
        .unwrap();
        assert_eq!(
            frame.expect,
            Some(WireExpect {
                value: 5,
                tolerance: 0
            })
        );
        assert_eq!(
            serde_json::to_string(&DriverReply::Outcome(WireOutcome::Refused(
                WireRefusal::Stale
            )))
            .unwrap(),
            r#"{"outcome":{"refused":"stale"}}"#
        );
    }

    #[test]
    fn a_delivery_and_an_inbox_command_carry_a_signature_only_when_given() {
        // Without a signature both read and write exactly as before the field: a v1 package's
        // frame is still read, and it simply can never approve.
        let plain = Delivery {
            actor: "ann".into(),
            action: "request".into(),
            retained: false,
            payload: b"{}".to_vec(),
            assertion: None,
        };
        let text = serde_json::to_string(&plain).unwrap();
        assert!(!text.contains("assertion"));
        assert_eq!(serde_json::from_str::<Delivery>(&text).unwrap(), plain);
        let signed = Delivery {
            assertion: Some(Assertion::Key(KeySignature {
                credential: "Y3JlZA".into(),
                authenticator_data: "YQ".into(),
                client_data: "Yw".into(),
                signature: "cw".into(),
            })),
            ..plain
        };
        let text = serde_json::to_string(&signed).unwrap();
        assert!(text.contains(r#""assertion":{"key":{"credential":"Y3JlZA""#));
        assert_eq!(serde_json::from_str::<Delivery>(&text).unwrap(), signed);
        // Unknown parts are refused, in the signature too.
        assert!(
            serde_json::from_str::<InboxCommand>(
                r#"{"actor":"a","action":"approve","body":{},"assertion":{"key":{"credential":"x","authenticator_data":"x","client_data":"x","signature":"x","extra":1}}}"#
            )
            .is_err()
        );
        assert!(
            serde_json::from_str::<InboxCommand>(
                r#"{"actor":"a","action":"approve","body":{},"assertion":{"password":"x"}}"#
            )
            .is_err()
        );
        let countersigned: InboxCommand = serde_json::from_str(
            r#"{"actor":"a","action":"approve","body":{},"assertion":{"front_door":{"person":"a","signature":"00"}}}"#,
        )
        .unwrap();
        assert!(matches!(
            countersigned.assertion,
            Some(Assertion::FrontDoor(_))
        ));
        assert_eq!(INTAKE_CONTRACT, "intake-v2");
    }
}
