//! The simulated plant's signed approvals (EXAMPLE, for the screens' checks only). It hands out a
//! challenge per review and takes an answer only for that challenge, from a key the simulated
//! policy names, of the right ceremony (`webauthn.get` or `webauthn.create`). It does not check
//! the key's signature: the simulator is served over plain http on this computer, where no real
//! site's https origin can be, and the signature checks themselves are the gateway's (tested in
//! Rust against software security keys). A real box verifies everything; this one only walks.
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use kyubi_engine_api::*;
use sha2::{Digest as _, Sha256};

/// The simulated site's host name: the browser reaches the simulator by it.
pub(crate) const SITE: &str = "localhost";
/// The simulated site's recovery key (EXAMPLE, as the first-run wizard's check shows it).
pub(crate) const RECOVERY: &str = "K7QF-2M9X-VR4D-8HTL-PW3C";

/// What the simulated policy keeps beyond the view: the person the waiting change adds.
#[derive(Debug, Default)]
pub(crate) struct Pending {
    person: Option<ApprovalPerson>,
}

/// The simulated approvals before anyone enrolled: one class, the kill switch engaged.
pub(crate) fn start(points: &[String]) -> ApprovalsView {
    ApprovalsView {
        site: Some(SITE.into()),
        enrolled: false,
        version: 0,
        digest: None,
        people: Vec::new(),
        classes: vec![ApprovalClass {
            name: "plant-writes".into(),
            points: points.to_vec(),
            approvers: 1,
        }],
        stopped: true,
        clears_signed: 0,
        clears_needed: 1,
        recovery_open: false,
        recovered_key: None,
        writes_blocked: true,
        set_aside: 0,
        last_set_aside: None,
        broken: None,
        proposal: None,
        you_admin: false,
        inbox: true,
    }
}

/// The view as `person` sees it: whether they are an admin, may ask and may approve.
pub(crate) fn seen_by(view: &mut WritesView, person: Option<&str>) {
    let Some(approvals) = view.approvals.as_mut() else {
        return;
    };
    let me = person.and_then(|p| approvals.people.iter().find(|q| q.name == p));
    approvals.you_admin = me.is_some_and(|p| p.admin);
    view.you_request = me.is_some_and(|p| p.requests && !p.keys.is_empty());
    view.you_approve = me.is_some_and(|p| !p.approves.is_empty() && !p.keys.is_empty());
    view.approvers = approvals
        .people
        .iter()
        .filter(|p| !p.keys.is_empty() && !p.approves.is_empty())
        .count() as u64;
}

fn me<'a>(approvals: &'a ApprovalsView, person: &str) -> Option<&'a ApprovalPerson> {
    approvals.people.iter().find(|p| p.name == person)
}

fn keys(person: Option<&ApprovalPerson>) -> Vec<String> {
    person.map_or_else(Vec::new, |p| {
        p.keys.iter().map(|k| k.credential.clone()).collect()
    })
}

/// The challenge a review hands out.
fn challenge(key: &[u8; 32]) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(
        [b"simulated-challenge\0".as_slice(), key].concat(),
    ))
}

/// What a write review signs.
pub(crate) fn write_signing(
    view: &WritesView,
    person: &str,
    key: &[u8; 32],
    what: Signed,
) -> Result<Signing, Error> {
    let approvals = view.approvals.as_ref().ok_or(Error::Unavailable)?;
    let me = me(approvals, person).ok_or(Error::Forbidden)?;
    if me.keys.is_empty() {
        return Err(Reason::NoSecurityKey.into());
    }
    if let Signed::Write { action, .. } = &what {
        let allowed = match action {
            WriteAction::Request => me.requests,
            WriteAction::Approve | WriteAction::Refuse => !me.approves.is_empty(),
        };
        if !allowed {
            return Err(Error::Forbidden);
        }
    }
    Ok(Signing {
        challenge: challenge(key),
        site: SITE.into(),
        keys: keys(Some(me)),
        register: None,
        what,
        digest: kyubi_fs::hex::encode(key),
    })
}

/// Review a key, policy or kill-switch change; `None` for one that needs no key.
pub(crate) fn review(
    view: &WritesView,
    pending: &Pending,
    person: &str,
    change: &WriteChange,
    key: &[u8; 32],
) -> Result<Option<Signing>, Error> {
    let approvals = view.approvals.as_ref().ok_or(Error::Unavailable)?;
    let me = me(approvals, person);
    let admin = || {
        me.filter(|p| p.admin && !p.keys.is_empty())
            .ok_or(Error::Forbidden)
    };
    let signing = |what: Signed, keys: Vec<String>| Signing {
        challenge: challenge(key),
        site: SITE.into(),
        keys,
        register: None,
        what,
        digest: kyubi_fs::hex::encode(key),
    };
    match change {
        WriteChange::RegisterKey {
            approves, recovery, ..
        } => {
            if approvals
                .proposal
                .as_ref()
                .is_some_and(|p| !p.signed_by.is_empty())
            {
                return Err(Reason::PolicyChangeWaiting.into());
            }
            if approves
                .iter()
                .any(|a| !approvals.classes.iter().any(|c| &c.name == a))
            {
                return Err(Error::InvalidRequest);
            }
            match (approvals.enrolled, recovery) {
                (false, Some(typed))
                    if typed.0.replace(['-', ' '], "").to_ascii_uppercase()
                        == RECOVERY.replace('-', "") => {}
                (false, _) => return Err(Reason::RecoveryKeyWrong.into()),
                (true, Some(_)) => return Err(Error::InvalidRequest),
                (true, None) => {}
            }
            let handle = Sha256::digest(format!("kyubi-user\0{person}").as_bytes());
            Ok(Some(Signing {
                register: Some(SigningPerson {
                    name: person.into(),
                    handle: URL_SAFE_NO_PAD.encode(&handle[..16]),
                }),
                ..signing(
                    Signed::Key {
                        person: person.into(),
                    },
                    keys(me),
                )
            }))
        }
        WriteChange::SignPolicy {} => {
            let proposal = approvals.proposal.as_ref().ok_or(Error::NotFound)?;
            if proposal.handed || proposal.signed_by.iter().any(|p| p == person) {
                return Err(Error::Conflict);
            }
            // The first version is signed by the admin it enrols (trust on first use).
            let me = if approvals.enrolled {
                admin()?
            } else {
                pending
                    .person
                    .as_ref()
                    .filter(|p| p.name == person)
                    .ok_or(Error::Forbidden)?
            };
            Ok(Some(signing(
                Signed::Policy {
                    version: proposal.version,
                    changes: proposal.changes.clone(),
                },
                keys(Some(me)),
            )))
        }
        WriteChange::DiscardPolicy {} => {
            approvals.proposal.as_ref().ok_or(Error::NotFound)?;
            Ok(None)
        }
        WriteChange::ClearKill {} => {
            if !approvals.stopped {
                return Err(Error::Conflict);
            }
            Ok(Some(signing(Signed::ClearKill {}, keys(Some(admin()?)))))
        }
        WriteChange::AcknowledgeRecovery {} => {
            if !approvals.recovery_open {
                return Err(Error::Conflict);
            }
            Ok(Some(signing(
                Signed::AcknowledgeRecovery {
                    fingerprint: approvals.recovered_key.clone().unwrap_or_default(),
                },
                keys(Some(admin()?)),
            )))
        }
        _ => Err(Error::InvalidRequest),
    }
}

/// The client data's ceremony and challenge, as the browser wrote them.
fn ceremony(client_data: &str) -> Option<(String, String)> {
    let bytes = URL_SAFE_NO_PAD.decode(client_data).ok()?;
    let json: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    Some((
        json.get("type")?.as_str()?.to_owned(),
        json.get("challenge")?.as_str()?.to_owned(),
    ))
}

/// Take the answer to the review `key` from `person`'s key: a `webauthn.get` for this review's
/// challenge from a key the policy names for them (the signers of the first version are the
/// admin it enrols).
pub(crate) fn signed(
    view: &WritesView,
    pending: &Pending,
    person: &str,
    key: &[u8; 32],
    answer: Option<&KeyAnswer>,
) -> Result<(), Error> {
    let Some(KeyAnswer::Signed {
        credential,
        client_data,
        ..
    }) = answer
    else {
        return Err(Reason::SignatureNeeded.into());
    };
    let approvals = view.approvals.as_ref().ok_or(Error::Unavailable)?;
    let held = keys(me(approvals, person))
        .into_iter()
        .chain(keys(pending.person.as_ref().filter(|p| p.name == person)))
        .any(|k| &k == credential);
    match ceremony(client_data) {
        Some((kind, got)) if held && kind == "webauthn.get" && got == challenge(key) => Ok(()),
        _ => Err(Reason::SignatureRefused.into()),
    }
}

/// Apply a key, policy or kill-switch change after its answer was taken.
pub(crate) fn apply(
    view: &mut WritesView,
    pending: &mut Pending,
    person: &str,
    change: &WriteChange,
    key: &[u8; 32],
    answer: Option<&KeyAnswer>,
) -> Result<(), Error> {
    match change {
        WriteChange::RegisterKey {
            requests, approves, ..
        } => {
            let Some(KeyAnswer::Registered {
                credential,
                attestation,
                client_data,
            }) = answer
            else {
                return Err(Reason::SignatureNeeded.into());
            };
            match ceremony(client_data) {
                Some((kind, got)) if kind == "webauthn.create" && got == challenge(key) => {}
                _ => return Err(Reason::KeyNotTaken.into()),
            }
            let approvals = view.approvals.as_mut().ok_or(Error::Unavailable)?;
            if approvals
                .people
                .iter()
                .any(|p| p.keys.iter().any(|k| &k.credential == credential))
            {
                return Err(Error::Conflict);
            }
            let digest = Sha256::digest(attestation.as_bytes());
            let fingerprint = kyubi_fs::hex::encode(&digest[..16])
                .as_bytes()
                .chunks(4)
                .map(|c| String::from_utf8_lossy(c).into_owned())
                .collect::<Vec<_>>()
                .join(" ");
            let mut next = me(approvals, person)
                .cloned()
                .unwrap_or_else(|| ApprovalPerson {
                    name: person.into(),
                    keys: Vec::new(),
                    admin: !approvals.enrolled,
                    requests: false,
                    approves: Vec::new(),
                });
            next.keys.push(ApprovalKey {
                credential: credential.clone(),
                fingerprint: fingerprint.clone(),
            });
            next.requests = *requests;
            next.approves.clone_from(approves);
            approvals.proposal = Some(ApprovalProposal {
                version: approvals.version + 1,
                digest: kyubi_fs::hex::encode(&Sha256::digest(credential.as_bytes())),
                changes: vec![
                    PolicyChange::AddKey {
                        person: person.into(),
                        fingerprint,
                    },
                    PolicyChange::Roles {
                        person: person.into(),
                        admin: next.admin,
                        requests: next.requests,
                        approves: next.approves.clone(),
                    },
                ],
                signed_by: Vec::new(),
                needed: 1,
                first: !approvals.enrolled,
                handed: false,
            });
            pending.person = Some(next);
            Ok(())
        }
        WriteChange::SignPolicy {} => {
            signed(view, pending, person, key, answer)?;
            let approvals = view.approvals.as_mut().ok_or(Error::Unavailable)?;
            // The simulated gateway takes it at once.
            if let Some(next) = pending.person.take() {
                approvals.people.retain(|p| p.name != next.name);
                approvals.people.push(next);
            }
            approvals.proposal = None;
            approvals.enrolled = true;
            approvals.version += 1;
            approvals.digest = Some(kyubi_fs::hex::encode(key));
            Ok(())
        }
        WriteChange::DiscardPolicy {} => {
            let approvals = view.approvals.as_mut().ok_or(Error::Unavailable)?;
            approvals.proposal = None;
            pending.person = None;
            Ok(())
        }
        WriteChange::ClearKill {} => {
            signed(view, pending, person, key, answer)?;
            let approvals = view.approvals.as_mut().ok_or(Error::Unavailable)?;
            approvals.stopped = false;
            approvals.writes_blocked = approvals.recovery_open;
            Ok(())
        }
        WriteChange::AcknowledgeRecovery {} => {
            signed(view, pending, person, key, answer)?;
            let approvals = view.approvals.as_mut().ok_or(Error::Unavailable)?;
            approvals.recovery_open = false;
            approvals.recovered_key = None;
            approvals.writes_blocked = approvals.stopped;
            Ok(())
        }
        _ => Err(Error::InvalidRequest),
    }
}
