#![expect(
    clippy::unwrap_used,
    reason = "Fixture construction deliberately panics on invalid test data"
)]
//! Business intent identity and shared request-context validation.
use kyubi_adapter_contract::submission::{IdentityPart, MAX_PAYLOAD_BYTES, Revision};
use kyubi_business::business_action::{BusinessActionRequest, BusinessTarget};
use kyubi_command_contract::command::{CommandContext, CommandId};
use kyubi_core::{ActorId, Hash32, TimestampMs};

fn part(value: &str) -> IdentityPart {
    IdentityPart::new(value).unwrap()
}
fn target() -> BusinessTarget {
    BusinessTarget {
        scope: part("site-a"),
        instance: part("cmms"),
        entity_kind: part("work-order"),
        external_id: part("17"),
    }
}
fn context() -> CommandContext {
    CommandContext {
        by: ActorId::new("requester").unwrap(),
        issued_at: TimestampMs::new(100),
        received_at: TimestampMs::new(101),
        expires_at: TimestampMs::new(200),
        reason: "Reschedule disposable order".into(),
        policy: Hash32::from_bytes([1; 32]),
    }
}
fn request(
    target: BusinessTarget,
    expected: Revision,
    action: &str,
    parameters: Vec<u8>,
    context: CommandContext,
) -> Result<BusinessActionRequest, kyubi_core::ValueError> {
    BusinessActionRequest::new(
        CommandId::new("one-command").unwrap(),
        target,
        expected,
        part(action),
        parameters,
        context,
    )
}
fn original() -> BusinessActionRequest {
    request(
        target(),
        Revision::Native(part("r1")),
        "reschedule",
        b"{}".to_vec(),
        context(),
    )
    .unwrap()
}
#[test]
fn retries_bind_every_reviewed_field_except_receive_time() {
    let original = original();
    let mut retry = context();
    retry.received_at = TimestampMs::new(150);
    assert!(
        original.same_intent(
            &request(
                target(),
                Revision::Native(part("r1")),
                "reschedule",
                b"{}".to_vec(),
                retry
            )
            .unwrap()
        )
    );
    for field in ["scope", "instance", "entity_kind", "external_id"] {
        let mut changed = target();
        match field {
            "scope" => changed.scope = part("other"),
            "instance" => changed.instance = part("other"),
            "entity_kind" => changed.entity_kind = part("other"),
            _ => changed.external_id = part("other"),
        }
        assert!(
            !original.same_intent(
                &request(
                    changed,
                    Revision::Native(part("r1")),
                    "reschedule",
                    b"{}".to_vec(),
                    context()
                )
                .unwrap()
            )
        );
    }
    for (revision, action, parameters) in [
        (Revision::Native(part("r2")), "reschedule", b"{}".to_vec()),
        (Revision::Native(part("r1")), "cancel", b"{}".to_vec()),
        (Revision::Native(part("r1")), "reschedule", b"{ }".to_vec()),
    ] {
        assert!(
            !original
                .same_intent(&request(target(), revision, action, parameters, context()).unwrap())
        );
    }
    for field in ["by", "issued", "expires", "reason", "policy"] {
        let mut changed = context();
        match field {
            "by" => changed.by = ActorId::new("other").unwrap(),
            "issued" => changed.issued_at = TimestampMs::new(99),
            "expires" => changed.expires_at = TimestampMs::new(201),
            "reason" => changed.reason = "Another reason".into(),
            _ => changed.policy = Hash32::from_bytes([2; 32]),
        }
        assert!(
            !original.same_intent(
                &request(
                    target(),
                    Revision::Native(part("r1")),
                    "reschedule",
                    b"{}".to_vec(),
                    changed
                )
                .unwrap()
            )
        );
    }
}
#[test]
fn invalid_context_and_unbounded_parameters_are_refused() {
    for field in ["by", "reason", "expires"] {
        let mut invalid = context();
        match field {
            "by" => invalid.by = ActorId::new(" \n").unwrap(),
            "reason" => invalid.reason = "\u{1b}[2J".into(),
            _ => invalid.expires_at = invalid.issued_at,
        }
        assert!(
            request(
                target(),
                Revision::Native(part("r1")),
                "reschedule",
                vec![],
                invalid
            )
            .is_err()
        );
    }
    assert!(
        request(
            target(),
            Revision::Native(part("r1")),
            "reschedule",
            vec![0; MAX_PAYLOAD_BYTES + 1],
            context()
        )
        .is_err()
    );
}

fn policy() -> kyubi_business::business_action::BusinessActionPolicy {
    use std::num::NonZeroU32;
    kyubi_business::business_action::BusinessActionPolicy {
        target: target(),
        action: part("reschedule"),
        digest: context().policy,
        connection_digest: Hash32::from_bytes([3; 32]),
        requesters: vec![context().by],
        approvers: vec![ActorId::new("reviewer").unwrap()],
        max_ttl_ms: NonZeroU32::new(100).unwrap(),
        max_observation_age_ms: NonZeroU32::new(20).unwrap(),
    }
}
fn state() -> kyubi_business::business_action::BusinessActionReview {
    use kyubi_adapter_contract::submission::*;
    use kyubi_business::business::*;
    use kyubi_business::business_action::*;
    let payload = b"{}".to_vec();
    BusinessActionReview {
        now: TimestampMs::new(110),
        requester: Some(context().by),
        approver: Some(ActorId::new("reviewer").unwrap()),
        kill_switch: Some(false),
        retained: false,
        rate_limit_ok: true,
        ownership_ok: true,
        observation: Some(BusinessActionObservation {
            record: kyubi_command_contract::testing::state()
                .observation
                .unwrap()
                .record,
            observation: BusinessObservation {
                identity: ObservationIdentity {
                    scope: target().scope,
                    instance: target().instance,
                    entity_kind: target().entity_kind,
                    external_id: target().external_id,
                    revision: Revision::Native(part("r1")),
                },
                config_digest: Hash32::from_bytes([3; 32]),
                source_updated_at_ms: None,
                received_at: TimestampMs::new(100),
                operation: Operation::Upsert,
                payload_kind: PayloadKind::Json,
                content_digest: content_digest(Operation::Upsert, PayloadKind::Json, &payload)
                    .unwrap(),
                payload,
            },
        }),
    }
}
#[test]
fn business_review_requires_independent_approval_and_fresh_matching_wal_evidence() {
    use kyubi_business::business_action::review;
    use kyubi_command_contract::command::CommandRefusal as R;
    assert_eq!(review(&original(), Some(&policy()), &state()), Ok(()));
    assert_eq!(review(&original(), None, &state()), Err(R::NotAllowlisted));
    for (field, refusal) in [
        ("unknown-kill", R::KillStateUnknown),
        ("kill", R::KillSwitch),
        ("retained", R::Retained),
        ("requester", R::RequesterDenied),
        ("expired", R::Expired),
        ("future", R::FutureRequest),
        ("observation", R::ObservationUnavailable),
        ("foreign", R::ObservationUnavailable),
        ("connection", R::ObservationUnavailable),
        ("wrong-log", R::ObservationUnavailable),
        ("revision", R::ObservationUnavailable),
        ("corrupt", R::ObservationUnusable),
        ("deleted", R::ObservationUnusable),
        ("stale", R::ObservationStale),
        ("future-observation", R::ObservationStale),
        ("busy", R::TargetBusy),
        ("rate", R::RateLimited),
        ("approval", R::ApprovalRequired),
        ("self", R::SelfApproval),
        ("reviewer", R::ApproverDenied),
    ] {
        let mut state = state();
        match field {
            "unknown-kill" => state.kill_switch = None,
            "kill" => state.kill_switch = Some(true),
            "retained" => state.retained = true,
            "requester" => state.requester = None,
            "expired" => state.now = TimestampMs::new(200),
            "future" => state.now = TimestampMs::new(99),
            "observation" => state.observation = None,
            "foreign" => {
                state
                    .observation
                    .as_mut()
                    .unwrap()
                    .observation
                    .identity
                    .instance = part("erp")
            }
            "connection" => {
                state
                    .observation
                    .as_mut()
                    .unwrap()
                    .observation
                    .config_digest = Hash32::from_bytes([9; 32]);
            }
            "wrong-log" => {
                state.observation.as_mut().unwrap().record.log.kind = kyubi_core::LogKind::Write;
            }
            "revision" => {
                state
                    .observation
                    .as_mut()
                    .unwrap()
                    .observation
                    .identity
                    .revision = Revision::Native(part("r2"))
            }
            "corrupt" => state
                .observation
                .as_mut()
                .unwrap()
                .observation
                .payload
                .push(0),
            "deleted" => {
                state.observation.as_mut().unwrap().observation.operation =
                    kyubi_adapter_contract::submission::Operation::Deleted
            }
            "stale" => {
                state.observation.as_mut().unwrap().observation.received_at = TimestampMs::new(89)
            }
            "future-observation" => {
                state.observation.as_mut().unwrap().observation.received_at = TimestampMs::new(111)
            }
            "busy" => state.ownership_ok = false,
            "rate" => state.rate_limit_ok = false,
            "approval" => state.approver = None,
            "self" => state.approver = Some(context().by),
            _ => state.approver = Some(ActorId::new("outsider").unwrap()),
        }
        assert_eq!(
            review(&original(), Some(&policy()), &state),
            Err(refusal),
            "{field}"
        );
    }
    let mut changed = policy();
    changed.action = part("cancel");
    assert_eq!(
        review(&original(), Some(&changed), &state()),
        Err(R::NotAllowlisted)
    );
    changed = policy();
    changed.digest = Hash32::from_bytes([7; 32]);
    assert_eq!(
        review(&original(), Some(&changed), &state()),
        Err(R::PolicyChanged)
    );
    changed = policy();
    changed.max_ttl_ms = std::num::NonZeroU32::new(99).unwrap();
    assert_eq!(
        review(&original(), Some(&changed), &state()),
        Err(R::LifetimeExceeded)
    );
    let mut invalid_reviewer = state();
    let invalid = ActorId::new("\u{1b}reviewer").unwrap();
    invalid_reviewer.approver = Some(invalid.clone());
    changed = policy();
    changed.approvers = vec![invalid];
    assert_eq!(
        review(&original(), Some(&changed), &invalid_reviewer),
        Err(R::ApproverDenied)
    );
}

#[test]
fn audit_bytes_match_independent_vectors_and_reject_invalid_references() {
    use kyubi_business::business_action_audit::BusinessActionAudit as Audit;
    use kyubi_core::{Chain, EdgeId, Envelope, LogId, LogKind, Record, RecordRef, SeqId};
    let edge = EdgeId::new("action-test").unwrap();
    let log = LogId {
        edge: edge.clone(),
        kind: LogKind::Write,
    };
    let reference = RecordRef {
        log: log.clone(),
        seq: SeqId::new(1).unwrap(),
    };
    let mut state = state();
    state.observation.as_mut().unwrap().record = RecordRef {
        log: LogId::raw(edge.clone()),
        seq: SeqId::new(7).unwrap(),
    };
    let approved = Audit::reviewed(
        reference.clone(),
        &original(),
        Some(&policy()),
        &state,
        ActorId::new("gateway").unwrap(),
    )
    .unwrap();
    assert!(approved.is_approved());
    state.approver = None;
    let rejected = Audit::reviewed(
        reference.clone(),
        &original(),
        Some(&policy()),
        &state,
        ActorId::new("gateway").unwrap(),
    )
    .unwrap();
    assert_eq!(
        rejected.refusal(),
        Some(kyubi_command_contract::command::CommandRefusal::ApprovalRequired)
    );
    let snapshot = request(
        target(),
        Revision::Content(kyubi_adapter_contract::submission::payload_digest(b"{}").unwrap()),
        "reschedule",
        b"{}".to_vec(),
        context(),
    )
    .unwrap();
    let fixtures = include_str!("../fixtures/business-action-v1.txt");
    let get = |key: String| {
        fixtures
            .lines()
            .find_map(|line| {
                line.split_once(' ')
                    .filter(|(k, _)| *k == key)
                    .map(|(_, v)| v)
            })
            .unwrap()
    };
    let mut chain = Chain::new(log);
    for (index, event) in [
        Audit::requested(original()),
        approved,
        rejected,
        Audit::requested(snapshot),
    ]
    .into_iter()
    .enumerate()
    {
        let envelope = chain.append(Record::of(&event).unwrap()).unwrap();
        assert_eq!(
            envelope.hash().to_string(),
            get(format!("action_env{}", index + 1))
        );
        let bytes = get(format!("action_stored{}", index + 1))
            .as_bytes()
            .as_chunks::<2>()
            .0
            .iter()
            .map(|p| u8::from_str_radix(std::str::from_utf8(p).unwrap(), 16).unwrap())
            .collect::<Vec<_>>();
        assert_eq!(envelope.to_bytes(), bytes);
        assert_eq!(Envelope::decode(&bytes).unwrap(), envelope);
        for end in 0..bytes.len() {
            assert!(Envelope::decode(&bytes[..end]).is_err());
        }
    }
    let mut wrong = reference.clone();
    wrong.log.kind = LogKind::Raw;
    assert!(
        Audit::reviewed(
            wrong,
            &original(),
            Some(&policy()),
            &state,
            ActorId::new("gateway").unwrap()
        )
        .is_err()
    );
    state.approver = Some(ActorId::new("reviewer").unwrap());
    state.observation.as_mut().unwrap().record.log.edge = EdgeId::new("other").unwrap();
    assert!(
        Audit::reviewed(
            reference,
            &original(),
            Some(&policy()),
            &state,
            ActorId::new("gateway").unwrap()
        )
        .is_err()
    );
}
