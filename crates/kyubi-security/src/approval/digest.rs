//! What a person signs: one digest per action, so a signature for one thing is never a signature
//! for another. The gateway computes each digest from what it sealed (never from what the browser
//! claims) and the screens compute the same from the same facts.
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
    /// An approver releases a point another writer moved (an ownership record).
    Release,
    /// An approver commissions a fenced point: one deliberately stale write it must refuse.
    Commission,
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
            Self::Release => "release",
            Self::Commission => "commission",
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
            Self::Release,
            Self::Commission,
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

/// The facts of one write request a person signs: what is written where, by whom, valid when,
/// under which gateway and approval policies.
#[derive(Debug, Clone, Copy)]
pub struct RequestFacts<'a> {
    /// The command id (the request's nonce: one id is one command).
    pub id: &'a str,
    /// The point's alias.
    pub target: &'a str,
    /// The point's encoding name (`i16be`, `f32be`, `json`...).
    pub encoding: &'a str,
    /// The value as sealed, in the encoding's raw form (0 for a business point).
    pub value: i64,
    /// A business point's fields as sealed (empty for a device point).
    pub parameters: &'a [u8],
    /// The point's unit, when it declares one (empty when not).
    pub unit: &'a str,
    /// Who asked.
    pub by: &'a str,
    /// When it was asked, UTC ms.
    pub issued_at_ms: i64,
    /// When it expires, UTC ms.
    pub expires_at_ms: i64,
    /// The gateway policy's digest the request names.
    pub gateway_policy: &'a [u8; 32],
    /// The signed approval policy's digest in force.
    pub approval_policy: &'a [u8; 32],
}

impl RequestFacts<'_> {
    /// The request's canonical digest: every part length-prefixed, in this order.
    pub fn digest(&self) -> [u8; 32] {
        let mut hasher = Sha256::new();
        hasher.update(b"kyubi-write-request-v1\0");
        for part in [
            self.id.as_bytes(),
            self.target.as_bytes(),
            self.encoding.as_bytes(),
            &self.value.to_be_bytes(),
            self.parameters,
            self.unit.as_bytes(),
            self.by.as_bytes(),
            &self.issued_at_ms.to_be_bytes(),
            &self.expires_at_ms.to_be_bytes(),
            self.gateway_policy,
            self.approval_policy,
        ] {
            hasher.update(u64::try_from(part.len()).unwrap_or(u64::MAX).to_be_bytes());
            hasher.update(part);
        }
        hasher.finalize().into()
    }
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

/// The digest of a commissioning: the point, its round (how many commissionings of it were
/// signed before) and the policy in force, so a signature to commission one point, once, under
/// one policy is never one for another, nor for the same one again (also from a key that keeps
/// no counter).
pub fn commission(target: &str, round: u64, approval_policy: &[u8; 32]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(b"kyubi-commission-v1\0");
    hasher.update(
        u64::try_from(target.len())
            .unwrap_or(u64::MAX)
            .to_be_bytes(),
    );
    hasher.update(target.as_bytes());
    hasher.update(round.to_be_bytes());
    hasher.update(approval_policy);
    hasher.finalize().into()
}

/// The digest of a release: the hold it releases (its sealed record at its log position) under
/// the policy in force, so a release signed for one hold or policy is never one for another.
pub fn release(hold: &[u8; 32], approval_policy: &[u8; 32]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(b"kyubi-release-hold-v1\0");
    hasher.update(hold);
    hasher.update(approval_policy);
    hasher.finalize().into()
}
