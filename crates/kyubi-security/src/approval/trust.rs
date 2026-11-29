//! The approval trust sealed in the write log: each admitted policy version, each verified
//! signature, each engage of the kill switch and each signed clear. The state is rebuilt from
//! these records alone, and every record is checked again as it is read back, so a standby that
//! takes over the log believes exactly what the first box believed and nothing more.
use super::digest::{self, Purpose, challenge};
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
#[derive(Debug, Default)]
pub struct TrustState {
    head: Option<Head>,
    counters: BTreeMap<String, u32>,
    last_recovery_ms: Option<i64>,
    recovery_open: bool,
    any_kill: bool,
    engaged: Option<[u8; 32]>,
    clearers: BTreeSet<String>,
    signed: BTreeMap<String, Vec<Signer>>,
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
    },
    Signed {
        command: String,
        signer: Signer,
        counter: Option<(String, u32)>,
    },
    Engaged([u8; 32]),
    Cleared {
        person: String,
        counter: (String, u32),
    },
    Acknowledged {
        counter: (String, u32),
    },
}

/// The digest of an engage record: what a clear signs.
pub fn engaged_digest(event: &TrustEvent) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(b"kyubi-kill-engaged-v1\0");
    hasher.update(serde_json::to_vec(event).unwrap_or_default());
    hasher.finalize().into()
}

fn hex32(text: &str) -> Result<[u8; 32], String> {
    kyubi_fs::hex::decode(text)
        .and_then(|b| <[u8; 32]>::try_from(b).ok())
        .ok_or_else(|| "not a 32-byte digest".to_owned())
}

impl TrustState {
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
    /// Whether a recovery waits to be acknowledged (shown on every screen until then).
    pub fn recovery_open(&self) -> bool {
        self.recovery_open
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
        if self
            .signers(command)
            .iter()
            .any(|s| s.person == signer.name && s.purpose == purpose)
        {
            return Err(format!("{} already signed this", signer.name));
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

    fn check(&self, event: &TrustEvent) -> Result<Effect, String> {
        match event {
            TrustEvent::Policy {
                signed,
                admission,
                at_ms,
            } => {
                let admitted = admit(
                    self.head.as_ref(),
                    signed,
                    &self.counters,
                    self.last_recovery_ms,
                    *at_ms,
                )
                .map_err(|e| e.to_string())?;
                if admitted.admission != *admission {
                    return Err("the sealed admission does not match the policy".into());
                }
                Ok(Effect::Policy {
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
                Ok(Effect::Signed {
                    command: command.clone(),
                    signer: verified.signer,
                    counter: verified.moved,
                })
            }
            TrustEvent::KillEngaged { .. } => Ok(Effect::Engaged(engaged_digest(event))),
            TrustEvent::KillClearSigned {
                engaged,
                signature,
                person,
                ..
            } => {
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
                let (who, checked) = head
                    .policy
                    .check(
                        signature,
                        Purpose::AcknowledgeRecovery,
                        &head.digest,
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
        }
    }

    /// Whether `event` would be sealed now; the reason when not.
    ///
    /// # Errors
    /// The reason in words.
    pub fn admits(&self, event: &TrustEvent) -> Result<(), String> {
        self.check(event).map(|_| ())
    }

    /// Apply a sealed (or replayed) event, checked again.
    ///
    /// # Errors
    /// The event does not hold against the state: the log is not to be believed.
    pub fn apply(&mut self, event: &TrustEvent) -> Result<(), String> {
        match self.check(event)? {
            Effect::Policy {
                head,
                counters,
                recovery,
            } => {
                self.counters.extend(counters);
                if recovery {
                    if let TrustEvent::Policy { at_ms, .. } = event {
                        self.last_recovery_ms = Some(*at_ms);
                    }
                    self.recovery_open = true;
                }
                self.head = Some(*head);
            }
            Effect::Signed {
                command,
                signer,
                counter,
            } => {
                self.counters.extend(counter);
                self.signed.entry(command).or_default().push(signer);
            }
            Effect::Engaged(digest) => {
                self.any_kill = true;
                self.engaged = Some(digest);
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
            }
        }
        Ok(())
    }
}
