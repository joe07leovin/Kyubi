//! The gateway's side of the approval trust (hole 63): the trust records sealed in its write log
//! with the commands, the signed policy admitted at start and on every change of its file, the
//! kill switch derived from sealed records, and the digest each signature is checked over.
use crate::config::{Config, Point, PointRules as _, Roles};
use anyhow::{Result, anyhow};
use kyubi_command_contract::command::CommandRequest;
use kyubi_core::{ActorId, Record};
use kyubi_security::approval::digest::RequestFacts;
use kyubi_security::approval::policy::admit;
use kyubi_security::approval::trust::{TrustEvent, TrustRecord, TrustState};
use std::sync::{Arc, Mutex, MutexGuard};

/// The trust state, shared by the log's replay and the gateway.
pub(crate) type Trust = Arc<Mutex<TrustState>>;

/// The trust in the state, poisoned or not (every change to it is checked before it is made).
pub(crate) fn lock(trust: &Trust) -> MutexGuard<'_, TrustState> {
    match trust.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

/// The trust records, replayed with the commands and checked again as they are read.
pub(crate) struct Side(pub Trust);
impl kyubi_command::SideRecords for Side {
    fn take(&mut self, envelope: &kyubi_core::Envelope) -> Option<Result<(), &'static str>> {
        let opened = envelope.open::<TrustRecord>()?;
        Some(match opened {
            Ok(record) => lock(&self.0).apply(&record.0).map_err(|reason| {
                eprintln!(
                    "approval trust record {} does not hold: {reason}",
                    envelope.id()
                );
                "an approval trust record does not hold"
            }),
            Err(_) => Err("an approval trust record is unreadable"),
        })
    }
}

/// The record to seal for `event`.
pub(crate) fn record(event: TrustEvent) -> Result<Record> {
    Record::of(&TrustRecord(event)).map_err(|e| anyhow!("trust record does not encode: {e}"))
}

/// Who may ask for and approve writes to `point`, as the policy in force says.
pub(crate) fn roles(state: &TrustState, point: &Point) -> Roles {
    let Some(policy) = state.policy() else {
        return Roles::default();
    };
    let class = policy.class_of(&point.alias).map(|c| c.name.clone());
    let actors = |names: Vec<&String>| {
        names
            .into_iter()
            .filter_map(|n| ActorId::new(n).ok())
            .collect()
    };
    Roles {
        requesters: actors(
            policy
                .unsigned_requesters
                .iter()
                .chain(policy.people.iter().filter(|p| p.requests).map(|p| &p.name))
                .collect(),
        ),
        approvers: actors(
            policy
                .people
                .iter()
                .filter(|p| class.as_ref().is_some_and(|c| p.approves.contains(c)))
                .map(|p| &p.name)
                .collect(),
        ),
    }
}

/// The digest a person signs for `request` on `point`, under the approval policy `approval`.
pub(crate) fn subject(
    config: &Config,
    point: &Point,
    request: &CommandRequest,
    approval: &[u8; 32],
) -> [u8; 32] {
    let encoding = point
        .target(config.adapter_of(point))
        .map(|t| t.encoding.name().to_owned())
        .unwrap_or_default();
    RequestFacts {
        id: request.id().as_str(),
        target: &point.alias,
        encoding: &encoding,
        value: request.value(),
        parameters: request.parameters(),
        unit: point.unit.as_deref().unwrap_or_default(),
        by: request.context().by.as_str(),
        issued_at_ms: request.context().issued_at.get(),
        expires_at_ms: request.context().expires_at.get(),
        gateway_policy: request.context().policy.as_bytes(),
        approval_policy: approval,
    }
    .digest()
}

/// The policy file's version, when it is not the sealed one: the event to seal if it is
/// exactly the next valid version, else the reason it is refused. `None` when the file holds the
/// sealed version.
pub(crate) fn next_policy(
    state: &TrustState,
    config: &Config,
    limit: std::num::NonZeroUsize,
    now_ms: i64,
) -> Option<Result<TrustEvent>> {
    let signed = match config.approval(limit) {
        Ok(signed) => signed,
        Err(error) => return Some(Err(error)),
    };
    match signed.policy.digest() {
        Ok(digest) if state.policy_digest() == Some(digest) => return None,
        Ok(_) => {}
        Err(error) => return Some(Err(error.into())),
    }
    Some(
        admit(
            state.head(),
            &signed,
            state.counters(),
            state.last_recovery_ms(),
            now_ms,
        )
        .map(|admitted| TrustEvent::Policy {
            signed,
            admission: admitted.admission,
            at_ms: now_ms,
        })
        .map_err(anyhow::Error::from),
    )
}

/// Every point must be in a class of the policy: a point nobody may approve is a fault.
pub(crate) fn covered(state: &TrustState, config: &Config) -> Result<()> {
    let policy = state
        .policy()
        .ok_or_else(|| anyhow!("no signed approval policy is sealed"))?;
    for point in &config.points {
        if policy.class_of(&point.alias).is_none() {
            return Err(anyhow!(
                "point {} is in no class of the signed approval policy, so nobody could approve it",
                point.alias
            ));
        }
    }
    Ok(())
}

/// What a person or screen sees of the kill switch, printed whenever it changes.
pub(crate) fn kill_line(state: &TrustState) -> String {
    serde_json::json!({
        "kill": if state.kill_engaged() { "engaged" } else { "clear" },
        "record": state.engaged().map(|d| kyubi_fs::hex::encode(&d)),
        "clearers": state.clearers(),
        "recoveryOpen": state.recovery_open(),
    })
    .to_string()
}

/// The engage event for `by` through `source`, when the switch is not engaged by a record now.
pub(crate) fn engage(
    state: &TrustState,
    by: &str,
    source: &str,
    now_ms: i64,
) -> Option<TrustEvent> {
    (state.engaged().is_none()).then(|| TrustEvent::KillEngaged {
        by: by.to_owned(),
        source: source.to_owned(),
        at_ms: now_ms,
    })
}
