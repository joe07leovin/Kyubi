//! Business intent identity and shared request-context validation.
#![allow(clippy::unwrap_used)]
use kyubi_core::business::{IdentityPart, MAX_PAYLOAD_BYTES, Revision};
use kyubi_core::business_action::{BusinessActionRequest, BusinessTarget};
use kyubi_core::command::{CommandContext, CommandId};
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
