//! The gateway's side of the approval trust (hole 63): the trust records sealed in its write log
//! with the commands, the signed policy admitted at start and on every change of its file, the
//! kill switch derived from sealed records, and the digest each signature is checked over.
use crate::config::{Config, Point, PointRules as _, Roles};
use anyhow::{Result, anyhow};
use kyubi_command_contract::command::{CommandRequest, identity_valid};
use kyubi_command_contract::request_digest::RequestFacts;
use kyubi_core::{ActorId, Record};
use kyubi_security::approval::digest::Purpose;
use kyubi_security::approval::policy::ApprovalPolicy;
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

/// The digest a person signs for a sealed request under an approval policy, and the point's
/// alias; `None` when the request's target is no point of this gateway.
pub(crate) type SubjectOf =
    Arc<dyn Fn(&CommandRequest, &[u8; 32]) -> Option<(String, [u8; 32])> + Send + Sync>;

/// [`SubjectOf`] from the gateway's configuration.
pub(crate) fn subject_of(config: Arc<Config>) -> SubjectOf {
    Arc::new(move |request, approval| {
        let point = config.points.iter().find(|p| {
            p.target(config.adapter_of(p))
                .is_ok_and(|t| &t == request.target())
        })?;
        Some((point.alias.clone(), subject(point, request, approval)))
    })
}

/// The trust records, replayed with the commands and checked again as they are read. A record
/// is checked against the state right before it is sealed (under the coordinator), so what is
/// sealed holds; one that still fails as it is read back is quarantined with its reason and
/// the gateway goes on (see [`TrustState::quarantine`]).
pub(crate) struct Side {
    pub(crate) trust: Trust,
    pub(crate) subject: SubjectOf,
}

impl Side {
    /// An approval or a refusal belongs to the request sealed under its id: the digest it
    /// signs is computed again from that request and the policy in force, and the point is the
    /// request's, so a signature cannot be moved onto another command or point.
    fn bound(
        &self,
        state: &TrustState,
        event: &TrustEvent,
        sealed: &dyn kyubi_command::SealedRequests,
    ) -> std::result::Result<(), String> {
        let TrustEvent::Signed {
            command,
            target,
            purpose,
            subject,
            ..
        } = event
        else {
            return Ok(());
        };
        if purpose == Purpose::Request.name() {
            // Sealed before its request: the gateway computed it from that request just now.
            return Ok(());
        }
        let request = sealed
            .request(command)
            .ok_or_else(|| format!("{command} is not a sealed request"))?;
        let approval = state
            .policy_digest()
            .ok_or("no approval policy is sealed")?;
        let (alias, expected) = (self.subject)(request, &approval)
            .ok_or_else(|| format!("{command} names no point of this gateway"))?;
        if alias != *target || kyubi_fs::hex::encode(&expected) != *subject {
            return Err(format!(
                "the signature is not over {command} as sealed under the policy in force"
            ));
        }
        Ok(())
    }
}

impl kyubi_command::SideRecords for Side {
    fn admits(
        &self,
        record: &Record,
        sealed: &dyn kyubi_command::SealedRequests,
    ) -> Option<std::result::Result<(), String>> {
        let opened = record.open::<TrustRecord>()?;
        Some(match opened {
            Ok(record) => {
                let state = lock(&self.trust);
                self.bound(&state, &record.0, sealed)
                    .and_then(|()| state.admits_with(&record.0, &|c| sealed.open(c)))
            }
            Err(_) => Err("an approval trust record does not encode".into()),
        })
    }

    fn take(
        &mut self,
        envelope: &kyubi_core::Envelope,
        sealed: &dyn kyubi_command::SealedRequests,
    ) -> Option<std::result::Result<(), &'static str>> {
        let opened = envelope.open::<TrustRecord>()?;
        let position = envelope.id().get();
        let mut state = lock(&self.trust);
        let failed = match &opened {
            Ok(record) => self
                .bound(&state, &record.0, sealed)
                .and_then(|()| state.apply_with(&record.0, position, &|c| sealed.open(c)))
                .err(),
            Err(_) => Some("unreadable".to_owned()),
        };
        if let Some(reason) = failed {
            eprintln!("approval trust record {position} does not hold and is set aside: {reason}");
            state.quarantine(position, opened.as_ref().ok().map(|r| &r.0), &reason);
        }
        Some(Ok(()))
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

/// The digest a person signs for `request` on `point`, under the approval policy `approval`:
/// the command contract's one builder, the same the front door shows.
pub(crate) fn subject(point: &Point, request: &CommandRequest, approval: &[u8; 32]) -> [u8; 32] {
    RequestFacts::sealed(
        request,
        &point.alias,
        point.unit.as_deref().unwrap_or_default(),
        approval,
    )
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
    if let Err(error) = names_valid(&signed.policy) {
        return Some(Err(error));
    }
    Some(
        state
            .admit_next(&signed, now_ms)
            .map(|admitted| TrustEvent::Policy {
                signed,
                admission: admitted.admission,
                at_ms: now_ms,
            })
            .map_err(anyhow::Error::from),
    )
}

/// Every name in the policy must be one a command review takes, or that person could never act.
fn names_valid(policy: &ApprovalPolicy) -> Result<()> {
    match policy
        .people
        .iter()
        .map(|p| &p.name)
        .chain(&policy.unsigned_requesters)
        .find(|n| ActorId::new(n.as_str()).map_or(true, |a| !identity_valid(&a)))
    {
        Some(bad) => Err(anyhow!(
            "the approval policy names {bad:?}, which is not an actor name (1 to 128 bytes, no control characters)"
        )),
        None => Ok(()),
    }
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
        // Who writes the point is the signed policy's to say (write-ownership.md, 8).
        if policy.owner_of(&point.alias).is_none() {
            return Err(anyhow!(
                "point {} names no owner in the signed approval policy (Kyubi, another writer, or a handshake)",
                point.alias
            ));
        }
    }
    Ok(())
}

/// Who owns which point now, printed whenever it changes: the holds with both values, when and
/// where the other value was read, the releases signed so far, and the highest generation this
/// log wrote under (hole 31).
pub(crate) fn ownership_line(state: &TrustState) -> String {
    let ownership = state.ownership();
    serde_json::json!({
        "ownership": {
            "highestGeneration": ownership.highest_tenure(),
            "holds": ownership.holds().collect::<Vec<_>>(),
            "commissioned": ownership.commissions().collect::<std::collections::BTreeMap<_, _>>(),
        }
    })
    .to_string()
}

/// What a person or screen sees of the kill switch, printed whenever it changes.
pub(crate) fn kill_line(state: &TrustState) -> String {
    let (quarantined, last) = state.quarantined();
    serde_json::json!({
        "kill": if state.kill_engaged() { "engaged" } else { "clear" },
        "record": state.engaged().map(|d| kyubi_fs::hex::encode(&d)),
        "clearers": state.clearers(),
        "recoveryOpen": state.recovery_open(),
        "recoveredKey": state.recovered_fingerprint(),
        "writesBlocked": state.writes_blocked(),
        "quarantined": quarantined,
        "lastQuarantine": last,
        "broken": state.broken(),
    })
    .to_string()
}

/// The file in the gateway's policy archive (`<write_dir>.policies`, beside the write log, not
/// in it) pinning the admin keys the first approval policy was trusted with.
const ROOT_PIN: &str = "approval-root";

/// Trust on first use happens once per gateway, not once per write log: the first policy's
/// admin fingerprints are pinned outside the log, a fresh log's first version is refused while
/// a pin exists, and a log whose first policy was trusted with other keys is refused. Writes
/// the pin when the log has a first policy and no pin exists yet.
///
/// # Errors
/// The refusal in words, or the pin cannot be read or written.
pub(crate) fn pinned_root(
    directory: &std::path::Path,
    state: &TrustState,
    limit: std::num::NonZeroUsize,
) -> Result<()> {
    let path = directory.join(ROOT_PIN);
    let pinned: Option<Vec<String>> = match kyubi_fs::read_bounded(&path, limit) {
        Ok(bytes) => Some(
            serde_json::from_slice(&bytes)
                .map_err(|_| anyhow!("the approval root pin {} is unreadable", path.display()))?,
        ),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(anyhow!("approval root pin {}: {e}", path.display())),
    };
    match (pinned, state.head()) {
        (Some(_), None) => Err(anyhow!(
            "this gateway's approval root is pinned in {} but its write log holds no policy: a fresh first policy is not trusted again; restore the write log, or remove the pin deliberately",
            path.display()
        )),
        (Some(pin), Some(_)) if pin != state.root_fingerprints() => Err(anyhow!(
            "the write log's first approval policy was trusted with other admin keys than the ones pinned in {}",
            path.display()
        )),
        (Some(_), Some(_)) | (None, None) => Ok(()),
        (None, Some(_)) => {
            std::fs::create_dir_all(directory)?;
            kyubi_fs::save(&path, &serde_json::to_vec(state.root_fingerprints())?)?;
            kyubi_fs::sync_dir(directory)?;
            Ok(())
        }
    }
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

#[cfg(test)]
#[allow(clippy::unwrap_used)]
pub(crate) mod tests {
    //! Hole 63 review: what is checked is what is sealed, a record that fails replay is set
    //! aside, and a signature belongs to the command it was made for.
    use super::*;
    use kyubi_adapter_contract::adapter_write::Assertion;
    use kyubi_command::{CommandCoordinator, CoordinatorError, LedgerLimits};
    use kyubi_command_contract::testing as f;
    use kyubi_core::LogStore as _;
    use kyubi_core::testing::InMemoryLogStore;
    use kyubi_security::approval::digest::clear_kill;
    use kyubi_security::approval::policy::{Person, Recovery, SignedPolicy, TargetClass};
    use kyubi_security::approval::testing::{SoftKey, limits, sign_policy, site};
    use kyubi_security::approval::trust::engaged_digest;

    pub(crate) type Store = InMemoryLogStore;

    /// The digest for a fixture request: every request is on point `speed`.
    pub(crate) fn fixture_subject() -> SubjectOf {
        Arc::new(|request: &CommandRequest, approval: &[u8; 32]| {
            Some((
                "speed".to_owned(),
                RequestFacts::sealed(request, "speed", "", approval).digest(),
            ))
        })
    }

    /// Admin `root`; `operator-b` approves class `pumps` (point `speed`) with `key`.
    pub(crate) fn first(root: &SoftKey, key: &SoftKey) -> ApprovalPolicy {
        let person = |name: &str, key: &SoftKey, admin: bool, approves: Vec<String>| Person {
            name: name.into(),
            keys: vec![key.key()],
            admin,
            requests: false,
            approves,
        };
        ApprovalPolicy {
            version: 1,
            previous: kyubi_fs::hex::encode(&[0; 32]),
            site: site(),
            people: vec![
                person("root", root, true, vec![]),
                person("operator-b", key, false, vec!["pumps".into()]),
                person("cy", &SoftKey::es256("cy"), false, vec!["pumps".into()]),
            ],
            quorum: 1,
            classes: vec![TargetClass {
                name: "pumps".into(),
                targets: vec!["speed".into()],
                approvers: 1,
                weaker_tier: false,
            }],
            owners: vec![kyubi_security::approval::policy::PointOwner {
                target: "speed".into(),
                owner: kyubi_security::approval::policy::Owner::Kyubi,
                behaviours: Vec::new(),
            }],
            unsigned_requesters: vec!["consumer-a".into()],
            kill_clear_approvals: 1,
            recovery: Recovery {
                public: kyubi_fs::hex::encode(&[4; 32]),
                salt: kyubi_fs::hex::encode(b"walk"),
                rounds: 1,
                min_interval_ms: 60_000,
            },
            front_door: None,
            limits: limits(),
        }
    }

    pub(crate) fn policy_event(state: &TrustState, signed: SignedPolicy) -> TrustEvent {
        let admitted = state.admit_next(&signed, 1).unwrap();
        TrustEvent::Policy {
            signed,
            admission: admitted.admission,
            at_ms: 1,
        }
    }

    pub(crate) async fn open(store: Store) -> (CommandCoordinator<Store>, Trust) {
        let trust: Trust = Arc::new(std::sync::Mutex::new(
            kyubi_security::approval::testing::trust_state(),
        ));
        let coordinator = CommandCoordinator::open_with(
            store,
            LedgerLimits::new(16).unwrap(),
            Some(Box::new(Side {
                trust: trust.clone(),
                subject: fixture_subject(),
            })),
        )
        .await
        .unwrap();
        (coordinator, trust)
    }

    /// A log with the first policy sealed by `root`, and the next version (not signed yet).
    pub(crate) async fn sealed(
        root: &SoftKey,
        key: &SoftKey,
    ) -> (CommandCoordinator<Store>, Trust, ApprovalPolicy) {
        let (mut coordinator, trust) = open(Store::new(f::log())).await;
        let v1 = first(root, key);
        let event = policy_event(&lock(&trust), sign_policy(v1.clone(), &[root]));
        coordinator.seal(record(event).unwrap()).await.unwrap();
        let digest = lock(&trust).policy_digest().unwrap();
        let mut v2 = v1;
        v2.version = 2;
        v2.previous = kyubi_fs::hex::encode(&digest);
        (coordinator, trust, v2)
    }

    pub(crate) async fn seal_next(
        coordinator: &mut CommandCoordinator<Store>,
        trust: &Trust,
        next: ApprovalPolicy,
        root: &SoftKey,
    ) {
        let event = policy_event(&lock(trust), sign_policy(next, &[root]));
        coordinator.seal(record(event).unwrap()).await.unwrap();
    }

    fn approval(trust: &Trust, key: &SoftKey, request: &CommandRequest) -> TrustEvent {
        let state = lock(trust);
        let (alias, subject) = fixture_subject()(request, &state.policy_digest().unwrap()).unwrap();
        state
            .signed(
                request.id().as_str(),
                &alias,
                Purpose::Approve,
                &subject,
                Assertion::Key(key.sign(&site(), Purpose::Approve, &subject)),
                5,
            )
            .unwrap()
    }

    #[tokio::test]
    async fn a_policy_saved_between_check_and_seal_refuses_the_approval_and_the_restart_replays() {
        let (root, key) = (SoftKey::es256("root"), SoftKey::es256("operator-b"));
        let (mut coordinator, trust, mut v2) = sealed(&root, &key).await;
        let request = f::request("w-1");
        coordinator.submit(request.clone()).await.unwrap();
        // Checked under v1 (as the intake checks it, before the seal)...
        let checked = approval(&trust, &key, &request);
        // ...then a policy save takes the approver's role away before the seal.
        v2.people[1].approves.clear();
        seal_next(&mut coordinator, &trust, v2, &root).await;
        let refused = coordinator.seal(record(checked).unwrap()).await;
        assert!(
            matches!(refused, Err(CoordinatorError::Refused(_))),
            "{refused:?}"
        );
        // Nothing appended, the coordinator goes on, and a restart replays every record.
        assert!(lock(&trust).signers("w-1").is_empty());
        coordinator.submit(f::request("w-2")).await.unwrap();
        let (_, trust) = open(coordinator.into_store()).await;
        assert_eq!(lock(&trust).quarantined().0, 0);
        assert_eq!(lock(&trust).policy().unwrap().version, 2);
    }

    #[tokio::test]
    async fn a_policy_saved_between_check_and_seal_refuses_the_clear_and_the_restart_replays() {
        let (root, key) = (SoftKey::es256("root"), SoftKey::es256("operator-b"));
        let (mut coordinator, trust, v2) = sealed(&root, &key).await;
        let engage = TrustEvent::KillEngaged {
            by: "kyubi".into(),
            source: "first start".into(),
            at_ms: 2,
        };
        coordinator.seal(record(engage).unwrap()).await.unwrap();
        let (engaged, policy) = {
            let state = lock(&trust);
            (state.engaged().unwrap(), state.policy_digest().unwrap())
        };
        let clear = TrustEvent::KillClearSigned {
            engaged: kyubi_fs::hex::encode(&engaged),
            signature: root.sign(&site(), Purpose::ClearKill, &clear_kill(&engaged, &policy)),
            person: "root".into(),
            at_ms: 3,
        };
        lock(&trust).admits(&clear).unwrap();
        seal_next(&mut coordinator, &trust, v2, &root).await;
        let refused = coordinator.seal(record(clear).unwrap()).await;
        assert!(
            matches!(refused, Err(CoordinatorError::Refused(_))),
            "{refused:?}"
        );
        let (_, trust) = open(coordinator.into_store()).await;
        assert_eq!(lock(&trust).quarantined().0, 0);
        assert!(lock(&trust).kill_engaged());
    }

    #[tokio::test]
    async fn a_record_that_fails_replay_is_set_aside_and_the_gateway_still_opens() {
        let (root, key) = (SoftKey::es256("root"), SoftKey::es256("operator-b"));
        let (mut coordinator, trust, mut v2) = sealed(&root, &key).await;
        let request = f::request("w-1");
        coordinator.submit(request.clone()).await.unwrap();
        let checked = approval(&trust, &key, &request);
        v2.people[1].approves.clear();
        seal_next(&mut coordinator, &trust, v2, &root).await;
        // The record sealed anyway (as the unchecked seal did): the log holds a bad record.
        let mut store = coordinator.into_store();
        store.append(vec![record(checked).unwrap()]).await.unwrap();
        let (mut coordinator, trust) = open(store).await;
        {
            let state = lock(&trust);
            assert_eq!(state.quarantined().0, 1, "set aside with its reason");
            assert!(state.signers("w-1").is_empty(), "it does not count");
            assert!(state.broken().is_none(), "only its command is affected");
        }
        // The gateway goes on: the next record seals.
        coordinator.submit(f::request("w-2")).await.unwrap();
        // A policy record that fails replay leaves writes blocked, the gateway still opens.
        let mut store = coordinator.into_store();
        let mut stale = first(&root, &key);
        stale.version = 3;
        stale.previous = kyubi_fs::hex::encode(&[9; 32]);
        store
            .append(vec![
                record(TrustEvent::Policy {
                    signed: sign_policy(stale, &[&root]),
                    admission: kyubi_security::approval::policy::Admission::Quorum,
                    at_ms: 4,
                })
                .unwrap(),
            ])
            .await
            .unwrap();
        let (_, trust) = open(store).await;
        assert!(lock(&trust).broken().is_some());
        assert!(lock(&trust).writes_blocked());
    }

    #[tokio::test]
    async fn an_approval_cannot_be_moved_onto_another_command() {
        // A key that keeps no counter: the same signature verifies wherever it is put.
        let (root, key) = (
            SoftKey::es256("root"),
            SoftKey::es256("operator-b").without_counter(),
        );
        let (mut coordinator, trust, _) = sealed(&root, &key).await;
        let (one, two) = (f::request("w-1"), f::request("w-2"));
        coordinator.submit(one.clone()).await.unwrap();
        coordinator.submit(two.clone()).await.unwrap();
        let mut moved = approval(&trust, &key, &one);
        if let TrustEvent::Signed { command, .. } = &mut moved {
            *command = "w-2".into();
        }
        // Without the binding the trust alone would take it: the signature is good.
        lock(&trust).admits(&moved).unwrap();
        let refused = coordinator.seal(record(moved.clone()).unwrap()).await;
        assert!(
            matches!(&refused, Err(CoordinatorError::Refused(r)) if r.contains("as sealed")),
            "{refused:?}"
        );
        // And as it is read back from a log that holds it.
        let mut store = coordinator.into_store();
        store.append(vec![record(moved).unwrap()]).await.unwrap();
        let (_, trust) = open(store).await;
        assert!(lock(&trust).signers("w-2").is_empty());
        assert_eq!(lock(&trust).quarantined().0, 1);
    }

    #[test]
    fn the_root_is_pinned_outside_the_write_log() {
        let (root, key) = (SoftKey::es256("root"), SoftKey::es256("operator-b"));
        let directory = tempfile::tempdir().unwrap();
        let limit = std::num::NonZeroUsize::new(4096).unwrap();
        let fresh = kyubi_security::approval::testing::trust_state();
        pinned_root(directory.path(), &fresh, limit).unwrap();
        let seal = |root: &SoftKey| {
            let mut state = kyubi_security::approval::testing::trust_state();
            let event = policy_event(&state, sign_policy(first(root, &key), &[root]));
            state.apply(&event, 1).unwrap();
            state
        };
        let state = seal(&root);
        pinned_root(directory.path(), &state, limit).unwrap();
        pinned_root(directory.path(), &state, limit).unwrap();
        // The write log reset: a fresh first policy is not trusted on first use again.
        let refused = pinned_root(directory.path(), &fresh, limit).unwrap_err();
        assert!(refused.to_string().contains("pinned"), "{refused}");
        // A whole new log trusted with another root key: refused.
        let other = seal(&SoftKey::es256("intruder"));
        assert!(pinned_root(directory.path(), &other, limit).is_err());
    }

    #[test]
    fn a_policy_name_a_review_would_not_take_is_refused_at_load() {
        let (root, key) = (SoftKey::es256("root"), SoftKey::es256("operator-b"));
        let mut policy = first(&root, &key);
        names_valid(&policy).unwrap();
        policy.people[1].name = "b".repeat(129);
        assert!(names_valid(&policy).is_err());
        let mut policy = first(&root, &key);
        policy.unsigned_requesters = vec!["r".repeat(129)];
        assert!(names_valid(&policy).is_err());
    }

    /// The gateway's subject (production [`subject`], over a configured point with its alias
    /// and unit) is the command contract's digest of the sealed request: the very bytes the
    /// front door builds from the fields it hands over (hole 63, one builder).
    #[test]
    fn the_gateway_subject_is_the_front_doors_digest() {
        let request = f::request("w-1");
        let approval = [3; 32];
        let target = f::target();
        let point = Point {
            alias: "speed-sp".into(),
            device: target.device.to_string(),
            endpoint: "opc.tcp://127.0.0.1:50000".into(),
            address: target.address.to_string(),
            datatype: "i16be".into(),
            unit: Some("rpm".into()),
            minimum: -32_768.0,
            maximum: 32_767.0,
            max_step: 100.0,
            ttl_ms: 30_000,
            observation_age_ms: 5_000,
            write_timeout_ms: 1_000,
            confirmation_timeout_ms: 1_000,
            writes_per_s: 4,
            pv: None,
            pv_datatype: None,
            tolerance: 0.0,
            settle_ms: 0,
            alarm_not_reached: false,
            record: None,
            resolution: None,
            deadband: 0.0,
            readback_tolerance: None,
        };
        let subject = subject(&point, &request, &approval);
        let context = request.context();
        // As the front door builds a request's facts, one field at a time.
        let front_door = RequestFacts {
            id: "w-1",
            target: "speed-sp",
            encoding: "i16be",
            value: request.value(),
            parameters: &[],
            unit: "rpm",
            by: context.by.as_str(),
            issued_at_ms: context.issued_at.get(),
            expires_at_ms: context.expires_at.get(),
            gateway_policy: context.policy.as_bytes(),
            approval_policy: &approval,
        };
        assert_eq!(subject, front_door.digest());
        assert_ne!(
            subject,
            RequestFacts {
                value: 1,
                ..front_door
            }
            .digest()
        );
    }

    #[test]
    fn engaged_digest_is_what_the_kill_line_names() {
        let mut state = kyubi_security::approval::testing::trust_state();
        let engage = TrustEvent::KillEngaged {
            by: "kyubi".into(),
            source: "file".into(),
            at_ms: 2,
        };
        state.apply(&engage, 7).unwrap();
        assert_eq!(state.engaged(), Some(engaged_digest(&engage, 7)));
    }
}
