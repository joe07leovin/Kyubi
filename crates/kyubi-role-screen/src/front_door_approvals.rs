//! Signed approvals behind the writes port (hole 63, front door piece). Who may ask for and
//! approve writes is read from the signed approval policy exactly as the write gateway sealed it
//! in its write log (the trust records, replayed and checked again here), never from a file the
//! gateway does not seal. What a person signs is a WebAuthn challenge over the digest of the
//! facts the gateway itself checks; the front door verifies the signature against the sealed
//! policy before handing it over, so a wrong key is refused at once, and the gateway checks it
//! again before it counts.
//!
//! The front door is trusted to show the facts it made the challenge from: a security key signs
//! a digest and cannot show what it means. The digest is shown beside the words, and the
//! gateway's sealed record names the same digest, so a person can compare the two.
//!
//! A new key, a person's roles or the first admin are a policy change: the next version, kept
//! beside the state until enough admins signed it, then handed to the gateway's policy file;
//! never in force before the gateway takes it.
use super::{Ports, Work, beside, gateway_declared};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use kyubi_adapter_contract::adapter_write::{Assertion, InboxCommand, KeySignature};
use kyubi_command_contract::request_digest::RequestFacts;
use kyubi_engine_api as api;
use kyubi_security::approval::cbor::CborLimits;
use kyubi_security::approval::digest::{
    Purpose, acknowledge_recovery, challenge, clear_kill, commission, release,
};
use kyubi_security::approval::policy::{
    ApprovalPolicy, Key, Owner, Person, Recovery, SignedPolicy, TargetClass,
};
use kyubi_security::approval::trust::{TrustRecord, TrustState};
use kyubi_security::approval::webauthn::{AssertionLimits, Site};
use kyubi_security::keys::KeyProvider as _;
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// The gateway's write log as the screens read it: the writes and the approval trust.
pub(crate) struct WriteSide {
    /// Waiting requests and last writes.
    pub(crate) writes: kyubi_screen_reads::Writes,
    /// The trust rebuilt from the sealed records, set aside and checked as the gateway does.
    pub(crate) trust: TrustState,
}

impl WriteSide {
    /// `ledger` is the gateway's ledger capacity: as many commands carry signatures here at most.
    pub(crate) fn new(
        settings: kyubi_screen_reads::WriteSettings,
        ledger: std::num::NonZeroUsize,
    ) -> Self {
        Self {
            writes: kyubi_screen_reads::Writes::new(settings),
            trust: TrustState::new(ledger),
        }
    }
    /// The trust, as the gateway rebuilt it from the same records.
    pub(crate) fn trust(&self) -> Option<&TrustState> {
        Some(&self.trust)
    }
}

impl kyubi_profiler::read::Feed for WriteSide {
    fn feed(&mut self, envelope: &kyubi_core::Envelope) {
        self.writes.feed(envelope);
        // As the gateway takes them: a record that does not hold is set aside (a policy record
        // that does not hold breaks the trust, and writes stay blocked). The signatures of a
        // command no longer open are dropped when the bound is reached, by the command
        // contract's one rule the gateway's ledger keeps too (waiting or approved, not sent).
        if let Some(opened) = envelope.open::<TrustRecord>() {
            let position = envelope.id().get();
            let writes = &self.writes;
            let failed = match &opened {
                Ok(record) => self
                    .trust
                    .apply_with(&record.0, position, &|c| writes.is_open(c))
                    .err(),
                Err(_) => Some("unreadable".to_owned()),
            };
            if let Some(reason) = failed {
                tracing::warn!(
                    "approval trust record {position} does not hold and is set aside: {reason}"
                );
                self.trust
                    .quarantine(position, opened.as_ref().ok().map(|r| &r.0), &reason);
            }
        }
    }
}

/// How the first policy version is made (`approval-start.toml` beside the configuration, else
/// the shipped config/approval-start.toml).
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Start {
    class: String,
    approvers: u32,
    kill_clear_approvals: u32,
    unsigned_requesters: Vec<String>,
    recovery_rounds: std::num::NonZeroU32,
    recovery_min_interval_ms: u64,
    limits: AssertionLimits,
    registration: Registration,
}
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
struct Registration {
    max_bytes: usize,
    max_depth: usize,
    max_items: usize,
}

const SHIPPED_START: &str = include_str!("../../../config/approval-start.toml");
/// The file beside the configuration naming the site's host name and https origin.
pub(crate) const SITE_FILE: &str = "site-name.toml";
const START_FILE: &str = "approval-start.toml";
const PROPOSAL_FILE: &str = "approval-proposal.json";

fn read_text(path: &Path) -> Option<String> {
    // Bounded by the site's input limit, as every settings file is.
    let limit = kyubi_collector::settings::bootstrap()
        .runtime
        .runtime_input_max_bytes;
    let bytes = kyubi_config::input::read_bounded(path, limit).ok()?;
    String::from_utf8(bytes).ok()
}

pub(crate) fn start(config: &Path) -> Result<Start, api::Error> {
    let text = read_text(&beside(config, START_FILE)).unwrap_or_else(|| SHIPPED_START.into());
    toml::from_str(&text).map_err(|e| {
        tracing::warn!("{START_FILE} is not valid: {e}");
        api::Error::Unavailable
    })
}

/// The site's host name and origin, as `kyubi first-run site-name` wrote them.
pub(crate) fn site_name(config: &Path) -> Option<Site> {
    let site: Site = toml::from_str(&read_text(&beside(config, SITE_FILE))?).ok()?;
    match site.validate() {
        Ok(()) => Some(site),
        Err(e) => {
            tracing::warn!("{SITE_FILE}: {e}");
            None
        }
    }
}

/// The next version waiting for signatures. What it changes is never kept: it is computed
/// from the version itself against the sealed head each time it is shown ([`policy_changes`]).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Proposal {
    signed: SignedPolicy,
    handed: bool,
}

/// Everything `next` changes against the sealed `head` (`None`: the first version, against
/// nothing): each key added or removed, each person's roles set or the person removed, each
/// class set or removed, and every other part of the policy set; the version and the link to
/// the previous one are what every version changes, and are left out.
pub(crate) fn policy_changes(
    head: Option<&ApprovalPolicy>,
    next: &ApprovalPolicy,
) -> Vec<api::PolicyChange> {
    let mut changes = Vec::new();
    let fingerprint = |k: &Key| k.public.fingerprint().unwrap_or_default();
    let before = |name: &str| head.and_then(|h| h.person(name));
    for person in &next.people {
        let was = before(&person.name);
        for key in &person.keys {
            // The whole key: the same credential id with another public key is a key swapped.
            if !was.is_some_and(|w| w.keys.contains(key)) {
                changes.push(api::PolicyChange::AddKey {
                    person: person.name.clone(),
                    fingerprint: fingerprint(key),
                });
            }
        }
        if let Some(was) = was {
            for key in &was.keys {
                if !person.keys.contains(key) {
                    changes.push(api::PolicyChange::RemoveKey {
                        person: person.name.clone(),
                        fingerprint: fingerprint(key),
                    });
                }
            }
        }
        if was.is_none_or(|w| {
            (w.admin, w.requests, &w.approves) != (person.admin, person.requests, &person.approves)
        }) {
            changes.push(api::PolicyChange::Roles {
                person: person.name.clone(),
                admin: person.admin,
                requests: person.requests,
                approves: person.approves.clone(),
            });
        }
    }
    for gone in head.map_or(&[][..], |h| &h.people) {
        if next.person(&gone.name).is_none() {
            changes.push(api::PolicyChange::RemovePerson {
                person: gone.name.clone(),
            });
        }
    }
    let class_before = |name: &str| head.and_then(|h| h.classes.iter().find(|c| c.name == name));
    for class in &next.classes {
        if class_before(&class.name) != Some(class) {
            changes.push(api::PolicyChange::Class {
                name: class.name.clone(),
                points: class.targets.clone(),
                approvers: u64::from(class.approvers),
                weaker_tier: class.weaker_tier,
            });
        }
    }
    for gone in head.map_or(&[][..], |h| &h.classes) {
        if !next.classes.iter().any(|c| c.name == gone.name) {
            changes.push(api::PolicyChange::RemoveClass {
                name: gone.name.clone(),
            });
        }
    }
    // Every other part, as the policy itself names its parts: none is left out by a list here.
    let parts = |policy: Option<&ApprovalPolicy>| match policy.map(serde_json::to_value) {
        Some(Ok(serde_json::Value::Object(map))) => map,
        _ => serde_json::Map::new(),
    };
    let (was, now) = (parts(head), parts(Some(next)));
    let names: BTreeSet<&String> = was.keys().chain(now.keys()).collect();
    for name in names {
        if matches!(name.as_str(), "version" | "previous" | "people" | "classes") {
            continue;
        }
        let value = now.get(name).unwrap_or(&serde_json::Value::Null);
        if was.get(name).unwrap_or(&serde_json::Value::Null) != value {
            changes.push(api::PolicyChange::Setting {
                name: name.clone(),
                value: value.to_string(),
            });
        }
    }
    changes
}

fn proposal_path(config: &Path) -> PathBuf {
    kyubi_collector::state::dir(config).join(PROPOSAL_FILE)
}

/// The waiting proposal, when it still follows the sealed head.
fn proposal(config: &Path, trust: &TrustState) -> Option<Proposal> {
    let proposal: Proposal = serde_json::from_str(&read_text(&proposal_path(config))?).ok()?;
    let sealed = trust.head().map_or(0, |h| h.policy.version);
    (proposal.signed.policy.version == sealed + 1).then_some(proposal)
}

fn keep(config: &Path, proposal: &Proposal) -> Result<(), api::Error> {
    let bytes = serde_json::to_vec_pretty(proposal).map_err(|_| api::Error::Unavailable)?;
    kyubi_fs::save_private(&proposal_path(config), &bytes).map_err(|_| api::Error::Unavailable)
}
fn b64(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

fn random32() -> Result<[u8; 32], api::Error> {
    let mut bytes = [0_u8; 32];
    getrandom::fill(&mut bytes).map_err(|_| api::Error::Unavailable)?;
    Ok(bytes)
}

fn credentials(person: Option<&Person>) -> Vec<String> {
    person.map_or_else(Vec::new, |p| {
        p.keys.iter().map(|k| k.credential.clone()).collect()
    })
}

/// What a person's key signs for a write, shown in facts: every part the digest is made from,
/// taken from the very facts it is made from (`value` is the sealed raw value as a number).
pub(crate) fn signed_write(
    action: api::WriteAction,
    facts: &RequestFacts<'_>,
    value: api::Number,
) -> api::Signed {
    let text = |part: &str| (!part.is_empty()).then(|| part.to_owned());
    api::Signed::Write {
        action,
        id: facts.id.to_owned(),
        point: facts.target.to_owned(),
        encoding: facts.encoding.to_owned(),
        value,
        parameters: (!facts.parameters.is_empty()).then(|| sealed_bytes(facts.parameters)),
        unit: text(facts.unit),
        by: facts.by.to_owned(),
        issued_at_ms: facts.issued_at_ms,
        expires_at_ms: facts.expires_at_ms,
        gateway_policy: kyubi_fs::hex::encode(facts.gateway_policy),
        approval_policy: kyubi_fs::hex::encode(facts.approval_policy),
    }
}

/// Bytes exactly as sealed, marked: the text when it is text (control, bidirectional,
/// zero-width and line or paragraph separator characters escaped as `\u{..}`, a backslash
/// doubled, so nothing shown hides, breaks or reorders what is signed), else every byte in hex.
pub(crate) fn sealed_bytes(bytes: &[u8]) -> api::SealedBytes {
    use std::fmt::Write as _;
    let Ok(text) = std::str::from_utf8(bytes) else {
        return api::SealedBytes::Hex(kyubi_fs::hex::encode(bytes));
    };
    // Bidirectional marks, zero-width characters and the line and paragraph separators.
    let hidden = |c: char| {
        matches!(
            c,
            '\u{061c}'
                | '\u{200b}'..='\u{200f}'
                | '\u{2028}'..='\u{202e}'
                | '\u{2060}'
                | '\u{2066}'..='\u{2069}'
                | '\u{feff}'
        )
    };
    let mut shown = String::with_capacity(text.len());
    for c in text.chars() {
        if c == '\\' {
            shown.push_str("\\\\");
        } else if c.is_control() || hidden(c) {
            let _ = write!(shown, "\\u{{{:04x}}}", u32::from(c));
        } else {
            shown.push(c);
        }
    }
    api::SealedBytes::Text(shown)
}

/// A key signature from the browser's answer; anything else is no signature.
pub(crate) fn key_signature(answer: Option<&api::KeyAnswer>) -> Result<KeySignature, api::Error> {
    match answer {
        Some(api::KeyAnswer::Signed {
            credential,
            authenticator_data,
            client_data,
            signature,
        }) => Ok(KeySignature {
            credential: credential.clone(),
            authenticator_data: authenticator_data.clone(),
            client_data: client_data.clone(),
            signature: signature.clone(),
        }),
        _ => Err(api::Reason::SignatureNeeded.into()),
    }
}

/// Check `signature` for `purpose` over `subject` by `person`'s key in `policy`.
pub(crate) fn verify(
    trust: &TrustState,
    policy: &ApprovalPolicy,
    person: &str,
    signature: &KeySignature,
    purpose: Purpose,
    subject: &[u8; 32],
) -> Result<(), api::Error> {
    match policy.check(signature, purpose, subject, trust.counters()) {
        Ok((who, _)) if who.name == person => Ok(()),
        Ok(_) | Err(_) => Err(api::Reason::SignatureRefused.into()),
    }
}

/// A signing step waiting for the person's key.
#[derive(Debug, Clone)]
pub(crate) enum Step {
    /// A key to register, with the roles asked and, for the first admin, the recovery key's
    /// public half (derived here; the recovery key itself is never kept).
    Register {
        person: String,
        requests: bool,
        approves: Vec<String>,
        recovery: Option<Recovery>,
        site: Site,
        challenge: [u8; 32],
    },
    /// The waiting policy version to sign.
    SignPolicy { digest: [u8; 32] },
    /// The waiting policy version to drop.
    Discard,
    /// The kill switch's engage record to clear, under the policy in force.
    ClearKill { engaged: [u8; 32], policy: [u8; 32] },
    /// The open recovery to acknowledge, under the policy in force.
    Acknowledge { policy: [u8; 32], subject: [u8; 32] },
    /// A held point's release, of the hold in force under the policy in force (hole 31).
    Release {
        target: String,
        hold: [u8; 32],
        policy: [u8; 32],
    },
    /// A fenced point's commissioning, its round, under the policy in force (write-ownership.md,
    /// 11).
    Commission {
        target: String,
        round: u64,
        policy: [u8; 32],
    },
}

/// What commissioning showed for each point, as the gateway sealed it.
pub(crate) fn point_fences(trust: &TrustState) -> BTreeMap<String, api::PointFence> {
    use kyubi_security::approval::ownership::CommissionResult;
    trust
        .ownership()
        .commissions()
        .map(|(target, done)| {
            (
                target.clone(),
                api::PointFence {
                    proven: done.result == CommissionResult::Proven,
                    words: done.words.clone(),
                    by: done.by.clone(),
                    at_ms: done.at_ms,
                },
            )
        })
        .collect()
}

/// Who writes a point, in the screens' words.
pub(crate) fn ownership_of(owner: &Owner) -> api::PointOwnership {
    match owner {
        Owner::Kyubi => api::PointOwnership::Kyubi,
        Owner::OtherWriter => api::PointOwnership::OtherWriter,
        Owner::Handshake { .. } => api::PointOwnership::Handshake,
    }
}

/// The held points as the gateway sealed them, values in each point's own value; `person` may
/// release one when the policy lets them approve its class and they did not sign it yet.
pub(crate) fn held_points(
    trust: &TrustState,
    declared: Option<&kyubi_config::gateway::Declared>,
    person: Option<&str>,
) -> Vec<api::HeldPoint> {
    let Some(policy) = trust.policy() else {
        return Vec::new();
    };
    trust
        .ownership()
        .holds()
        .map(|hold| {
            let point = declared.and_then(|d| d.points.iter().find(|p| p.alias == hold.target));
            let encoding = point.and_then(|p| kyubi_core::PayloadEncoding::from_name(&p.datatype));
            let number = |raw: i64| {
                encoding
                    .and_then(|e| kyubi_command_contract::command::value::number(e, raw))
                    .map(api::Number)
            };
            let class = policy.class_of(&hold.target);
            let me = person.and_then(|p| policy.person(p));
            api::HeldPoint {
                point: hold.target.clone(),
                kyubi: hold.kyubi.and_then(number),
                other: number(hold.other).unwrap_or(api::Number(f64::NAN)),
                unit: point.and_then(|p| p.unit.clone()),
                seen_at_ms: hold.seen_at_ms,
                source: hold.source.clone(),
                held_at_ms: hold.at_ms,
                hold: kyubi_fs::hex::encode(&hold.digest),
                released_by: hold.releasers.clone(),
                releases_needed: class.map_or(0, |c| u64::from(c.approvers)),
                you_release: me.is_some_and(|me| {
                    !me.keys.is_empty()
                        && class.is_some_and(|c| me.approves.contains(&c.name))
                        && !hold.releasers.contains(&me.name)
                }),
            }
        })
        .collect()
}

impl Ports {
    /// The trust from the gateway's write log; `Unavailable` when it cannot be believed.
    pub(crate) fn with_trust<T>(
        &self,
        read: impl FnOnce(&kyubi_screen_reads::Writes, &TrustState) -> Result<T, api::Error>,
    ) -> Result<T, api::Error> {
        self.reads
            .with_writes(|side| match side.trust() {
                // Broken trust: nothing is signed for until the gateway's log holds again.
                Some(trust) if trust.broken().is_none() => read(&side.writes, trust),
                _ => Err(api::Error::Unavailable),
            })
            .unwrap_or(Err(api::Error::Unavailable))
    }

    /// The approvals part of the writes view for `person`.
    pub(crate) fn approvals_view(
        &self,
        trust: &TrustState,
        person: Option<&str>,
        points: &[String],
    ) -> api::ApprovalsView {
        let policy = trust.policy();
        let start = start(&self.config).ok();
        let people = policy.map_or_else(Vec::new, |p| {
            p.people
                .iter()
                .map(|p| api::ApprovalPerson {
                    name: p.name.clone(),
                    keys: p
                        .keys
                        .iter()
                        .map(|k| api::ApprovalKey {
                            credential: k.credential.clone(),
                            fingerprint: k.public.fingerprint().unwrap_or_default(),
                        })
                        .collect(),
                    admin: p.admin,
                    requests: p.requests,
                    approves: p.approves.clone(),
                })
                .collect()
        });
        // Before the first version: the class it would make, so the first admin can choose.
        let classes = match (policy, &start) {
            (Some(p), _) => p
                .classes
                .iter()
                .map(|c| api::ApprovalClass {
                    name: c.name.clone(),
                    points: c.targets.clone(),
                    approvers: u64::from(c.approvers),
                })
                .collect(),
            (None, Some(s)) => vec![api::ApprovalClass {
                name: s.class.clone(),
                points: points.to_vec(),
                approvers: u64::from(s.approvers),
            }],
            (None, None) => Vec::new(),
        };
        let proposal = proposal(&self.config, trust).and_then(|waiting| {
            let digest = waiting.signed.policy.digest().ok()?;
            let signers = policy.unwrap_or(&waiting.signed.policy);
            let signed_by: BTreeSet<String> = waiting
                .signed
                .signatures
                .iter()
                .filter_map(|s| signers.key(&s.credential).map(|(p, _)| p.name.clone()))
                .collect();
            Some(api::ApprovalProposal {
                version: waiting.signed.policy.version,
                digest: kyubi_fs::hex::encode(&digest),
                // Computed now from the version against the sealed head, never kept.
                changes: policy_changes(policy, &waiting.signed.policy),
                signed_by: signed_by.into_iter().collect(),
                needed: u64::from(signers.quorum),
                first: policy.is_none(),
                handed: waiting.handed,
            })
        });
        api::ApprovalsView {
            site: policy
                .map(|p| p.site.hostname.clone())
                .or_else(|| site_name(&self.config).map(|s| s.hostname)),
            enrolled: policy.is_some(),
            version: policy.map_or(0, |p| p.version),
            digest: trust.policy_digest().map(|d| kyubi_fs::hex::encode(&d)),
            people,
            classes,
            stopped: trust.kill_engaged(),
            clears_signed: trust.clearers() as u64,
            clears_needed: policy.map_or(0, |p| u64::from(p.kill_clear_approvals)),
            recovery_open: trust.recovery_open(),
            recovered_key: trust.recovered_fingerprint().map(str::to_owned),
            writes_blocked: trust.writes_blocked(),
            set_aside: trust.quarantined().0 as u64,
            last_set_aside: trust.quarantined().1.map(str::to_owned),
            broken: trust.broken().map(str::to_owned),
            proposal,
            you_admin: person
                .is_some_and(|me| policy.and_then(|p| p.person(me)).is_some_and(|p| p.admin)),
            inbox: !self.screens.write_inbox.trim().is_empty(),
        }
    }

    /// Review a key, policy or kill-switch change: the challenge the person's key signs.
    pub(crate) fn approvals_review(
        &self,
        caller: &api::Caller,
        person: &str,
        change: &api::WriteChangeRequest,
        key: [u8; 32],
    ) -> Result<api::ReviewResult, api::Error> {
        let seen = change.candidate.digest.0.as_bytes();
        let (step, signing) = self.with_trust(|_, trust| {
            let head = trust.head();
            let in_force = head.map_or([0; 32], |h| h.digest);
            let me = head.and_then(|h| h.policy.person(person));
            let admin = || -> Result<&Person, api::Error> {
                let me = me.filter(|p| p.admin).ok_or(api::Error::Forbidden)?;
                if me.keys.is_empty() {
                    return Err(api::Reason::NoSecurityKey.into());
                }
                Ok(me)
            };
            let fresh = || {
                if *seen == in_force {
                    Ok(())
                } else {
                    Err(api::Error::Conflict)
                }
            };
            match &change.change {
                api::WriteChange::RegisterKey {
                    requests,
                    approves,
                    recovery,
                } => {
                    fresh()?;
                    let waiting = proposal(&self.config, trust);
                    if waiting
                        .as_ref()
                        .is_some_and(|w| !w.signed.signatures.is_empty())
                    {
                        return Err(api::Reason::PolicyChangeWaiting.into());
                    }
                    let (site, recovery) = match head {
                        Some(h) => {
                            if recovery.is_some() {
                                return Err(api::Error::InvalidRequest);
                            }
                            let known = &h.policy.classes;
                            if approves.iter().any(|a| !known.iter().any(|c| &c.name == a)) {
                                return Err(api::Error::InvalidRequest);
                            }
                            (h.policy.site.clone(), None)
                        }
                        None => {
                            let site = site_name(&self.config).ok_or(api::Reason::NoSiteName)?;
                            let start = start(&self.config)?;
                            if approves.iter().any(|a| a != &start.class) {
                                return Err(api::Error::InvalidRequest);
                            }
                            let typed = recovery.as_ref().ok_or(api::Reason::RecoveryKeyWrong)?;
                            (site, Some(self.recovery_public(&typed.0, &start)?))
                        }
                    };
                    let challenge = random32()?;
                    let handle = Sha256::digest(format!("kyubi-user\0{person}").as_bytes());
                    Ok((
                        Step::Register {
                            person: person.to_owned(),
                            requests: *requests,
                            approves: approves.clone(),
                            recovery,
                            site: site.clone(),
                            challenge,
                        },
                        Some(api::Signing {
                            challenge: b64(&challenge),
                            site: site.hostname,
                            keys: credentials(me),
                            register: Some(api::SigningPerson {
                                name: person.to_owned(),
                                handle: b64(&handle[..16]),
                            }),
                            what: api::Signed::Key {
                                person: person.to_owned(),
                            },
                            digest: kyubi_fs::hex::encode(&challenge),
                        }),
                    ))
                }
                api::WriteChange::SignPolicy {} => {
                    let waiting = proposal(&self.config, trust).ok_or(api::Error::NotFound)?;
                    let digest = waiting
                        .signed
                        .policy
                        .digest()
                        .map_err(|_| api::Error::Unavailable)?;
                    if *seen != digest {
                        return Err(api::Error::Conflict);
                    }
                    if waiting.handed {
                        return Err(api::Error::Conflict);
                    }
                    let signers = head.map_or(&waiting.signed.policy, |h| &h.policy);
                    let me = signers
                        .person(person)
                        .filter(|p| p.admin)
                        .ok_or(api::Error::Forbidden)?;
                    if me.keys.is_empty() {
                        return Err(api::Reason::NoSecurityKey.into());
                    }
                    let keys = credentials(Some(me));
                    if waiting
                        .signed
                        .signatures
                        .iter()
                        .any(|s| keys.contains(&s.credential))
                    {
                        return Err(api::Error::Conflict);
                    }
                    Ok((
                        Step::SignPolicy { digest },
                        Some(api::Signing {
                            challenge: b64(&challenge(Purpose::Policy, &digest)),
                            site: signers.site.hostname.clone(),
                            keys,
                            register: None,
                            what: api::Signed::Policy {
                                version: waiting.signed.policy.version,
                                // What the signed digest changes, computed now against the
                                // sealed head (a change built on another waiting change shows
                                // both).
                                changes: policy_changes(
                                    head.map(|h| &h.policy),
                                    &waiting.signed.policy,
                                ),
                            },
                            digest: kyubi_fs::hex::encode(&digest),
                        }),
                    ))
                }
                api::WriteChange::DiscardPolicy {} => {
                    let waiting = proposal(&self.config, trust).ok_or(api::Error::NotFound)?;
                    let digest = waiting
                        .signed
                        .policy
                        .digest()
                        .map_err(|_| api::Error::Unavailable)?;
                    if *seen != digest {
                        return Err(api::Error::Conflict);
                    }
                    // Admins drop a change; before the first version, the person it enrols.
                    let allowed = match head {
                        Some(_) => admin().is_ok(),
                        None => waiting.signed.policy.person(person).is_some(),
                    };
                    if !allowed {
                        return Err(api::Error::Forbidden);
                    }
                    Ok((Step::Discard, None))
                }
                api::WriteChange::ClearKill {} => {
                    fresh()?;
                    let head = head.ok_or(api::Error::Unavailable)?;
                    let me = admin()?;
                    let engaged = trust.engaged().ok_or(api::Error::Conflict)?;
                    let subject = clear_kill(&engaged, &head.digest);
                    Ok((
                        Step::ClearKill {
                            engaged,
                            policy: head.digest,
                        },
                        Some(api::Signing {
                            challenge: b64(&challenge(Purpose::ClearKill, &subject)),
                            site: head.policy.site.hostname.clone(),
                            keys: credentials(Some(me)),
                            register: None,
                            what: api::Signed::ClearKill {},
                            digest: kyubi_fs::hex::encode(&subject),
                        }),
                    ))
                }
                api::WriteChange::AcknowledgeRecovery {} => {
                    fresh()?;
                    let head = head.ok_or(api::Error::Unavailable)?;
                    let me = admin()?;
                    if !trust.recovery_open() {
                        return Err(api::Error::Conflict);
                    }
                    // The person confirms the key the recovery enrolled, by its fingerprint.
                    let fingerprint = trust
                        .recovered_fingerprint()
                        .ok_or(api::Error::Unavailable)?;
                    let subject = acknowledge_recovery(&head.digest, fingerprint);
                    Ok((
                        Step::Acknowledge {
                            policy: head.digest,
                            subject,
                        },
                        Some(api::Signing {
                            challenge: b64(&challenge(Purpose::AcknowledgeRecovery, &subject)),
                            site: head.policy.site.hostname.clone(),
                            keys: credentials(Some(me)),
                            register: None,
                            what: api::Signed::AcknowledgeRecovery {
                                fingerprint: fingerprint.to_owned(),
                            },
                            digest: kyubi_fs::hex::encode(&subject),
                        }),
                    ))
                }
                api::WriteChange::Release { point, hold } => {
                    fresh()?;
                    let head = head.ok_or(api::Error::Unavailable)?;
                    let held = trust.ownership().hold(point).ok_or(api::Error::NotFound)?;
                    if kyubi_fs::hex::encode(&held.digest) != *hold {
                        return Err(api::Error::Conflict);
                    }
                    // Only an approver of the point's class, once per hold.
                    let class = head.policy.class_of(point).ok_or(api::Error::Forbidden)?;
                    let me = me
                        .filter(|p| p.approves.contains(&class.name))
                        .ok_or(api::Error::Forbidden)?;
                    if me.keys.is_empty() {
                        return Err(api::Reason::NoSecurityKey.into());
                    }
                    if held.releasers.contains(&me.name) {
                        return Err(api::Error::Conflict);
                    }
                    let subject = release(&held.digest, &head.digest);
                    let view = held_points(
                        trust,
                        gateway_declared(&self.config, &self.screens)
                            .map(|(_, d)| d)
                            .as_ref(),
                        Some(person),
                    )
                    .into_iter()
                    .find(|h| &h.point == point)
                    .ok_or(api::Error::NotFound)?;
                    Ok((
                        Step::Release {
                            target: point.clone(),
                            hold: held.digest,
                            policy: head.digest,
                        },
                        Some(api::Signing {
                            challenge: b64(&challenge(Purpose::Release, &subject)),
                            site: head.policy.site.hostname.clone(),
                            keys: credentials(Some(me)),
                            register: None,
                            what: api::Signed::Release {
                                point: point.clone(),
                                kyubi: view.kyubi,
                                other: view.other,
                                unit: view.unit,
                                seen_at_ms: view.seen_at_ms,
                            },
                            digest: kyubi_fs::hex::encode(&subject),
                        }),
                    ))
                }
                api::WriteChange::Commission { point } => {
                    fresh()?;
                    let head = head.ok_or(api::Error::Unavailable)?;
                    // Only an approver of the point's class, with a key, of a device point.
                    let declared = gateway_declared(&self.config, &self.screens)
                        .map(|(_, d)| d)
                        .ok_or(api::Error::NotFound)?;
                    if !declared
                        .points
                        .iter()
                        .any(|p| &p.alias == point && p.datatype != "json")
                    {
                        return Err(api::Error::NotFound);
                    }
                    let class = head.policy.class_of(point).ok_or(api::Error::Forbidden)?;
                    let me = me
                        .filter(|p| p.approves.contains(&class.name))
                        .ok_or(api::Error::Forbidden)?;
                    if me.keys.is_empty() {
                        return Err(api::Reason::NoSecurityKey.into());
                    }
                    let round = trust.ownership().commission_round(point);
                    let subject = commission(point, round, &head.digest);
                    Ok((
                        Step::Commission {
                            target: point.clone(),
                            round,
                            policy: head.digest,
                        },
                        Some(api::Signing {
                            challenge: b64(&challenge(Purpose::Commission, &subject)),
                            site: head.policy.site.hostname.clone(),
                            keys: credentials(Some(me)),
                            register: None,
                            what: api::Signed::Commission {
                                point: point.clone(),
                            },
                            digest: kyubi_fs::hex::encode(&subject),
                        }),
                    ))
                }
                _ => Err(api::Error::InvalidRequest),
            }
        })?;
        let mut reviewed = self.pend(key, caller, api::Group::Act, Work::Approvals(step))?;
        if let api::ReviewResult::Ready(review) = &mut reviewed {
            review.signing = signing.map(Box::new);
        }
        Ok(reviewed)
    }

    /// The recovery key's public half for a new policy: the typed key must open this site.
    fn recovery_public(&self, typed: &str, start: &Start) -> Result<Recovery, api::Error> {
        let keys = kyubi_security::keys::StoreKeys::new(
            kyubi_collector::state::dir(&self.config).join("secrets"),
        );
        if !keys.check_recovery(typed).unwrap_or(false) {
            return Err(api::Reason::RecoveryKeyWrong.into());
        }
        let mut salt = [0_u8; 16];
        getrandom::fill(&mut salt).map_err(|_| api::Error::Unavailable)?;
        let pair = kyubi_security::keys::recovery_signing_key(typed, &salt, start.recovery_rounds)
            .map_err(|_| api::Reason::RecoveryKeyWrong)?;
        use ring::signature::KeyPair as _;
        Ok(Recovery {
            public: kyubi_fs::hex::encode(pair.public_key().as_ref()),
            salt: kyubi_fs::hex::encode(&salt),
            rounds: start.recovery_rounds.get(),
            min_interval_ms: start.recovery_min_interval_ms,
        })
    }

    /// Apply a signed key, policy or kill-switch step. Checked now against the trust in force;
    /// the gateway checks again.
    pub(crate) fn approvals_apply(
        &self,
        caller: &api::Caller,
        step: Step,
        answer: Option<&api::KeyAnswer>,
    ) -> Result<Leave, api::Error> {
        let person = caller
            .person
            .as_ref()
            .ok_or(api::Error::Unauthorized)?
            .as_str()
            .to_owned();
        match step {
            Step::Register {
                person: whose,
                requests,
                approves,
                recovery,
                site,
                challenge,
            } => {
                if whose != person {
                    return Err(api::Error::UnknownReview);
                }
                let Some(api::KeyAnswer::Registered {
                    credential,
                    attestation,
                    client_data,
                }) = answer
                else {
                    return Err(api::Reason::SignatureNeeded.into());
                };
                let start = start(&self.config)?;
                let limit = start.registration.max_bytes;
                let decode = |part: &str| {
                    URL_SAFE_NO_PAD
                        .decode(part)
                        .ok()
                        .filter(|b| b.len() <= limit)
                        .ok_or(api::Error::from(api::Reason::KeyNotTaken))
                };
                let registered = kyubi_security::approval::registration::verify(
                    &decode(attestation)?,
                    &decode(client_data)?,
                    &site,
                    &challenge,
                    CborLimits {
                        max_bytes: limit,
                        max_depth: start.registration.max_depth,
                        max_items: start.registration.max_items,
                    },
                    start.limits.credential_id_bytes,
                )
                .map_err(|e| {
                    tracing::info!("a security key registration for {person} was refused: {e}");
                    api::Error::from(api::Reason::KeyNotTaken)
                })?;
                if registered.credential != *credential {
                    return Err(api::Reason::KeyNotTaken.into());
                }
                let key = Key {
                    credential: registered.credential,
                    public: registered.key,
                };
                let next = self.with_trust(|writes, trust| {
                    let _ = writes;
                    self.next_with_key(
                        trust, &person, key, requests, approves, recovery, &site, &start,
                    )
                })?;
                keep(
                    &self.config,
                    &Proposal {
                        signed: SignedPolicy {
                            policy: next,
                            signatures: Vec::new(),
                            recovery: None,
                        },
                        handed: false,
                    },
                )?;
                Ok(Leave::Nothing)
            }
            Step::SignPolicy { digest } => {
                let signature = key_signature(answer)?;
                let file = gateway_declared(&self.config, &self.screens)
                    .and_then(|(_, d)| d.approval_policy)
                    .ok_or(api::Error::Unsupported)?;
                self.with_trust(|_, trust| {
                    let mut waiting = proposal(&self.config, trust).ok_or(api::Error::NotFound)?;
                    if waiting.signed.policy.digest().ok() != Some(digest) || waiting.handed {
                        return Err(api::Error::Conflict);
                    }
                    let head = trust.head();
                    let signers = head.map_or(&waiting.signed.policy, |h| &h.policy).clone();
                    verify(
                        trust,
                        &signers,
                        &person,
                        &signature,
                        Purpose::Policy,
                        &digest,
                    )?;
                    waiting.signed.signatures.push(signature);
                    // Enough admins: the gateway's own admission check, then its file.
                    if let Ok(_admitted) = trust.admit_next(&waiting.signed, (self.now)().get()) {
                        let bytes = serde_json::to_vec_pretty(&waiting.signed)
                            .map_err(|_| api::Error::Unavailable)?;
                        kyubi_fs::save(&file, &bytes).map_err(|_| api::Error::Unavailable)?;
                        waiting.handed = true;
                    }
                    keep(&self.config, &waiting)
                })?;
                Ok(Leave::Nothing)
            }
            Step::Discard => {
                if answer.is_some() {
                    return Err(api::Error::InvalidRequest);
                }
                match std::fs::remove_file(proposal_path(&self.config)) {
                    Ok(()) => Ok(Leave::Nothing),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Leave::Nothing),
                    Err(_) => Err(api::Error::Unavailable),
                }
            }
            Step::ClearKill { engaged, policy } => {
                let signature = key_signature(answer)?;
                self.with_trust(|_, trust| {
                    let head = trust.head().ok_or(api::Error::Unavailable)?;
                    if head.digest != policy || trust.engaged() != Some(engaged) {
                        return Err(api::Error::Conflict);
                    }
                    verify(
                        trust,
                        &head.policy,
                        &person,
                        &signature,
                        Purpose::ClearKill,
                        &clear_kill(&engaged, &policy),
                    )
                })?;
                Ok(Leave::Command(Box::new(InboxCommand {
                    actor: person,
                    action: "clear-kill".into(),
                    body: serde_json::json!({ "engaged": kyubi_fs::hex::encode(&engaged) }),
                    assertion: Some(Assertion::Key(signature)),
                })))
            }
            Step::Acknowledge { policy, subject } => {
                let signature = key_signature(answer)?;
                self.with_trust(|_, trust| {
                    let head = trust.head().ok_or(api::Error::Unavailable)?;
                    if head.digest != policy || !trust.recovery_open() {
                        return Err(api::Error::Conflict);
                    }
                    verify(
                        trust,
                        &head.policy,
                        &person,
                        &signature,
                        Purpose::AcknowledgeRecovery,
                        &subject,
                    )
                })?;
                Ok(Leave::Command(Box::new(InboxCommand {
                    actor: person,
                    action: "acknowledge-recovery".into(),
                    body: serde_json::json!({}),
                    assertion: Some(Assertion::Key(signature)),
                })))
            }
            Step::Release {
                target,
                hold,
                policy,
            } => {
                let signature = key_signature(answer)?;
                self.with_trust(|_, trust| {
                    let head = trust.head().ok_or(api::Error::Unavailable)?;
                    // The hold and the policy the person saw, still in force.
                    if head.digest != policy
                        || trust.ownership().hold(&target).map(|h| h.digest) != Some(hold)
                    {
                        return Err(api::Error::Conflict);
                    }
                    verify(
                        trust,
                        &head.policy,
                        &person,
                        &signature,
                        Purpose::Release,
                        &release(&hold, &policy),
                    )
                })?;
                Ok(Leave::Command(Box::new(InboxCommand {
                    actor: person,
                    action: "release".into(),
                    body: serde_json::json!({
                        "target": target,
                        "hold": kyubi_fs::hex::encode(&hold),
                    }),
                    assertion: Some(Assertion::Key(signature)),
                })))
            }
            Step::Commission {
                target,
                round,
                policy,
            } => {
                let signature = key_signature(answer)?;
                self.with_trust(|_, trust| {
                    let head = trust.head().ok_or(api::Error::Unavailable)?;
                    // The policy and the round the person saw, still in force.
                    if head.digest != policy || trust.ownership().commission_round(&target) != round
                    {
                        return Err(api::Error::Conflict);
                    }
                    verify(
                        trust,
                        &head.policy,
                        &person,
                        &signature,
                        Purpose::Commission,
                        &commission(&target, round, &policy),
                    )
                })?;
                Ok(Leave::Command(Box::new(InboxCommand {
                    actor: person,
                    action: "commission".into(),
                    body: serde_json::json!({ "target": target }),
                    assertion: Some(Assertion::Key(signature)),
                })))
            }
        }
    }

    /// The next policy version with `key` added for `person` and their roles as asked: on the
    /// waiting unsigned change when there is one, else on the version in force; the first
    /// version when there is none.
    #[allow(clippy::too_many_arguments)]
    fn next_with_key(
        &self,
        trust: &TrustState,
        person: &str,
        key: Key,
        requests: bool,
        approves: Vec<String>,
        recovery: Option<Recovery>,
        site: &Site,
        start: &Start,
    ) -> Result<ApprovalPolicy, api::Error> {
        let waiting = proposal(&self.config, trust);
        if waiting
            .as_ref()
            .is_some_and(|w| !w.signed.signatures.is_empty())
        {
            return Err(api::Reason::PolicyChangeWaiting.into());
        }
        let mut next = match (trust.head(), waiting) {
            (Some(_), Some(w)) => w.signed.policy,
            (Some(head), None) => {
                let mut next = head.policy.clone();
                next.version = head.policy.version + 1;
                next.previous = kyubi_fs::hex::encode(&head.digest);
                next
            }
            (None, _) => {
                let points: Vec<String> = gateway_declared(&self.config, &self.screens)
                    .map(|(_, d)| d.points.into_iter().map(|p| p.alias).collect())
                    .unwrap_or_default();
                ApprovalPolicy {
                    version: 1,
                    previous: kyubi_fs::hex::encode(&[0; 32]),
                    site: site.clone(),
                    people: Vec::new(),
                    quorum: 1,
                    // The first version proposes every point the gateway declares as Kyubi's
                    // to write; an admin names another owner in a later version.
                    owners: points
                        .iter()
                        .map(
                            |target: &String| kyubi_security::approval::policy::PointOwner {
                                target: target.clone(),
                                owner: kyubi_security::approval::policy::Owner::Kyubi,
                                behaviours: Vec::new(),
                            },
                        )
                        .collect(),
                    classes: vec![TargetClass {
                        name: start.class.clone(),
                        targets: points,
                        approvers: start.approvers,
                        weaker_tier: false,
                    }],
                    unsigned_requesters: start.unsigned_requesters.clone(),
                    kill_clear_approvals: start.kill_clear_approvals,
                    recovery: recovery.ok_or(api::Reason::RecoveryKeyWrong)?,
                    front_door: None,
                    limits: start.limits,
                }
            }
        };
        if next.key(&key.credential).is_some() {
            return Err(api::Error::Conflict);
        }
        let first = trust.head().is_none();
        match next.people.iter_mut().find(|p| p.name == person) {
            Some(p) => {
                p.keys.push(key);
                p.requests = requests;
                p.approves = approves;
            }
            None => next.people.push(Person {
                name: person.to_owned(),
                keys: vec![key],
                admin: first,
                requests,
                approves,
            }),
        }
        next.validate().map_err(|e| {
            tracing::info!("the policy change for {person} is not valid: {e}");
            api::Error::InvalidRequest
        })?;
        Ok(next)
    }
}

/// What an applied step leaves for the gateway.
pub(crate) enum Leave {
    /// Nothing (the change is kept beside the state, or handed to the policy file).
    Nothing,
    /// A signed command for the gateway's inbox.
    Command(Box<InboxCommand>),
}
