//! The approval trust sealed in the write log: each admitted policy version, each verified
//! signature, each engage of the kill switch and each signed clear. The state is rebuilt from
//! these records alone, and every record is checked again as it is read back, so a standby that
//! takes over the log believes exactly what the first box believed and nothing more.
use super::digest::{self, Purpose, challenge};
use super::ownership::{
    CommissionResult, Commissioning, Hold, Ownership, UnfencedWrite, hold_digest,
};
use super::policy::{Admission, ApprovalPolicy, Head, SignedPolicy, admit};
use kyubi_adapter_contract::adapter_write::{Assertion, KeySignature};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use std::collections::{BTreeMap, BTreeSet};

/// The record kind's name in the log (a named kind: it needs no row in the kinds table).
pub const KIND: &str = "ApprovalTrust";

/// One sealed trust event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum TrustEvent {
    /// A policy version admitted.
    Policy {
        /// The version and its signatures.
        signed: SignedPolicy,
        /// How it was admitted.
        admission: Admission,
        /// Gateway time, UTC ms.
        at_ms: i64,
    },
    /// A person's verified signature on a command.
    Signed {
        /// The command id.
        command: String,
        /// The point's alias.
        target: String,
        /// `request`, `approve` or `refuse`.
        purpose: String,
        /// The request's digest, hex.
        subject: String,
        /// The signature as carried.
        assertion: Assertion,
        /// Who signed.
        person: String,
        /// Whether it was the weaker tier (the front door's countersignature).
        weaker: bool,
        /// Whether the key keeps a counter (false: "no counter").
        counter: bool,
        /// Gateway time, UTC ms.
        at_ms: i64,
    },
    /// The kill switch engaged (no signature needed).
    KillEngaged {
        /// Who or what engaged it.
        by: String,
        /// How: the file, the screen, the first start.
        source: String,
        /// Gateway time, UTC ms.
        at_ms: i64,
    },
    /// An admin's signature clearing the engage sealed as `engaged`.
    KillClearSigned {
        /// The digest of the engage record it clears, hex.
        engaged: String,
        /// The signature.
        signature: KeySignature,
        /// Who signed.
        person: String,
        /// Gateway time, UTC ms.
        at_ms: i64,
    },
    /// An admin acknowledged the last recovery.
    RecoveryAcknowledged {
        /// The signature over the policy digest.
        signature: KeySignature,
        /// Who signed.
        person: String,
        /// Gateway time, UTC ms.
        at_ms: i64,
    },
    /// This box starts writing under a lease generation: sealed before its first request under
    /// it, so no restart, take-over or restored log takes the same generation again.
    Tenure {
        /// The lease generation (the witness's counter).
        generation: u64,
        /// The box, as the witness names it.
        holder: String,
        /// Gateway time, UTC ms.
        at_ms: i64,
    },
    /// Another writer moved a point Kyubi writes: its writes are refused until it is released.
    Held {
        /// The point.
        target: String,
        /// The value Kyubi last wrote or was writing (raw), when it had one.
        kyubi: Option<i64>,
        /// The value the other writer left (raw).
        other: i64,
        /// When that value was read, UTC ms.
        seen_at_ms: i64,
        /// Where it was read (the reading's place in the source log).
        source: String,
        /// The other box's hold this one copies (its digest, hex), when a box that takes over
        /// carries a hold from the other box's write log.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        copied: Option<String>,
        /// Gateway time, UTC ms.
        at_ms: i64,
    },
    /// A person's signature releasing the hold sealed as `hold` (an ownership record).
    ReleaseSigned {
        /// The point.
        target: String,
        /// The digest of the hold record it releases, hex.
        hold: String,
        /// The signature over the release digest.
        signature: KeySignature,
        /// Who signed.
        person: String,
        /// Gateway time, UTC ms.
        at_ms: i64,
    },
    /// A write to a point that cannot prove itself at the controller is about to leave.
    Unfenced {
        /// The command.
        command: String,
        /// The point.
        target: String,
        /// The generation it goes under.
        generation: u64,
        /// How long an older box's write could still land, ms.
        window_ms: u64,
        /// Gateway time, UTC ms.
        at_ms: i64,
    },
    /// The lease holder, confirmed with the witness, re-seeds a controller that restarted; the
    /// record's log position is the sequence it carries.
    Reseeded {
        /// The point.
        target: String,
        /// The holder's generation.
        generation: u64,
        /// Gateway time, UTC ms.
        at_ms: i64,
    },
    /// An approver of the point's class signed its commissioning (write-ownership.md, 11): one
    /// deliberately stale write the controller must refuse. Sealed as it comes in, in order with
    /// every other signature of the same key.
    CommissionSigned {
        /// The point.
        target: String,
        /// The signature over the commissioning digest.
        signature: KeySignature,
        /// Who signed.
        person: String,
        /// Gateway time, UTC ms.
        at_ms: i64,
    },
    /// The point's worker starts the signed commissioning: sealed right before its first write,
    /// whose sequence is this record's log position.
    CommissionStarted {
        /// The point.
        target: String,
        /// Gateway time, UTC ms.
        at_ms: i64,
    },
    /// What the commissioning showed: the controller refused the stale write (proven), took it
    /// (not proven), or it could not be done.
    Commissioned {
        /// The point.
        target: String,
        /// What it showed.
        result: CommissionResult,
        /// What happened, in plain words.
        words: String,
        /// The other box's commissioning this one copies (its digest, hex), when a box that takes
        /// over carries it from the other box's write log.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        copied: Option<String>,
        /// Gateway time, UTC ms.
        at_ms: i64,
    },
}

/// The sealed form of a [`TrustEvent`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrustRecord(pub TrustEvent);

impl kyubi_core::RecordKind for TrustRecord {
    const NAMES: &'static [&'static str] = &["ApprovalTrust"];
    fn encode_body(&self, enc: &mut kyubi_core::Encoder) {
        enc.bytes(&serde_json::to_vec(&self.0).unwrap_or_default());
    }
    fn decode_body(
        _: &str,
        _: u32,
        dec: &mut kyubi_core::Decoder<'_>,
    ) -> Result<Self, kyubi_core::DecodeError> {
        serde_json::from_slice(dec.bytes()?).map(Self).map_err(|_| {
            kyubi_core::DecodeError::InvalidValue(kyubi_core::ValueError::RefusedByOwner {
                kind: KIND.into(),
                reason: "an unreadable approval trust record".into(),
            })
        })
    }
}

/// The owners of this module's record kind, for a reader built by the composition root.
pub fn owners() -> Vec<Box<dyn kyubi_core::KindOwner>> {
    vec![kyubi_core::kinds::owner::<TrustRecord>()]
}

/// One verified signature on a command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Signer {
    /// Who.
    pub person: String,
    /// For what.
    pub purpose: Purpose,
    /// The credential, or empty for the front door's countersignature.
    pub credential: String,
    /// The weaker tier.
    pub weaker: bool,
    /// The policy in force when it was sealed.
    pub policy: [u8; 32],
}

/// The trust in force, rebuilt from the sealed records.
#[derive(Debug)]
pub struct TrustState {
    head: Option<Head>,
    counters: BTreeMap<String, u32>,
    last_recovery_ms: Option<i64>,
    first_use_ms: Option<i64>,
    /// The latest gateway time any sealed record carries: the log's own clock, which a
    /// gateway clock set back cannot rewind.
    log_clock: i64,
    root_fingerprints: Vec<String>,
    recovery_open: bool,
    /// The fingerprint of the key the open recovery enrolled.
    recovered: Option<String>,
    any_kill: bool,
    engaged: Option<[u8; 32]>,
    clearers: BTreeSet<String>,
    signed: BTreeMap<String, Vec<Signer>>,
    /// At most this many commands carry signatures (the gateway's ledger capacity).
    signed_limit: std::num::NonZeroUsize,
    quarantined: usize,
    last_quarantine: Option<String>,
    /// A policy record (or an unreadable one) failed replay: nothing it decided can be known,
    /// so writes stay blocked; the reason.
    broken: Option<String>,
    /// Tenures, holds, releases, unfenced writes and re-seeds (write-ownership.md).
    ownership: Ownership,
}

struct Verified {
    signer: Signer,
    keeps: bool,
    moved: Option<(String, u32)>,
}

/// What a checked event changes.
enum Effect {
    Policy {
        head: Box<Head>,
        counters: Vec<(String, u32)>,
        recovery: bool,
        first_use: Option<Vec<String>>,
        recovered: Option<String>,
    },
    Signed {
        command: String,
        signer: Signer,
        counter: Option<(String, u32)>,
    },
    Engaged,
    Cleared {
        person: String,
        counter: (String, u32),
    },
    Acknowledged {
        counter: (String, u32),
    },
    Tenure(u64),
    Held,
    Released {
        target: String,
        person: String,
        needed: usize,
        counter: (String, u32),
    },
    Unfenced,
    Reseeded {
        target: String,
        generation: u64,
    },
    CommissionSigned {
        target: String,
        person: String,
        counter: (String, u32),
    },
    CommissionStarted,
    Commissioned {
        copied: Option<[u8; 32]>,
    },
}

/// The digest of an engage record at its log position: what a clear signs. Two engages with the
/// same words at the same millisecond are still two records.
pub fn engaged_digest(event: &TrustEvent, position: u64) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(b"kyubi-kill-engaged-v2\0");
    hasher.update(position.to_be_bytes());
    hasher.update(serde_json::to_vec(event).unwrap_or_default());
    hasher.finalize().into()
}

fn at_ms(event: &TrustEvent) -> i64 {
    match event {
        TrustEvent::Policy { at_ms, .. }
        | TrustEvent::Signed { at_ms, .. }
        | TrustEvent::KillEngaged { at_ms, .. }
        | TrustEvent::KillClearSigned { at_ms, .. }
        | TrustEvent::RecoveryAcknowledged { at_ms, .. }
        | TrustEvent::Tenure { at_ms, .. }
        | TrustEvent::Held { at_ms, .. }
        | TrustEvent::ReleaseSigned { at_ms, .. }
        | TrustEvent::Unfenced { at_ms, .. }
        | TrustEvent::Reseeded { at_ms, .. }
        | TrustEvent::CommissionSigned { at_ms, .. }
        | TrustEvent::CommissionStarted { at_ms, .. }
        | TrustEvent::Commissioned { at_ms, .. } => *at_ms,
    }
}

fn hex32(text: &str) -> Result<[u8; 32], String> {
    kyubi_fs::hex::decode(text)
        .and_then(|b| <[u8; 32]>::try_from(b).ok())
        .ok_or_else(|| "not a 32-byte digest".to_owned())
}

impl TrustState {
    /// An empty trust; at most `signed_limit` commands carry signatures at once (the gateway's
    /// ledger capacity, from the settings).
    pub fn new(signed_limit: std::num::NonZeroUsize) -> Self {
        Self {
            head: None,
            counters: BTreeMap::new(),
            last_recovery_ms: None,
            first_use_ms: None,
            log_clock: 0,
            root_fingerprints: Vec::new(),
            recovery_open: false,
            recovered: None,
            any_kill: false,
            engaged: None,
            clearers: BTreeSet::new(),
            signed: BTreeMap::new(),
            signed_limit,
            ownership: Ownership::default(),
            quarantined: 0,
            last_quarantine: None,
            broken: None,
        }
    }
    /// At most this many commands carry signatures at once.
    pub fn signed_limit(&self) -> std::num::NonZeroUsize {
        self.signed_limit
    }
    /// Commands that carry signatures now.
    pub fn signed_commands(&self) -> usize {
        self.signed.len()
    }
    /// The policy in force, when one is sealed.
    pub fn policy(&self) -> Option<&ApprovalPolicy> {
        self.head.as_ref().map(|h| &h.policy)
    }
    /// The digest of the policy in force.
    pub fn policy_digest(&self) -> Option<[u8; 32]> {
        self.head.as_ref().map(|h| h.digest)
    }
    /// The sealed head.
    pub fn head(&self) -> Option<&Head> {
        self.head.as_ref()
    }
    /// The counters each key reported last.
    pub fn counters(&self) -> &BTreeMap<String, u32> {
        &self.counters
    }
    /// When the last recovery was sealed.
    pub fn last_recovery_ms(&self) -> Option<i64> {
        self.last_recovery_ms
    }
    /// What the next recovery's interval counts from: the last recovery, else the first policy
    /// (so the first recovery waits too).
    pub fn recovery_floor(&self) -> Option<i64> {
        self.last_recovery_ms.max(self.first_use_ms)
    }
    /// Whether `signed` is admitted as the next policy version at `now_ms` against this trust
    /// (its head, its key counters, and the recovery interval from [`Self::recovery_floor`]):
    /// the one check the gateway seals by and the front door hands over by.
    ///
    /// # Errors
    /// The reason; nothing is admitted.
    pub fn admit_next(
        &self,
        signed: &SignedPolicy,
        now_ms: i64,
    ) -> Result<super::policy::Admitted, super::policy::PolicyError> {
        admit(
            self.head.as_ref(),
            signed,
            &self.counters,
            self.recovery_floor(),
            now_ms,
        )
    }
    /// The latest gateway time a sealed record carries.
    pub fn log_clock(&self) -> i64 {
        self.log_clock
    }
    /// The admin key fingerprints the first policy was trusted with.
    pub fn root_fingerprints(&self) -> &[String] {
        &self.root_fingerprints
    }
    /// Whether a recovery waits to be acknowledged (shown on every screen until then).
    pub fn recovery_open(&self) -> bool {
        self.recovery_open
    }
    /// The fingerprint of the key the open recovery enrolled: what an acknowledgement confirms.
    pub fn recovered_fingerprint(&self) -> Option<&str> {
        self.recovered.as_deref()
    }
    /// Whether no write may go: the kill switch, an open recovery, or a policy record that
    /// failed replay.
    pub fn writes_blocked(&self) -> bool {
        self.kill_engaged() || self.recovery_open || self.broken.is_some()
    }
    /// Records that failed replay and were set aside, and the last reason.
    pub fn quarantined(&self) -> (usize, Option<&str>) {
        (self.quarantined, self.last_quarantine.as_deref())
    }
    /// Why the trust is broken (a policy record failed replay), when it is.
    pub fn broken(&self) -> Option<&str> {
        self.broken.as_deref()
    }
    /// Set aside a sealed record that does not hold (`None`: unreadable), with its reason. A
    /// signature, clear or acknowledgement simply does not count; a policy record, or one that
    /// cannot be read, leaves nothing known about the policy, so writes stay blocked.
    pub fn quarantine(&mut self, position: u64, event: Option<&TrustEvent>, reason: &str) {
        let reason = format!("record {position}: {reason}");
        if matches!(event, None | Some(TrustEvent::Policy { .. })) {
            self.broken = Some(reason.clone());
        }
        if let Some(event) = event {
            self.log_clock = self.log_clock.max(at_ms(event));
        }
        self.quarantined += 1;
        self.last_quarantine = Some(reason);
    }
    /// Whether the kill switch is engaged: before any record, it is.
    pub fn kill_engaged(&self) -> bool {
        !self.any_kill || self.engaged.is_some()
    }
    /// The engage record a clear must name.
    pub fn engaged(&self) -> Option<[u8; 32]> {
        self.engaged
    }
    /// Admins who signed to clear the current engage.
    pub fn clearers(&self) -> usize {
        self.clearers.len()
    }
    /// The verified signatures on a command.
    pub fn signers(&self, command: &str) -> &[Signer] {
        self.signed.get(command).map_or(&[], Vec::as_slice)
    }
    /// Who owns which point, as the sealed records say.
    pub fn ownership(&self) -> &Ownership {
        &self.ownership
    }

    /// Check a signature on a command and say who made it: the key must be in the policy in
    /// force (or the countersignature the front door's, where the class allows it), the person
    /// must hold the role for the purpose and the target's class, and must not have signed this
    /// command for this purpose before.
    fn verify_signed(
        &self,
        command: &str,
        target: &str,
        purpose: Purpose,
        subject: &[u8; 32],
        assertion: &Assertion,
    ) -> Result<Verified, String> {
        let head = self.head.as_ref().ok_or("no approval policy is sealed")?;
        let policy = &head.policy;
        if !matches!(
            purpose,
            Purpose::Request | Purpose::Approve | Purpose::Refuse
        ) {
            return Err("a command is signed only to request, approve or refuse".into());
        }
        let (signer, credential, is_weaker, keeps, moved) = match assertion {
            Assertion::Key(signature) => {
                let (who, checked) = policy
                    .check(signature, purpose, subject, &self.counters)
                    .map_err(|e| e.to_string())?;
                (
                    who,
                    signature.credential.clone(),
                    false,
                    checked.counter,
                    Some((signature.credential.clone(), checked.count)),
                )
            }
            Assertion::FrontDoor(countersigned) => {
                let key = policy
                    .front_door
                    .as_ref()
                    .ok_or("the policy names no front door key")?;
                let public =
                    kyubi_fs::hex::decode(&key.public).ok_or("unreadable front door key")?;
                if countersigned.signature.len() > policy.limits.signature_bytes.saturating_mul(2)
                    || countersigned.person.len() > policy.limits.text_bytes
                {
                    return Err("the countersignature is longer than the policy allows".into());
                }
                let signature = kyubi_fs::hex::decode(&countersigned.signature)
                    .ok_or("unreadable countersignature")?;
                ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, public)
                    .verify(&challenge(purpose, subject), &signature)
                    .map_err(|_| "the countersignature is not the front door's")?;
                let who = policy
                    .person(&countersigned.person)
                    .ok_or("the countersigned person is not in the policy")?;
                (who, String::new(), true, false, None)
            }
        };
        match purpose {
            Purpose::Request => {
                if is_weaker || !signer.requests {
                    return Err(format!("{} may not ask for writes", signer.name));
                }
            }
            _ => {
                let class = policy
                    .class_of(target)
                    .ok_or_else(|| format!("{target} is in no class of the policy"))?;
                if !signer.approves.contains(&class.name) {
                    return Err(format!(
                        "{} may not approve {} ({})",
                        signer.name, target, class.name
                    ));
                }
                if is_weaker && !class.weaker_tier {
                    return Err(format!(
                        "class {} takes only a security key's signature",
                        class.name
                    ));
                }
            }
        }
        // Once per person, purpose and policy: a signature under an earlier policy no longer
        // counts, so its signer may sign again under this one.
        let earlier = self.signers(command);
        if earlier
            .iter()
            .any(|s| s.person == signer.name && s.purpose == purpose && s.policy == head.digest)
        {
            return Err(format!("{} already signed this", signer.name));
        }
        // The front door is one signer: its countersignature counts once per command, never as
        // two people.
        if is_weaker
            && earlier
                .iter()
                .any(|s| s.weaker && s.purpose == purpose && s.policy == head.digest)
        {
            return Err("the front door's countersignature already counts for this command".into());
        }
        Ok(Verified {
            signer: Signer {
                person: signer.name.clone(),
                purpose,
                credential,
                weaker: is_weaker,
                policy: head.digest,
            },
            keeps,
            moved,
        })
    }

    /// The sealed event for a signature on a command, when it holds (see [`TrustEvent::Signed`]).
    ///
    /// # Errors
    /// The reason in words: nothing is to be sealed.
    pub fn signed(
        &self,
        command: &str,
        target: &str,
        purpose: Purpose,
        subject: &[u8; 32],
        assertion: Assertion,
        at_ms: i64,
    ) -> Result<TrustEvent, String> {
        let verified = self.verify_signed(command, target, purpose, subject, &assertion)?;
        Ok(TrustEvent::Signed {
            command: command.to_owned(),
            target: target.to_owned(),
            purpose: purpose.name().to_owned(),
            subject: kyubi_fs::hex::encode(subject),
            assertion,
            person: verified.signer.person,
            weaker: verified.signer.weaker,
            counter: verified.keeps,
            at_ms,
        })
    }

    /// Whether any kill-switch record is sealed (none: engaged, and the first start seals one).
    pub fn kill_recorded(&self) -> bool {
        self.any_kill
    }

    fn check(&self, event: &TrustEvent, live: &dyn Fn(&str) -> bool) -> Result<Effect, String> {
        match event {
            TrustEvent::Policy {
                signed,
                admission,
                at_ms,
            } => {
                if let Some(broken) = &self.broken {
                    return Err(format!("the approval trust is broken: {broken}"));
                }
                if signed.recovery.is_some() && *at_ms < self.log_clock {
                    return Err(
                        "the gateway clock is behind the log; a recovery waits until it is not"
                            .into(),
                    );
                }
                let admitted = self.admit_next(signed, *at_ms).map_err(|e| e.to_string())?;
                if admitted.admission != *admission {
                    return Err("the sealed admission does not match the policy".into());
                }
                let recovered = match admission {
                    Admission::Recovery { .. } => signed
                        .policy
                        .people
                        .iter()
                        .filter(|p| p.admin)
                        .flat_map(|p| &p.keys)
                        .next()
                        .and_then(|k| k.public.fingerprint().ok()),
                    _ => None,
                };
                Ok(Effect::Policy {
                    first_use: match admission {
                        Admission::FirstUse { fingerprints } => Some(fingerprints.clone()),
                        _ => None,
                    },
                    recovered,
                    recovery: matches!(admission, Admission::Recovery { .. }),
                    head: Box::new(Head {
                        policy: signed.policy.clone(),
                        digest: admitted.digest,
                    }),
                    counters: admitted.counters,
                })
            }
            TrustEvent::Signed {
                command,
                target,
                purpose,
                subject,
                assertion,
                person,
                weaker,
                counter,
                ..
            } => {
                let purpose = Purpose::of_action(purpose)
                    .ok_or("a command is signed only to request, approve or refuse")?;
                let verified =
                    self.verify_signed(command, target, purpose, &hex32(subject)?, assertion)?;
                if verified.signer.person != *person
                    || verified.signer.weaker != *weaker
                    || verified.keeps != *counter
                {
                    return Err("the sealed signer does not match the signature".into());
                }
                // Bounded: a new command is refused while as many commands still open (`live`)
                // carry signatures as the ledger keeps; the others are dropped when it is applied.
                if !self.signed.contains_key(command)
                    && self.signed.len() >= self.signed_limit.get()
                    && self.signed.keys().filter(|c| live(c)).count() >= self.signed_limit.get()
                {
                    return Err("as many open commands carry signatures as the ledger keeps".into());
                }
                Ok(Effect::Signed {
                    command: command.clone(),
                    signer: verified.signer,
                    counter: verified.moved,
                })
            }
            TrustEvent::KillEngaged { .. } => Ok(Effect::Engaged),
            TrustEvent::KillClearSigned {
                engaged,
                signature,
                person,
                ..
            } => {
                if let Some(broken) = &self.broken {
                    return Err(format!("the approval trust is broken: {broken}"));
                }
                let head = self.head.as_ref().ok_or("no approval policy is sealed")?;
                let engaged = hex32(engaged)?;
                if self.engaged != Some(engaged) {
                    return Err(
                        "this clear names an engage that is not the one in force (a newer engage needs a new clear)"
                            .into(),
                    );
                }
                let (who, checked) = head
                    .policy
                    .check(
                        signature,
                        Purpose::ClearKill,
                        &digest::clear_kill(&engaged, &head.digest),
                        &self.counters,
                    )
                    .map_err(|e| e.to_string())?;
                if !who.admin || who.name != *person {
                    return Err(format!("{} is not an admin", who.name));
                }
                if self.clearers.contains(&who.name) {
                    return Err(format!("{} already signed this clear", who.name));
                }
                Ok(Effect::Cleared {
                    person: who.name.clone(),
                    counter: (signature.credential.clone(), checked.count),
                })
            }
            TrustEvent::RecoveryAcknowledged {
                signature, person, ..
            } => {
                let head = self.head.as_ref().ok_or("no approval policy is sealed")?;
                if !self.recovery_open {
                    return Err("no recovery waits to be acknowledged".into());
                }
                // The admin confirms the key the recovery enrolled, by its fingerprint as the
                // enrolment screen shows it: the digest names both.
                let fingerprint = self
                    .recovered
                    .as_deref()
                    .ok_or("the recovered key has no fingerprint")?;
                let (who, checked) = head
                    .policy
                    .check(
                        signature,
                        Purpose::AcknowledgeRecovery,
                        &digest::acknowledge_recovery(&head.digest, fingerprint),
                        &self.counters,
                    )
                    .map_err(|e| e.to_string())?;
                if !who.admin || who.name != *person {
                    return Err(format!("{} is not an admin", who.name));
                }
                Ok(Effect::Acknowledged {
                    counter: (signature.credential.clone(), checked.count),
                })
            }
            TrustEvent::Tenure {
                generation, holder, ..
            } => {
                self.ownership.check_tenure(*generation, holder)?;
                Ok(Effect::Tenure(*generation))
            }
            TrustEvent::Held { target, source, .. } => {
                let head = self.head.as_ref().ok_or("no approval policy is sealed")?;
                self.ownership.check_hold(&head.policy, target, source)?;
                Ok(Effect::Held)
            }
            TrustEvent::ReleaseSigned {
                target,
                hold,
                signature,
                person,
                ..
            } => {
                if let Some(broken) = &self.broken {
                    return Err(format!("the approval trust is broken: {broken}"));
                }
                let head = self.head.as_ref().ok_or("no approval policy is sealed")?;
                let hold = hex32(hold)?;
                self.ownership.check_release(target, &hold, person)?;
                let class = head
                    .policy
                    .class_of(target)
                    .ok_or_else(|| format!("{target} is in no class of the policy"))?;
                let (who, checked) = head
                    .policy
                    .check(
                        signature,
                        Purpose::Release,
                        &digest::release(&hold, &head.digest),
                        &self.counters,
                    )
                    .map_err(|e| e.to_string())?;
                if who.name != *person || !who.approves.contains(&class.name) {
                    return Err(format!(
                        "{} may not release {target} ({})",
                        who.name, class.name
                    ));
                }
                Ok(Effect::Released {
                    target: target.clone(),
                    person: who.name.clone(),
                    needed: usize::try_from(class.approvers).unwrap_or(usize::MAX),
                    counter: (signature.credential.clone(), checked.count),
                })
            }
            TrustEvent::Unfenced {
                command, target, ..
            } => {
                let head = self.head.as_ref().ok_or("no approval policy is sealed")?;
                self.ownership.check_named(&head.policy, target, command)?;
                Ok(Effect::Unfenced)
            }
            TrustEvent::Reseeded {
                target, generation, ..
            } => {
                let head = self.head.as_ref().ok_or("no approval policy is sealed")?;
                self.ownership.check_named(&head.policy, target, "")?;
                self.ownership.check_reseed(*generation)?;
                Ok(Effect::Reseeded {
                    target: target.clone(),
                    generation: *generation,
                })
            }
            TrustEvent::CommissionSigned {
                target,
                signature,
                person,
                ..
            } => {
                if let Some(broken) = &self.broken {
                    return Err(format!("the approval trust is broken: {broken}"));
                }
                let head = self.head.as_ref().ok_or("no approval policy is sealed")?;
                self.ownership.check_named(&head.policy, target, "")?;
                let class = head
                    .policy
                    .class_of(target)
                    .ok_or_else(|| format!("{target} is in no class of the policy"))?;
                let (who, checked) = head
                    .policy
                    .check(
                        signature,
                        Purpose::Commission,
                        &digest::commission(
                            target,
                            self.ownership.commission_round(target),
                            &head.digest,
                        ),
                        &self.counters,
                    )
                    .map_err(|e| e.to_string())?;
                if who.name != *person || !who.approves.contains(&class.name) {
                    return Err(format!(
                        "{} may not commission {target} ({})",
                        who.name, class.name
                    ));
                }
                Ok(Effect::CommissionSigned {
                    target: target.clone(),
                    person: who.name.clone(),
                    counter: (signature.credential.clone(), checked.count),
                })
            }
            TrustEvent::CommissionStarted { target, .. } => {
                self.ownership.check_commissioned(target, None)?;
                Ok(Effect::CommissionStarted)
            }
            TrustEvent::Commissioned {
                target,
                words,
                copied,
                ..
            } => {
                let head = self.head.as_ref().ok_or("no approval policy is sealed")?;
                self.ownership.check_named(&head.policy, target, words)?;
                let copied = copied.as_deref().map(hex32).transpose()?;
                self.ownership.check_commissioned(target, copied.as_ref())?;
                Ok(Effect::Commissioned { copied })
            }
        }
    }

    /// Whether `event` would be sealed now; the reason when not. Every command counts as open
    /// (see [`Self::admits_with`]).
    ///
    /// # Errors
    /// The reason in words.
    pub fn admits(&self, event: &TrustEvent) -> Result<(), String> {
        self.admits_with(event, &|_| true)
    }

    /// As [`Self::admits`], where `live` says which commands are still open (waiting for a
    /// decision or for their send); the signatures of the others no longer count.
    ///
    /// # Errors
    /// The reason in words.
    pub fn admits_with(
        &self,
        event: &TrustEvent,
        live: &dyn Fn(&str) -> bool,
    ) -> Result<(), String> {
        self.check(event, live).map(|_| ())
    }

    /// Apply a sealed (or replayed) event at its log `position`, checked again. Every command
    /// counts as open (see [`Self::apply_with`]).
    ///
    /// # Errors
    /// The event does not hold against the state; nothing changed (the caller quarantines it,
    /// see [`Self::quarantine`]).
    pub fn apply(&mut self, event: &TrustEvent, position: u64) -> Result<(), String> {
        self.apply_with(event, position, &|_| true)
    }

    /// As [`Self::apply`], where `live` says which commands are still open: when a new command's
    /// signature finds the bound reached, the signatures of commands no longer open are dropped.
    ///
    /// # Errors
    /// As [`Self::apply`].
    pub fn apply_with(
        &mut self,
        event: &TrustEvent,
        position: u64,
        live: &dyn Fn(&str) -> bool,
    ) -> Result<(), String> {
        let effect = self.check(event, live)?;
        let at = at_ms(event);
        self.log_clock = self.log_clock.max(at);
        match effect {
            Effect::Policy {
                head,
                counters,
                recovery,
                first_use,
                recovered,
            } => {
                self.counters.extend(counters);
                if recovery {
                    self.last_recovery_ms = Some(at);
                    self.recovery_open = true;
                    self.recovered = recovered;
                }
                if let Some(fingerprints) = first_use {
                    self.first_use_ms = Some(at);
                    self.root_fingerprints = fingerprints;
                }
                // Clear signatures were made under the old policy: they start again, and so do
                // releases waiting for signatures (a policy change withdraws them).
                self.clearers.clear();
                self.ownership
                    .policy_changed(self.head.as_ref().map(|h| &h.policy), &head.policy);
                self.head = Some(*head);
            }
            Effect::Signed {
                command,
                signer,
                counter,
            } => {
                self.counters.extend(counter);
                if !self.signed.contains_key(&command)
                    && self.signed.len() >= self.signed_limit.get()
                {
                    self.signed.retain(|c, _| live(c));
                }
                self.signed.entry(command).or_default().push(signer);
            }
            Effect::Engaged => {
                self.any_kill = true;
                self.engaged = Some(engaged_digest(event, position));
                self.clearers.clear();
            }
            Effect::Cleared { person, counter } => {
                self.counters.extend([counter]);
                self.clearers.insert(person);
                let needed = self.head.as_ref().map_or(usize::MAX, |h| {
                    usize::try_from(h.policy.kill_clear_approvals).unwrap_or(usize::MAX)
                });
                if self.clearers.len() >= needed {
                    self.engaged = None;
                    self.clearers.clear();
                }
            }
            Effect::Acknowledged { counter } => {
                self.counters.extend([counter]);
                self.recovery_open = false;
                self.recovered = None;
            }
            Effect::Tenure(generation) => {
                if let TrustEvent::Tenure { holder, .. } = event {
                    self.ownership.tenure(generation, holder);
                }
            }
            Effect::Held => {
                if let TrustEvent::Held {
                    target,
                    kyubi,
                    other,
                    seen_at_ms,
                    source,
                    copied,
                    at_ms,
                } = event
                {
                    if let Some(copied) = copied.as_deref().and_then(|c| hex32(c).ok()) {
                        self.ownership.copied(target, copied);
                    }
                    self.ownership.held(Hold {
                        target: target.clone(),
                        digest: hold_digest(
                            &serde_json::to_vec(event).unwrap_or_default(),
                            position,
                        ),
                        position,
                        kyubi: *kyubi,
                        other: *other,
                        seen_at_ms: *seen_at_ms,
                        source: source.clone(),
                        at_ms: *at_ms,
                        releasers: Vec::new(),
                    });
                }
            }
            Effect::Released {
                target,
                person,
                needed,
                counter,
            } => {
                self.counters.extend([counter]);
                self.ownership
                    .release_signed(&target, person, needed, position, at);
            }
            Effect::Unfenced => {
                if let TrustEvent::Unfenced {
                    command,
                    target,
                    generation,
                    window_ms,
                    at_ms,
                } = event
                {
                    self.ownership.unfenced_write(
                        target,
                        UnfencedWrite {
                            command: command.clone(),
                            generation: *generation,
                            window_ms: *window_ms,
                            at_ms: *at_ms,
                        },
                    );
                }
            }
            Effect::Reseeded { target, generation } => {
                self.ownership.reseed(&target, generation, position);
            }
            Effect::CommissionSigned {
                target,
                person,
                counter,
            } => {
                self.counters.extend([counter]);
                self.ownership.commission_signed(&target, person, position);
            }
            Effect::CommissionStarted => {}
            Effect::Commissioned { copied } => {
                if let TrustEvent::Commissioned {
                    target,
                    result,
                    words,
                    at_ms,
                    ..
                } = event
                {
                    self.ownership.commissioned(
                        target,
                        Commissioning {
                            result: *result,
                            words: words.clone(),
                            by: "the other box".into(),
                            position,
                            at_ms: *at_ms,
                            digest: hold_digest(
                                &serde_json::to_vec(event).unwrap_or_default(),
                                position,
                            ),
                        },
                        copied,
                    );
                }
            }
        }
        Ok(())
    }

    /// The digest a hold record would have at `position`: what a release of it signs.
    pub fn hold_digest_of(event: &TrustEvent, position: u64) -> [u8; 32] {
        hold_digest(&serde_json::to_vec(event).unwrap_or_default(), position)
    }
}
