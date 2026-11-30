//! Signed approvals as the screens see them: the signed approval policy the write gateway sealed
//! (people, their security keys, who may ask and approve which class of points), the kill
//! switch, the change waiting for admins' signatures, and what one security-key touch signs.
//! A screen never decides trust: the gateway checks every signature against the sealed policy.
use crate::Number;
use serde::{Deserialize, Serialize};

/// The signed approval policy in force and what waits around it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApprovalsView {
    /// The site's host name keys sign for (the browser must be opened by it); none before the
    /// site has one.
    pub site: Option<String>,
    /// Whether a signed policy is sealed; false until the first admin enrolled.
    pub enrolled: bool,
    /// The version in force (0 before the first).
    pub version: u64,
    /// The digest of the version in force, hex: what a key, policy or kill-switch change names.
    pub digest: Option<String>,
    pub people: Vec<ApprovalPerson>,
    /// The classes of points and how many approvers each needs.
    pub classes: Vec<ApprovalClass>,
    /// Whether the kill switch stops every write now.
    pub stopped: bool,
    /// Admins who signed the clear of the stop in force.
    pub clears_signed: u64,
    /// Admins whose signatures clear it.
    pub clears_needed: u64,
    /// A recovery reset the admins and waits for an admin's signed acknowledgement.
    pub recovery_open: bool,
    /// The fingerprint of the key the last recovery enrolled, while it waits.
    pub recovered_key: Option<String>,
    /// Whether the gateway refuses every write now (stopped, a recovery waiting, broken trust).
    pub writes_blocked: bool,
    /// Trust records the gateway set aside because they did not hold.
    pub set_aside: u64,
    /// Why the last one was set aside, as the gateway recorded it.
    pub last_set_aside: Option<String>,
    /// Why the approval trust is broken (a policy record that did not hold): nothing is approved
    /// until it is repaired.
    pub broken: Option<String>,
    /// The change waiting for admins' signatures.
    pub proposal: Option<ApprovalProposal>,
    /// Whether the person looking is an admin of the policy in force.
    pub you_admin: bool,
    /// Whether the screens hand signed commands to the gateway (its folder intake). Without it
    /// the gateway takes commands over a broker only, which can ask but never approve.
    pub inbox: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApprovalPerson {
    /// The name they sign in with.
    pub name: String,
    pub keys: Vec<ApprovalKey>,
    /// Signs policy changes and clears the kill switch.
    pub admin: bool,
    /// May ask for writes.
    pub requests: bool,
    /// The classes they may approve.
    pub approves: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApprovalKey {
    /// Its credential id (base64url): what the browser names it by.
    pub credential: String,
    /// Its public key's fingerprint, to compare by eye.
    pub fingerprint: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApprovalClass {
    pub name: String,
    pub points: Vec<String>,
    /// Distinct approvers a write needs.
    pub approvers: u64,
}

/// The next policy version, waiting for admins' signatures; never in force before the gateway
/// takes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApprovalProposal {
    pub version: u64,
    /// Its digest, hex: what the admins sign.
    pub digest: String,
    pub changes: Vec<PolicyChange>,
    /// Admins who signed it so far.
    pub signed_by: Vec<String>,
    /// Admins whose signatures it needs.
    pub needed: u64,
    /// The first version: its own admin signs it (trust on first use).
    pub first: bool,
    /// Signed by enough admins and handed to the gateway, which has not taken it yet.
    pub handed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "change", rename_all = "snake_case", deny_unknown_fields)]
pub enum PolicyChange {
    AddKey {
        person: String,
        fingerprint: String,
    },
    RemoveKey {
        person: String,
        fingerprint: String,
    },
    /// A person's roles set (a person added, or their roles changed).
    Roles {
        person: String,
        admin: bool,
        /// May ask for writes.
        requests: bool,
        /// The classes they may approve.
        approves: Vec<String>,
    },
    /// A person removed, with every key they held.
    RemovePerson {
        person: String,
    },
    /// A class of points set (added, or changed).
    Class {
        name: String,
        points: Vec<String>,
        /// Approvers each write needs.
        approvers: u64,
        /// Whether the front door's countersignature may approve.
        weaker_tier: bool,
    },
    RemoveClass {
        name: String,
    },
    /// Any other part of the policy set, as the policy names it, with its new value as JSON.
    Setting {
        /// The part's name in the policy.
        name: String,
        value: String,
    },
}

/// What one touch of a security key signs, with the facts the screen shows in plain words.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Signing {
    /// The WebAuthn challenge, base64url.
    pub challenge: String,
    /// The site's host name (the relying party id).
    pub site: String,
    /// The keys that may sign (credential ids); for a registration, the keys already held.
    pub keys: Vec<String>,
    /// For a registration: the person the new key is for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub register: Option<SigningPerson>,
    /// What is signed, in facts.
    pub what: Signed,
    /// The digest the challenge is made from, hex: shown beside the words so a person can
    /// compare it with the gateway's record.
    pub digest: String,
}

/// The person a new key is registered for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SigningPerson {
    /// The name they signed in with.
    pub name: String,
    /// The key's user handle, base64url.
    pub handle: String,
}

/// Bytes exactly as sealed, shown with what they are: text, its control and bidirectional
/// characters escaped (`\u{202e}`, a backslash as `\\`), or every byte in hex when they are
/// not text. The form is part of what is shown, so a person never reads bytes as words.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "form", content = "shown", rename_all = "snake_case")]
pub enum SealedBytes {
    /// UTF-8 text, escaped.
    Text(String),
    /// Every byte in hex.
    Hex(String),
}

/// What a signature is for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Signed {
    /// A write asked for, approved or refused: every fact the digest is made from.
    Write {
        /// `request`, `approve` or `refuse`.
        action: WriteAction,
        /// The command's id.
        id: String,
        point: String,
        /// The point's encoding (`i16be`, `f32be`, `json`...).
        encoding: String,
        /// The value, in the point's own value.
        value: Number,
        /// A business write's fields exactly as sealed, marked text or bytes; `None` for a
        /// device write.
        parameters: Option<SealedBytes>,
        unit: Option<String>,
        /// Who asked.
        by: String,
        /// When it was asked, UTC ms.
        issued_at_ms: i64,
        /// When the request stops being valid, UTC ms.
        expires_at_ms: i64,
        /// The gateway policy's digest the request names, hex.
        gateway_policy: String,
        /// The approval policy's digest in force, hex.
        approval_policy: String,
    },
    /// A new security key for the person signed in.
    Key { person: String },
    Policy {
        version: u64,
        changes: Vec<PolicyChange>,
    },
    /// Clearing the kill switch.
    ClearKill {},
    /// Acknowledging a recovery: the person confirms the key it enrolled.
    AcknowledgeRecovery { fingerprint: String },
    /// Releasing a point another writer moved: its writes are taken again.
    Release {
        point: String,
        /// Kyubi's value, when it had one.
        kyubi: Option<Number>,
        /// The other writer's value.
        other: Number,
        unit: Option<String>,
        /// When the other value was read, UTC ms.
        seen_at_ms: i64,
    },
    /// Commissioning a fenced point: the value it holds is written twice, once deliberately
    /// stale, which its controller must refuse.
    Commission { point: String },
}

/// A write action a person signs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WriteAction {
    Request,
    Approve,
    Refuse,
}

/// The browser's answer from the security key, each part base64url as the browser gave it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum KeyAnswer {
    /// `navigator.credentials.get`: a signature.
    Signed {
        credential: String,
        authenticator_data: String,
        client_data: String,
        signature: String,
    },
    /// `navigator.credentials.create`: a new key.
    Registered {
        /// The credential id.
        credential: String,
        attestation: String,
        client_data: String,
    },
}
