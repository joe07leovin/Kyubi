//! Writes behind the front door's writes port: a person asks for a value on a writable point,
//! or approves or refuses a waiting request. The front door only hands the command to the write
//! gateway, through its inbox folder (`write_inbox`, Kyubi's own); the gateway checks every
//! limit, seals the outcome and sends at most once. A change names the gateway policy the
//! person saw; a changed policy is refused.
use super::{Ports, Work, gateway_declared};
use async_trait::async_trait;
use kyubi_adapter_contract::adapter_write::InboxCommand;
use kyubi_engine_api as api;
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
        let (_, declared) =
            gateway_declared(&self.config, &self.screens).ok_or(api::Error::Unsupported)?;
        let policy = kyubi_config::gateway::current_policy(&declared.write_dir)
            .ok_or(api::Error::Unavailable)?;
        if change.candidate.digest.0.to_string() != policy {
            return Err(api::Error::Conflict);
        }
        let now = (self.now)().get();
        let mut hasher = Sha256::new();
        hasher.update(person.as_str().as_bytes());
        hasher.update(serde_json::to_vec(&change).map_err(|_| api::Error::InvalidRequest)?);
        hasher.update(now.to_be_bytes());
        let key: [u8; 32] = hasher.finalize().into();
        let named = |list: &[String]| list.iter().any(|p| p == person.as_str());
        let (action, body) = match &change.change {
            api::WriteChange::Request {
                point,
                value,
                reason,
                replace,
            } => {
                if !named(&declared.requesters) {
                    return Err(api::Error::Forbidden);
                }
                let found = declared
                    .points
                    .iter()
                    .find(|p| &p.alias == point && change.candidate.id.as_str() == point)
                    .ok_or(api::Error::NotFound)?;
                // Whether it fits the point's datatype is the gateway's to decide (and seal).
                let value = value.0;
                if !value.is_finite() {
                    return Err(api::Error::InvalidRequest);
                }
                let reason = reason.trim();
                if reason.is_empty() || reason.len() > 256 || reason.chars().any(char::is_control) {
                    return Err(api::Error::InvalidRequest);
                }
                // The id is the review's own: the same change reviewed twice is two requests,
                // the same file handed over twice is one.
                let id: String = format!("w{now}-{}", kyubi_fs::hex::encode(&key[..6]));
                (
                    "request",
                    serde_json::json!({
                        "id": id, "target": found.alias, "value": value,
                        "issued_at_ms": now,
                        "expires_at_ms": now.saturating_add(i64::from(found.ttl_ms)),
                        "policy_digest": policy, "reason": reason, "replace": replace,
                    }),
                )
            }
            api::WriteChange::Approve { id } | api::WriteChange::Refuse { id } => {
                if !named(&declared.approvers) {
                    return Err(api::Error::Forbidden);
                }
                if change.candidate.id.as_str() != id || id.is_empty() || id.len() > 128 {
                    return Err(api::Error::InvalidRequest);
                }
                let action = if matches!(change.change, api::WriteChange::Approve { .. }) {
                    "approve"
                } else {
                    "refuse"
                };
                (
                    action,
                    serde_json::json!({"id": id, "policy_digest": policy}),
                )
            }
        };
        let command = InboxCommand {
            actor: person.as_str().to_owned(),
            action: action.into(),
            body,
            assertion: None,
        };
        let command_id = command.body["id"].as_str().map(str::to_owned);
        let mut reviewed = self.pend(key, caller, api::Group::Act, Work::Write { command, key })?;
        if let api::ReviewResult::Ready(review) = &mut reviewed {
            review.command_id = command_id;
        }
        Ok(reviewed)
    }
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
        let Work::Write { command, key } = pending.work else {
            return Err(api::Error::UnknownReview);
        };
        let inbox = self.inbox()?;
        self.submit(caller, api::Group::Act, move |me| {
            let _one = LEAVING.lock().map_err(|_| api::Error::Unavailable)?;
            let at = left_at(
                &inbox,
                u64::try_from((me.now)().get()).map_err(|_| api::Error::Unavailable)?,
            );
            let bytes = serde_json::to_vec(&command).map_err(|_| api::Error::InvalidRequest)?;
            kyubi_fs::save(
                &inbox.join(InboxCommand::file_name(
                    at,
                    &kyubi_fs::hex::encode(&key[..8]),
                )),
                &bytes,
            )
            .map_err(|_| api::Error::Unavailable)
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
