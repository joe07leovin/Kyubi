//! The signed approval policy: who holds which key, who may ask and approve for which class of
//! targets, how many distinct approvers each class needs, and the admins whose keys sign the
//! next version. Each version names the digest of the one before; a gateway takes only exactly
//! the next one after the version it sealed last, so an older file can never be put back.
use super::cose::PublicKey;
use super::digest::{Purpose, challenge};
use super::webauthn::{self, AssertionError, AssertionLimits, Checked, Site};
use kyubi_adapter_contract::adapter_write::KeySignature;
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use std::collections::{BTreeMap, BTreeSet};

/// One version of the approval policy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApprovalPolicy {
    /// 1 for the first; each next one is one more.
    pub version: u64,
    /// The previous version's digest, hex; all zeros for the first.
    pub previous: String,
    /// The site keys sign for.
    pub site: Site,
    /// The people, their keys and what each may do.
    pub people: Vec<Person>,
    /// Distinct admins whose signatures the next version needs (1 when not given).
    #[serde(default = "one")]
    pub quorum: u32,
    /// The classes of targets and the approvals each needs.
    pub classes: Vec<TargetClass>,
    /// Who writes each point, and the controller's own declared behaviours on it
    /// (docs/designs/write-ownership.md, section 8). A gateway refuses to start while one of its
    /// points names no owner here.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub owners: Vec<PointOwner>,
    /// Programs that may ask without a key (rules, command-line tools); they can never approve.
    #[serde(default)]
    pub unsigned_requesters: Vec<String>,
    /// Distinct admins whose signatures clear the kill switch.
    pub kill_clear_approvals: u32,
    /// The recovery key: resets the admins to one new key when every admin key is lost.
    pub recovery: Recovery,
    /// The front door's countersigning key, for classes that allow the weaker tier.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub front_door: Option<FrontDoorKey>,
    /// Bounds of a signature's parts.
    pub limits: AssertionLimits,
}

fn one() -> u32 {
    1
}

/// One person.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Person {
    /// The name they sign in with.
    pub name: String,
    /// Their security keys.
    pub keys: Vec<Key>,
    /// Signs policy versions and clears the kill switch.
    #[serde(default)]
    pub admin: bool,
    /// May ask for writes (with their key).
    #[serde(default)]
    pub requests: bool,
    /// The classes they may approve and refuse.
    #[serde(default)]
    pub approves: Vec<String>,
}

/// One registered key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Key {
    /// The credential id, base64url.
    pub credential: String,
    /// Its public key.
    pub public: PublicKey,
}

/// A class of targets.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TargetClass {
    /// Its name.
    pub name: String,
    /// The point aliases in it.
    pub targets: Vec<String>,
    /// Distinct approvers a write needs (two for the two-person rule).
    pub approvers: u32,
    /// Whether the front door's countersignature counts as an approval here (the weaker tier).
    #[serde(default)]
    pub weaker_tier: bool,
}

/// Who writes one point.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PointOwner {
    /// The point's alias.
    pub target: String,
    /// Who writes it.
    pub owner: Owner,
    /// The controller's own logic on the point: a value moving within these is expected, never
    /// another writer.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub behaviours: Vec<Behaviour>,
}

/// Who writes a point.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Owner {
    /// Only Kyubi writes it; another writer holds it.
    Kyubi,
    /// Another system writes it; Kyubi never does.
    OtherWriter,
    /// Kyubi writes only while a permissive signal is true.
    Handshake {
        /// The permissive's address on the point's device (a true/false value).
        permissive: String,
        /// The oldest reading of the permissive a write may go on, ms.
        age_ms: u32,
        /// What a permissive that drops during a write does.
        on_drop: OnDrop,
    },
}

/// What a permissive that drops while a write is on its way does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OnDrop {
    /// The write is abandoned and its connection closed (it may still have landed: uncertain).
    Cancel,
    /// The write goes on; the drop is written on its receipt.
    Record,
}

/// A behaviour of the controller's own on a point, with its bounds, in the point's own value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Behaviour {
    /// The controller holds the value inside these bounds.
    Clamp {
        /// The lowest value it keeps.
        minimum: Bound,
        /// The highest value it keeps.
        maximum: Bound,
    },
    /// The controller moves towards a new value at most this fast.
    Ramp {
        /// The largest change per second.
        per_second: Bound,
    },
    /// The set point follows the process value (bumpless transfer) within this distance.
    Tracking {
        /// How far from the process value it may be.
        within: Bound,
    },
}

/// A bound in a point's own value: a finite number, compared exactly.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Bound(pub f64);

impl PartialEq for Bound {
    fn eq(&self, other: &Self) -> bool {
        self.0.to_bits() == other.0.to_bits()
    }
}
impl Eq for Bound {}

impl Behaviour {
    fn validate(&self) -> Result<(), String> {
        let finite = |b: &Bound| b.0.is_finite();
        match self {
            Self::Clamp { minimum, maximum } if finite(minimum) && finite(maximum) => {
                if minimum.0 > maximum.0 {
                    return Err("a clamp's minimum is above its maximum".into());
                }
            }
            Self::Ramp { per_second } if finite(per_second) && per_second.0 > 0.0 => {}
            Self::Tracking { within } if finite(within) && within.0 >= 0.0 => {}
            _ => return Err("a behaviour's bounds are not finite, positive numbers".into()),
        }
        Ok(())
    }
}

/// The recovery key and how often it may be used.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Recovery {
    /// Its Ed25519 public key, hex.
    pub public: String,
    /// The salt its key is derived with, hex.
    pub salt: String,
    /// The derivation's rounds.
    pub rounds: u32,
    /// Shortest time between two recoveries, ms.
    pub min_interval_ms: u64,
}

/// The front door's countersigning key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FrontDoorKey {
    /// Ed25519 public key, hex.
    pub public: String,
}

/// A policy version with the signatures that make it valid.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignedPolicy {
    /// The version.
    pub policy: ApprovalPolicy,
    /// Admin key signatures over its digest.
    #[serde(default)]
    pub signatures: Vec<KeySignature>,
    /// A recovery instead of the admins' quorum.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recovery: Option<RecoverySignature>,
}

/// The recovery key's signature over a new version, with the reason given.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecoverySignature {
    /// Why the admins' keys could not sign.
    pub reason: String,
    /// Ed25519 signature, hex.
    pub signature: String,
}

/// How a version was admitted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Admission {
    /// The first version, trusted on first use: its own admins signed it; each key's
    /// fingerprint as the enrolment screen showed it.
    FirstUse {
        /// The admin keys' fingerprints.
        fingerprints: Vec<String>,
    },
    /// Signed by the quorum of the previous version's admins.
    Quorum,
    /// Signed by the recovery key.
    Recovery {
        /// The reason given.
        reason: String,
    },
}

/// Why a policy version was refused, in words.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PolicyError {
    /// The version itself is not valid.
    #[error("the approval policy is not valid: {0}")]
    Invalid(String),
    /// Not exactly the next version after the sealed one.
    #[error(
        "the approval policy is version {found} after {previous}, not the next one after the sealed version {sealed}: an older or skipped policy is never taken"
    )]
    OutOfSequence {
        /// The sealed head's version.
        sealed: u64,
        /// The file's version.
        found: u64,
        /// The previous digest the file names.
        previous: String,
    },
    /// Not enough valid admin signatures.
    #[error("the approval policy has {found} valid admin signatures of the {needed} needed")]
    Unsigned {
        /// Valid distinct admin signatures.
        found: usize,
        /// Needed.
        needed: u32,
    },
    /// A signature failed a check.
    #[error("a signature on the approval policy failed: {0}")]
    Signature(AssertionError),
    /// A recovery failed a check.
    #[error("the recovery was refused: {0}")]
    Recovery(String),
}

impl ApprovalPolicy {
    /// The canonical digest the admins sign.
    ///
    /// # Errors
    /// The policy does not encode (never for a policy read from JSON).
    pub fn digest(&self) -> Result<[u8; 32], PolicyError> {
        let bytes = serde_json::to_vec(self).map_err(|e| PolicyError::Invalid(e.to_string()))?;
        let mut hasher = Sha256::new();
        hasher.update(b"kyubi-approval-policy-v1\0");
        hasher.update(&bytes);
        Ok(hasher.finalize().into())
    }

    /// The person holding `credential`, and the key.
    pub fn key(&self, credential: &str) -> Option<(&Person, &Key)> {
        self.people.iter().find_map(|person| {
            person
                .keys
                .iter()
                .find(|k| k.credential == credential)
                .map(|key| (person, key))
        })
    }

    /// The class a point belongs to.
    pub fn class_of(&self, target: &str) -> Option<&TargetClass> {
        self.classes
            .iter()
            .find(|c| c.targets.iter().any(|t| t == target))
    }

    /// A person by name.
    pub fn person(&self, name: &str) -> Option<&Person> {
        self.people.iter().find(|p| p.name == name)
    }

    /// Who writes a point, when the policy says.
    pub fn owner_of(&self, target: &str) -> Option<&PointOwner> {
        self.owners.iter().find(|o| o.target == target)
    }

    /// Check the version on its own: names, keys, classes and counts.
    ///
    /// # Errors
    /// The first fault, in words.
    pub fn validate(&self) -> Result<(), PolicyError> {
        let bad = |reason: String| Err(PolicyError::Invalid(reason));
        let plain = |s: &str| {
            !s.is_empty()
                && s.len() <= self.limits.text_bytes
                && s.bytes().all(|b| b.is_ascii_graphic())
        };
        if self.version == 0 {
            return bad("the version starts at 1".into());
        }
        let previous = kyubi_fs::hex::decode(&self.previous).filter(|b| b.len() == 32);
        match (&previous, self.version) {
            (None, _) => return bad("the previous digest is not 32 bytes of hex".into()),
            (Some(p), 1) if p.iter().any(|b| *b != 0) => {
                return bad("the first version names no previous one (all zeros)".into());
            }
            _ => {}
        }
        self.site.validate().map_err(PolicyError::Invalid)?;
        let mut names = BTreeSet::new();
        let mut credentials = BTreeSet::new();
        for person in &self.people {
            if !plain(&person.name) || !names.insert(person.name.as_str()) {
                return bad(format!(
                    "person {:?} is unnamed or named twice",
                    person.name
                ));
            }
            for key in &person.keys {
                key.public
                    .bytes()
                    .map_err(|e| PolicyError::Invalid(e.into()))?;
                let id = webauthn::decode(&key.credential, self.limits.credential_id_bytes)
                    .map_err(|_| PolicyError::Invalid("a credential id is unreadable".into()))?;
                if id.is_empty() || !credentials.insert(key.credential.as_str()) {
                    return bad(format!("{} has an empty or repeated key", person.name));
                }
            }
        }
        let admins = self
            .people
            .iter()
            .filter(|p| p.admin && !p.keys.is_empty())
            .count();
        if self.quorum == 0 || usize::try_from(self.quorum).is_ok_and(|q| q > admins) {
            return bad(format!(
                "a quorum of {} needs that many admins with keys ({admins} here)",
                self.quorum
            ));
        }
        if self.kill_clear_approvals == 0
            || usize::try_from(self.kill_clear_approvals).is_ok_and(|q| q > admins)
        {
            return bad("clearing the kill switch needs 1 to the number of admins".into());
        }
        let mut classes = BTreeSet::new();
        let mut targets = BTreeSet::new();
        for class in &self.classes {
            if !plain(&class.name) || !classes.insert(class.name.as_str()) {
                return bad(format!("class {:?} is unnamed or named twice", class.name));
            }
            for target in &class.targets {
                if !targets.insert(target.as_str()) {
                    return bad(format!("target {target} is in two classes"));
                }
            }
            let able = self
                .people
                .iter()
                .filter(|p| !p.keys.is_empty() && p.approves.contains(&class.name))
                .count()
                + usize::from(class.weaker_tier && self.front_door.is_some());
            if class.approvers == 0 || usize::try_from(class.approvers).is_ok_and(|n| n > able) {
                return bad(format!(
                    "class {} needs {} approvers but {able} can approve",
                    class.name, class.approvers
                ));
            }
        }
        for person in &self.people {
            if let Some(class) = person
                .approves
                .iter()
                .find(|c| !classes.contains(c.as_str()))
            {
                return bad(format!("{} approves an unknown class {class}", person.name));
            }
        }
        let mut owned = BTreeSet::new();
        for point in &self.owners {
            if !plain(&point.target) || !owned.insert(point.target.as_str()) {
                return bad(format!(
                    "the owner of {:?} is unnamed or named twice",
                    point.target
                ));
            }
            if let Owner::Handshake {
                permissive, age_ms, ..
            } = &point.owner
                && (!plain(permissive) || *age_ms == 0)
            {
                return bad(format!(
                    "{}: a handshake needs the permissive's address and an age window above 0",
                    point.target
                ));
            }
            for behaviour in &point.behaviours {
                behaviour
                    .validate()
                    .map_err(|e| PolicyError::Invalid(format!("{}: {e}", point.target)))?;
            }
        }
        for requester in &self.unsigned_requesters {
            if !plain(requester) || names.contains(requester.as_str()) {
                return bad(format!(
                    "unsigned requester {requester:?} is not a program name"
                ));
            }
        }
        let public = |hex: &str| kyubi_fs::hex::decode(hex).is_some_and(|b| b.len() == 32);
        if !public(&self.recovery.public)
            || kyubi_fs::hex::decode(&self.recovery.salt).is_none_or(|s| s.is_empty())
            || self.recovery.rounds == 0
            || self.recovery.min_interval_ms == 0
        {
            return bad("the recovery key, salt, rounds or interval is not usable".into());
        }
        if self.front_door.as_ref().is_some_and(|f| !public(&f.public)) {
            return bad("the front door's key is not an Ed25519 key".into());
        }
        let l = &self.limits;
        if [
            l.credential_id_bytes,
            l.authenticator_data_bytes,
            l.client_data_bytes,
            l.signature_bytes,
            l.text_bytes,
        ]
        .contains(&0)
        {
            return bad("a signature limit is zero".into());
        }
        Ok(())
    }

    /// Check a key signature for `purpose` over `subject` by a key in this policy, against the
    /// counters seen so far; returns the person and the checked counter.
    ///
    /// # Errors
    /// An unknown key or a failed check.
    pub fn check(
        &self,
        signature: &KeySignature,
        purpose: Purpose,
        subject: &[u8; 32],
        counters: &BTreeMap<String, u32>,
    ) -> Result<(&Person, Checked), AssertionError> {
        let (person, key) = self
            .key(&signature.credential)
            .ok_or(AssertionError::UnknownKey)?;
        let seen = counters.get(&key.credential).copied().unwrap_or(0);
        let checked = webauthn::verify(
            signature,
            &key.public,
            seen,
            &self.site,
            &challenge(purpose, subject),
            &self.limits,
        )?;
        Ok((person, checked))
    }
}

/// The version in force, as sealed.
#[derive(Debug, Clone)]
pub struct Head {
    /// The policy.
    pub policy: ApprovalPolicy,
    /// Its digest.
    pub digest: [u8; 32],
}

/// The outcome of admitting a version: how, and the counters its signatures moved.
#[derive(Debug, Clone)]
pub struct Admitted {
    /// How it was admitted.
    pub admission: Admission,
    /// Its digest.
    pub digest: [u8; 32],
    /// Each signing key's counter now.
    pub counters: Vec<(String, u32)>,
}

/// Verify the recovery key's signature over `digest` (hex public key and signature).
fn recovery_signs(public: &str, digest: &[u8; 32], signature: &str) -> bool {
    let (Some(public), Some(signature)) = (
        kyubi_fs::hex::decode(public),
        kyubi_fs::hex::decode(signature),
    ) else {
        return false;
    };
    ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, public)
        .verify(&challenge(Purpose::Recover, digest), &signature)
        .is_ok()
}

/// Admit `signed` after `head` (none before the first): exactly the next version, signed by the
/// quorum of the admins in force (its own admins for the first version, trusted on first use),
/// or by the recovery key at most once per the policy's interval. `last_recovery_ms` is what the
/// interval counts from (the last recovery, or the first policy for the first recovery); `now_ms`
/// the gateway's clock.
///
/// # Errors
/// The reason in words; nothing is admitted.
pub fn admit(
    head: Option<&Head>,
    signed: &SignedPolicy,
    counters: &BTreeMap<String, u32>,
    last_recovery_ms: Option<i64>,
    now_ms: i64,
) -> Result<Admitted, PolicyError> {
    let policy = &signed.policy;
    policy.validate()?;
    let digest = policy.digest()?;
    let zeros = kyubi_fs::hex::encode(&[0; 32]);
    let (sealed_version, sealed_digest) = head.map_or((0, zeros), |h| {
        (h.policy.version, kyubi_fs::hex::encode(&h.digest))
    });
    if policy.version != sealed_version + 1 || policy.previous != sealed_digest {
        return Err(PolicyError::OutOfSequence {
            sealed: sealed_version,
            found: policy.version,
            previous: policy.previous.clone(),
        });
    }
    // The signers: the previous version's admins, or this version's own for the first.
    let signers = head.map_or(policy, |h| &h.policy);
    let mut moved = Vec::new();
    let mut seen = BTreeSet::new();
    let mut check = |by: &ApprovalPolicy, signature: &KeySignature| {
        let (person, checked) = by
            .check(signature, Purpose::Policy, &digest, counters)
            .map_err(PolicyError::Signature)?;
        moved.push((signature.credential.clone(), checked.count));
        Ok::<_, PolicyError>(person.name.clone())
    };
    if let Some(recovery) = &signed.recovery {
        let head = head
            .ok_or_else(|| PolicyError::Recovery("there is no sealed policy to recover".into()))?;
        let reason = recovery.reason.trim();
        if reason.is_empty()
            || reason.len() > head.policy.limits.text_bytes
            || reason.chars().any(char::is_control)
        {
            return Err(PolicyError::Recovery(
                "a recovery needs a plain reason".into(),
            ));
        }
        if !recovery_signs(&head.policy.recovery.public, &digest, &recovery.signature) {
            return Err(PolicyError::Recovery(
                "the recovery signature is not the site's recovery key".into(),
            ));
        }
        if let Some(last) = last_recovery_ms {
            let since = now_ms.saturating_sub(last);
            let wait = i64::try_from(head.policy.recovery.min_interval_ms).unwrap_or(i64::MAX);
            if since < wait {
                return Err(PolicyError::Recovery(format!(
                    "the last recovery was {since} ms ago; the next may follow after {wait} ms"
                )));
            }
        }
        let admins: Vec<_> = policy.people.iter().filter(|p| p.admin).collect();
        if admins.len() != 1 || admins[0].keys.len() != 1 || policy.quorum != 1 {
            return Err(PolicyError::Recovery(
                "a recovery enrols exactly one admin key and sets the quorum to 1".into(),
            ));
        }
        // A recovery replaces the admins and nothing else: the same people, classes, limits,
        // keys and requesters as the head, and the new admin asks for and approves nothing.
        let others = |p: &ApprovalPolicy| -> Vec<Person> {
            p.people.iter().filter(|x| !x.admin).cloned().collect()
        };
        let rest_same = ApprovalPolicy {
            version: head.policy.version,
            previous: head.policy.previous.clone(),
            people: head.policy.people.clone(),
            quorum: head.policy.quorum,
            kill_clear_approvals: head.policy.kill_clear_approvals,
            ..policy.clone()
        } == head.policy;
        if !rest_same
            || others(policy) != others(&head.policy)
            || admins[0].requests
            || !admins[0].approves.is_empty()
        {
            return Err(PolicyError::Recovery(
                "a recovery may change only the admin; people, classes and limits stay as sealed"
                    .into(),
            ));
        }
        // The new key proves it is there by signing too.
        let enrolled = &admins[0].keys[0].credential;
        let own = signed
            .signatures
            .iter()
            .find(|s| &s.credential == enrolled)
            .ok_or_else(|| PolicyError::Recovery("the newly enrolled key did not sign".into()))?;
        check(policy, own)?;
        return Ok(Admitted {
            admission: Admission::Recovery {
                reason: reason.to_owned(),
            },
            digest,
            counters: moved,
        });
    }
    for signature in &signed.signatures {
        let name = check(signers, signature)?;
        if signers.person(&name).is_some_and(|p| p.admin) {
            seen.insert(name);
        }
    }
    if usize::try_from(signers.quorum).is_ok_and(|q| seen.len() < q) {
        return Err(PolicyError::Unsigned {
            found: seen.len(),
            needed: signers.quorum,
        });
    }
    let admission = match head {
        None => Admission::FirstUse {
            fingerprints: policy
                .people
                .iter()
                .filter(|p| p.admin)
                .flat_map(|p| &p.keys)
                .map(|k| k.public.fingerprint().unwrap_or_default())
                .collect(),
        },
        Some(_) => Admission::Quorum,
    };
    Ok(Admitted {
        admission,
        digest,
        counters: moved,
    })
}
