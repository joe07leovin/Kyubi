//! What a person signs: one digest per action, so a signature for one thing is never a signature
//! for another. The gateway computes each digest from what it sealed (never from what the browser
//! claims) and the screens compute the same from the same facts. A write request's own digest is
//! the command contract's (`kyubi_command_contract::request_digest`), beside the request.
use sha2::{Digest as _, Sha256};

/// What a signature is for; each purpose is its own domain.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    /// A person asks for a write.
    Request,
    /// An approver approves a sealed request.
    Approve,
    /// An approver refuses a sealed request.
    Refuse,
    /// Admins sign the next approval policy.
    Policy,
    /// The recovery key resets the admins.
    Recover,
    /// An admin clears the kill switch engaged by one sealed record.
    ClearKill,
    /// An admin acknowledges a recovery.
    AcknowledgeRecovery,
}

impl Purpose {
    /// The purpose's stable name in the digest and in sealed records.
    pub fn name(self) -> &'static str {
        match self {
            Self::Request => "request",
            Self::Approve => "approve",
            Self::Refuse => "refuse",
            Self::Policy => "policy",
            Self::Recover => "recover",
            Self::ClearKill => "clear-kill",
            Self::AcknowledgeRecovery => "acknowledge-recovery",
        }
    }
    /// The purpose an inbox or delivery action names.
    pub fn of_action(action: &str) -> Option<Self> {
        [
            Self::Request,
            Self::Approve,
            Self::Refuse,
            Self::Policy,
            Self::Recover,
            Self::ClearKill,
            Self::AcknowledgeRecovery,
        ]
        .into_iter()
        .find(|p| p.name() == action)
    }
}

/// The challenge a key signs for `purpose` over `subject` (WebAuthn's challenge, 32 bytes).
pub fn challenge(purpose: Purpose, subject: &[u8; 32]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(b"kyubi-approval-v1\0");
    hasher.update(purpose.name().as_bytes());
    hasher.update([0]);
    hasher.update(subject);
    hasher.finalize().into()
}

/// The digest of a recovery's acknowledgement: the recovered policy and the fingerprint of the
/// key the recovery enrolled, as the enrolment screen shows it, so the person confirms that key.
pub fn acknowledge_recovery(approval_policy: &[u8; 32], fingerprint: &str) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(b"kyubi-acknowledge-recovery-v1\0");
    hasher.update(approval_policy);
    hasher.update(fingerprint.as_bytes());
    hasher.finalize().into()
}

/// The digest of a kill-switch clear: the engaged record it clears under the policy in force.
pub fn clear_kill(engaged: &[u8; 32], approval_policy: &[u8; 32]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(b"kyubi-clear-kill-v1\0");
    hasher.update(engaged);
    hasher.update(approval_policy);
    hasher.finalize().into()
}
