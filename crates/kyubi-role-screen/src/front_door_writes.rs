//! Writes behind the front door's writes port: a person asks for a value on a writable point,
//! or approves or refuses a waiting request, each signed with their own security key. The
//! front door only hands the signed command to the write gateway, through its inbox folder
//! (`write_inbox`, Kyubi's own); the gateway checks the signature against the signed approval
//! policy it sealed, checks every limit, seals the outcome and sends at most once. A change
//! names the gateway policy the person saw; a changed policy is refused.
//!
//! Who may ask and approve, and with which keys, is the signed approval policy's, read from the
//! gateway's sealed write log (approvals); this file never reads a list of people.
use super::approvals::{Leave, key_signature, sealed_subject, verify};
use super::{Ports, Work, gateway_declared};
use async_trait::async_trait;
use base64::Engine as _;
use kyubi_adapter_contract::adapter_write::{Assertion, InboxCommand};
use kyubi_engine_api as api;
use kyubi_security::approval::digest::{Purpose, RequestFacts, challenge};
use sha2::{Digest as _, Sha256};
use std::path::PathBuf;

impl Ports {
    /// The gateway's inbox folder, or `Unsupported` when the screens settings name none.
    fn inbox(&self) -> Result<PathBuf, api::Error> {
        let named = self.screens.write_inbox.trim();
        if named.is_empty() {
            return Err(api::Error::Unsupported);
        }
        Ok(super::beside(&self.config, named))
    }

    pub(super) fn write_review_now(
        &self,
        caller: &api::Caller,
        change: api::WriteChangeRequest,
    ) -> Result<api::ReviewResult, api::Error> {
        let person = caller.person.as_ref().ok_or(api::Error::Unauthorized)?;
        self.inbox()?;
        let now = (self.now)().get();
        let mut hasher = Sha256::new();
        hasher.update(person.as_str().as_bytes());
        hasher.update(serde_json::to_vec(&change).map_err(|_| api::Error::InvalidRequest)?);
        hasher.update(now.to_be_bytes());
        let key: [u8; 32] = hasher.finalize().into();
        if !matches!(
            change.change,
            api::WriteChange::Request { .. }
                | api::WriteChange::Approve { .. }
                | api::WriteChange::Refuse { .. }
        ) {
            if change.candidate.id.as_str() != "approvals" {
                return Err(api::Error::InvalidRequest);
            }
            return self.approvals_review(caller, person.as_str(), &change, key);
        }
        let (_, declared) =
            gateway_declared(&self.config, &self.screens).ok_or(api::Error::Unsupported)?;
        let policy = kyubi_config::gateway::current_policy(&declared.write_dir)
            .ok_or(api::Error::Unavailable)?;
        if change.candidate.digest.0.to_string() != policy {
            return Err(api::Error::Conflict);
        }
        let gateway_policy: [u8; 32] = kyubi_fs::hex::decode(&policy)
            .and_then(|b| b.try_into().ok())
            .ok_or(api::Error::Unavailable)?;
        let (command, signing, sign) = self.with_trust(|writes, trust| {
            let head = trust.head().ok_or(api::Error::Unavailable)?;
            let me = head
                .policy
                .person(person.as_str())
                .ok_or(api::Error::Forbidden)?;
            if me.keys.is_empty() {
                return Err(api::Reason::NoSecurityKey.into());
            }
            let keys: Vec<String> = me.keys.iter().map(|k| k.credential.clone()).collect();
            let site = head.policy.site.hostname.clone();
            match &change.change {
                api::WriteChange::Request {
                    point,
                    value,
                    reason,
                    replace,
                } => {
                    if !me.requests {
                        return Err(api::Error::Forbidden);
                    }
                    let found = declared
                        .points
                        .iter()
                        .find(|p| &p.alias == point && change.candidate.id.as_str() == point)
                        .ok_or(api::Error::NotFound)?;
                    let encoding = kyubi_core::PayloadEncoding::from_name(&found.datatype)
                        .filter(|e| *e != kyubi_core::PayloadEncoding::Json)
                        .ok_or(api::Error::InvalidRequest)?;
                    let value = value.0;
                    // The sealed form of the value: what the key signs and the gateway seals.
                    let raw = kyubi_command_contract::command::value::from_number(encoding, value)
                        .ok_or(api::Error::InvalidRequest)?;
                    let reason = reason.trim();
                    if reason.is_empty()
                        || reason.len() > 256
                        || reason.chars().any(char::is_control)
                    {
                        return Err(api::Error::InvalidRequest);
                    }
                    // The id is the review's own: the same change reviewed twice is two requests,
                    // the same file handed over twice is one.
                    let id: String = format!("w{now}-{}", kyubi_fs::hex::encode(&key[..6]));
                    let expires = now.saturating_add(i64::from(found.ttl_ms));
                    let unit = found.unit.clone().unwrap_or_default();
                    let subject = RequestFacts {
                        id: &id,
                        target: &found.alias,
                        encoding: encoding.name(),
                        value: raw,
                        parameters: &[],
                        unit: &unit,
                        by: person.as_str(),
                        issued_at_ms: now,
                        expires_at_ms: expires,
                        gateway_policy: &gateway_policy,
                        approval_policy: &head.digest,
                    }
                    .digest();
                    Ok((
                        InboxCommand {
                            actor: person.as_str().to_owned(),
                            action: "request".into(),
                            body: serde_json::json!({
                                "id": id, "target": found.alias, "value": value,
                                "issued_at_ms": now, "expires_at_ms": expires,
                                "policy_digest": policy, "reason": reason, "replace": replace,
                            }),
                            assertion: None,
                        },
                        api::Signing {
                            challenge: b64(&challenge(Purpose::Request, &subject)),
                            site,
                            keys,
                            register: None,
                            what: api::Signed::Write {
                                action: api::WriteAction::Request,
                                point: found.alias.clone(),
                                value: value.into(),
                                unit: found.unit.clone(),
                                by: person.as_str().to_owned(),
                                expires_at_ms: expires,
                            },
                            digest: kyubi_fs::hex::encode(&subject),
                        },
                        (Purpose::Request, subject, head.digest),
                    ))
                }
                api::WriteChange::Approve { id } | api::WriteChange::Refuse { id } => {
                    if change.candidate.id.as_str() != id || id.is_empty() || id.len() > 128 {
                        return Err(api::Error::InvalidRequest);
                    }
                    let (purpose, action, word) =
                        if matches!(change.change, api::WriteChange::Approve { .. }) {
                            (Purpose::Approve, "approve", api::WriteAction::Approve)
                        } else {
                            (Purpose::Refuse, "refuse", api::WriteAction::Refuse)
                        };
                    let waiting = writes
                        .waiting(now)
                        .into_iter()
                        .find(|w| &w.id == id)
                        .ok_or(api::Error::NotFound)?;
                    let point = declared
                        .points
                        .iter()
                        .find(|p| p.device == waiting.source && p.address == waiting.address)
                        .ok_or(api::Error::NotFound)?;
                    let class = head
                        .policy
                        .class_of(&point.alias)
                        .ok_or(api::Error::Forbidden)?;
                    // Never the requester, and only for a class the policy lets them decide.
                    if !me.approves.contains(&class.name) || waiting.by == person.as_str() {
                        return Err(api::Error::Forbidden);
                    }
                    let subject = sealed_subject(
                        &waiting.sealed,
                        &point.alias,
                        point.unit.as_deref().unwrap_or_default(),
                        &head.digest,
                    );
                    Ok((
                        InboxCommand {
                            actor: person.as_str().to_owned(),
                            action: action.into(),
                            body: serde_json::json!({"id": id, "policy_digest": policy}),
                            assertion: None,
                        },
                        api::Signing {
                            challenge: b64(&challenge(purpose, &subject)),
                            site,
                            keys,
                            register: None,
                            what: api::Signed::Write {
                                action: word,
                                point: point.alias.clone(),
                                value: waiting.value.into(),
                                unit: point.unit.clone(),
                                by: waiting.by.clone(),
                                expires_at_ms: waiting.expires_ms,
                            },
                            digest: kyubi_fs::hex::encode(&subject),
                        },
                        (purpose, subject, head.digest),
                    ))
                }
                _ => Err(api::Error::InvalidRequest),
            }
        })?;
        let command_id = command.body["id"].as_str().map(str::to_owned);
        let mut reviewed =
            self.pend(key, caller, api::Group::Act, Work::Write { command, sign })?;
        if let api::ReviewResult::Ready(review) = &mut reviewed {
            review.command_id = command_id;
            review.signing = Some(Box::new(signing));
        }
        Ok(reviewed)
    }
}

fn b64(bytes: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

/// The time a command is left under: after every command still waiting in the inbox (read
/// from the inbox itself, so it holds across a restart of this program and a step back of the
/// clock), and never before `now_ms`. An approval is therefore always read after the request it
/// names when both wait; once the gateway took a request, the order no longer matters.
fn left_at(inbox: &std::path::Path, now_ms: u64) -> u64 {
    let latest = std::fs::read_dir(inbox)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name();
            let name = name.to_str()?;
            name.strip_suffix(".json")?
                .split_once('-')?
                .0
                .parse::<u64>()
                .ok()
        })
        .max();
    latest.map_or(now_ms, |at| now_ms.max(at.saturating_add(1)))
}

/// One command left at a time, so two left together cannot take the same time.
static LEAVING: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Leave `command` in the gateway's inbox under the review's `key`.
fn leave(
    me: &Ports,
    inbox: &std::path::Path,
    command: &InboxCommand,
    key: &[u8; 32],
) -> Result<(), api::Error> {
    let _one = LEAVING.lock().map_err(|_| api::Error::Unavailable)?;
    let at = left_at(
        inbox,
        u64::try_from((me.now)().get()).map_err(|_| api::Error::Unavailable)?,
    );
    let bytes = serde_json::to_vec(command).map_err(|_| api::Error::InvalidRequest)?;
    kyubi_fs::save(
        &inbox.join(InboxCommand::file_name(
            at,
            &kyubi_fs::hex::encode(&key[..8]),
        )),
        &bytes,
    )
    .map_err(|_| api::Error::Unavailable)
}

#[async_trait]
impl api::Writes for Ports {
    async fn review(
        &self,
        caller: &api::Caller,
        change: api::WriteChangeRequest,
    ) -> Result<api::ReviewResult, api::Error> {
        let me = self.me.upgrade().ok_or(api::Error::Unavailable)?;
        let caller = caller.clone();
        tokio::task::spawn_blocking(move || me.write_review_now(&caller, change))
            .await
            .map_err(|_| api::Error::Unavailable)?
    }

    async fn apply(
        &self,
        caller: &api::Caller,
        reviewed: api::Apply,
    ) -> Result<api::JobHandle, api::Error> {
        let pending = self.take(caller, &reviewed, api::Group::Act)?;
        let key = *reviewed.digest.0.as_bytes();
        let inbox = self.inbox()?;
        let person = caller
            .person
            .as_ref()
            .ok_or(api::Error::Unauthorized)?
            .as_str()
            .to_owned();
        // The signature is checked now against the sealed policy (a wrong key is told at once);
        // the gateway checks it again before it counts.
        let command = match pending.work {
            Work::Write {
                mut command,
                sign: (purpose, subject, approval),
                ..
            } => {
                let signature = key_signature(reviewed.signature.as_ref())?;
                self.with_trust(|_, trust| {
                    let head = trust.head().ok_or(api::Error::Unavailable)?;
                    if head.digest != approval {
                        return Err(api::Error::Conflict);
                    }
                    verify(trust, &head.policy, &person, &signature, purpose, &subject)
                })?;
                command.assertion = Some(Assertion::Key(signature));
                Some(command)
            }
            Work::Approvals(step) => {
                let me = self.me.upgrade().ok_or(api::Error::Unavailable)?;
                let caller = caller.clone();
                let answer = reviewed.signature.clone();
                let left = tokio::task::spawn_blocking(move || {
                    me.approvals_apply(&caller, step, answer.as_ref())
                })
                .await
                .map_err(|_| api::Error::Unavailable)??;
                match left {
                    Leave::Command(command) => Some(command),
                    Leave::Nothing => None,
                }
            }
            _ => return Err(api::Error::UnknownReview),
        };
        self.submit(caller, api::Group::Act, move |me| match &command {
            Some(command) => leave(me, &inbox, command, &key),
            None => Ok(()),
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn a_command_is_left_after_every_waiting_one_even_after_a_restart_or_a_clock_step() {
        let dir = tempfile::tempdir().unwrap();
        // An empty inbox: the clock.
        assert_eq!(left_at(dir.path(), 1_000), 1_000);
        // A request waits, left at 5_000; the clock has since stepped back (or this program
        // restarted with nothing remembered): the approval still goes after it.
        std::fs::write(
            dir.path().join(InboxCommand::file_name(5_000, "req")),
            b"{}",
        )
        .unwrap();
        assert_eq!(left_at(dir.path(), 1_000), 5_001);
        // The clock ahead of the inbox: the clock.
        assert_eq!(left_at(dir.path(), 9_000), 9_000);
        // Other files are not commands and do not count.
        std::fs::write(dir.path().join("notes.txt"), b"x").unwrap();
        std::fs::create_dir(dir.path().join("refused")).unwrap();
        assert_eq!(left_at(dir.path(), 1_000), 5_001);
        // A missing inbox: the clock.
        assert_eq!(left_at(&dir.path().join("gone"), 7), 7);
    }
}
