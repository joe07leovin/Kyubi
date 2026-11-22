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
        };
        self.pend(key, caller, api::Group::Act, Work::Write { command, key })
    }
}

/// The time a command is left under: never earlier than, nor equal to, the one before, so an
/// approval left in the same millisecond as its request is still read after it.
fn left_at(now_ms: u64) -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static LAST: AtomicU64 = AtomicU64::new(0);
    let mut last = LAST.load(Ordering::SeqCst);
    loop {
        let at = now_ms.max(last.saturating_add(1));
        match LAST.compare_exchange(last, at, Ordering::SeqCst, Ordering::SeqCst) {
            Ok(_) => return at,
            Err(seen) => last = seen,
        }
    }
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
        let Work::Write { command, key } = pending.work else {
            return Err(api::Error::UnknownReview);
        };
        let inbox = self.inbox()?;
        self.submit(caller, api::Group::Act, move |me| {
            let at = left_at(u64::try_from((me.now)().get()).map_err(|_| api::Error::Unavailable)?);
            let bytes = serde_json::to_vec(&command).map_err(|_| api::Error::InvalidRequest)?;
            kyubi_fs::write_atomically(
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
