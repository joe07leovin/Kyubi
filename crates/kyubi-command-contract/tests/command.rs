#![expect(
    clippy::unwrap_used,
    reason = "Fixture construction deliberately panics on invalid test data"
)]
//! Command contract refusals and canonical corruption checks, without device I/O.
use kyubi_command_contract::command::*;
use kyubi_command_contract::testing as f;
use kyubi_core::{ActorId, Chain, Envelope, Hash32, LogId, Record, TimestampMs};

#[test]
fn review_requires_each_independent_guard() {
    use CommandRefusal as R;
    let req = f::request("id");
    let policy = f::policy();
    assert_eq!(review(&req, Some(&policy), &f::state()), Ok(()));
    let cases: Vec<(CommandReview, R)> = vec![
        (
            CommandReview {
                kill_switch: None,
                ..f::state()
            },
            R::KillStateUnknown,
        ),
        (
            CommandReview {
                kill_switch: Some(true),
                ..f::state()
            },
            R::KillSwitch,
        ),
        (
            CommandReview {
                retained: true,
                ..f::state()
            },
            R::Retained,
        ),
        (
            CommandReview {
                authenticated_requester: None,
                ..f::state()
            },
            R::RequesterDenied,
        ),
        (
            CommandReview {
                authenticated_requester: Some(ActorId::new("spoof").unwrap()),
                ..f::state()
            },
            R::RequesterDenied,
        ),
        (
            CommandReview {
                now: TimestampMs::new(f::ISSUED + 30_000),
                ..f::state()
            },
            R::Expired,
        ),
        (
            CommandReview {
                now: TimestampMs::new(f::ISSUED - 1),
                ..f::state()
            },
            R::FutureRequest,
        ),
        (
            CommandReview {
                observation: None,
                ..f::state()
            },
            R::ObservationUnavailable,
        ),
        (
            CommandReview {
                observation: Some(CommandObservation {
                    value: 20_846,
                    at: TimestampMs::new(f::ISSUED - 5_000),
                    ..f::observation()
                }),
                ..f::state()
            },
            R::ObservationStale,
        ),
        (
            CommandReview {
                observation: Some(CommandObservation {
                    value: 20_846,
                    at: TimestampMs::new(f::ISSUED + 21),
                    ..f::observation()
                }),
                ..f::state()
            },
            R::ObservationStale,
        ),
        (
            CommandReview {
                observation: Some(CommandObservation {
                    value: -32_768,
                    at: TimestampMs::new(f::ISSUED + 10),
                    ..f::observation()
                }),
                ..f::state()
            },
            R::StepExceeded,
        ),
        (
            CommandReview {
                rate_limit_ok: false,
                ..f::state()
            },
            R::RateLimited,
        ),
        (
            CommandReview {
                approver: None,
                ..f::state()
            },
            R::ApprovalRequired,
        ),
        (
            CommandReview {
                approver: Some(ActorId::new("other").unwrap()),
                ..f::state()
            },
            R::ApproverDenied,
        ),
        (
            CommandReview {
                approver: Some(ActorId::new("consumer-a").unwrap()),
                ..f::state()
            },
            R::SelfApproval,
        ),
    ];
    for (state, expected) in cases {
        assert_eq!(review(&req, Some(&policy), &state), Err(expected));
    }
    assert_eq!(review(&req, None, &f::state()), Err(R::NotAllowlisted));
}
fn changed(context: CommandContext, value: i16) -> CommandRequest {
    CommandRequest::new(CommandId::new("id").unwrap(), f::target(), value, context).unwrap()
}
#[test]
fn stale_policy_and_overlong_lifetime_are_refused() {
    let req = f::request("id");
    let mut context = req.context().clone();
    context.policy = Hash32::from_bytes([0x22; 32]);
    assert_eq!(
        review(
            &changed(context, req.value()),
            Some(&f::policy()),
            &f::state()
        ),
        Err(CommandRefusal::PolicyChanged)
    );
    let mut context = req.context().clone();
    context.expires_at = TimestampMs::new(f::ISSUED + 30_001);
    assert_eq!(
        review(
            &changed(context, req.value()),
            Some(&f::policy()),
            &f::state()
        ),
        Err(CommandRefusal::LifetimeExceeded)
    );
}
#[test]
fn exact_target_and_range_are_enforced() {
    let mut target = f::target();
    target.address = kyubi_core::ChannelAddress::new("nsu=other;s=value").unwrap();
    let limits = CommandLimits {
        minimum: 0,
        maximum: 100,
        max_step: 100,
        max_ttl_ms: 30_000,
        max_observation_age_ms: 5_000,
    };
    let policy = CommandPolicy::new(
        target,
        limits,
        Hash32::from_bytes([0x11; 32]),
        vec![ActorId::new("consumer-a").unwrap()],
        vec![ActorId::new("operator-b").unwrap()],
    )
    .unwrap();
    assert_eq!(
        review(&f::request("id"), Some(&policy), &f::state()),
        Err(CommandRefusal::NotAllowlisted)
    );
    let policy = CommandPolicy::new(
        f::target(),
        limits,
        Hash32::from_bytes([0x11; 32]),
        vec![ActorId::new("consumer-a").unwrap()],
        vec![ActorId::new("operator-b").unwrap()],
    )
    .unwrap();
    assert_eq!(
        review(&f::request("id"), Some(&policy), &f::state()),
        Err(CommandRefusal::OutOfRange)
    );
}
#[test]
fn invalid_shapes_and_policies_are_rejected_before_encoding() {
    for id in ["", "two words", "a\n", "温度"] {
        assert!(CommandId::new(id).is_err());
    }
    assert!(CommandId::new("a".repeat(65)).is_err());
    let req = f::request("id");
    let mut ctx = req.context().clone();
    ctx.expires_at = ctx.issued_at;
    assert!(CommandRequest::new(CommandId::new("id").unwrap(), f::target(), 0, ctx).is_err());
    let mut target = f::target();
    target.encoding = kyubi_core::PayloadEncoding::Bool;
    assert!(
        CommandRequest::new(
            CommandId::new("id").unwrap(),
            target,
            0,
            req.context().clone()
        )
        .is_err()
    );
    let mut ctx = req.context().clone();
    ctx.reason = "a".repeat(513);
    assert!(CommandRequest::new(CommandId::new("id").unwrap(), f::target(), 0, ctx).is_err());
    let mut wrong = f::at(1);
    wrong.log = LogId::raw(wrong.log.edge);
    assert!(
        CommandAudit::reviewed(
            wrong,
            &req,
            Some(&f::policy()),
            &f::state(),
            ActorId::new("gateway").unwrap()
        )
        .is_err()
    );
}
#[test]
fn command_records_round_trip_and_reject_truncation_unknown_tags_and_tampering() {
    let mut chain = Chain::new(f::log());
    for record in f::records() {
        let envelope = chain.append(record).unwrap();
        let bytes = envelope.to_bytes();
        assert_eq!(Envelope::decode(&bytes).unwrap(), envelope);
        for n in 0..bytes.len() {
            assert!(Envelope::decode(&bytes[..n]).is_err());
        }
        let mut bad = bytes.clone();
        bad[41] = 255;
        assert!(Envelope::decode(&bad).is_err());
        let mut bad = bytes;
        let last = bad.len() - 1;
        bad[last] ^= 1;
        assert!(Envelope::decode(&bad).is_err());
    }
    for code in 1..=20 {
        assert_eq!(CommandRefusal::from_code(code).unwrap().code(), code);
    }
    assert_eq!(CommandRefusal::from_code(255), None);
    assert_eq!(f::log().to_string().parse::<LogId>().unwrap(), f::log());
    let requested = CommandAudit::requested(f::request("id"));
    assert_eq!(requested.at(), TimestampMs::new(f::ISSUED + 10));
    assert!(
        f::records()[1]
            .open::<kyubi_command_contract::command::CommandAudit>()
            .is_some_and(|a| a.is_ok_and(|a| a.is_approved()))
    );
}

#[test]
fn shared_review_is_independent_of_wire_protocol_and_address_syntax() {
    use kyubi_core::{ChannelAddress, PayloadEncoding};
    for (protocol, address) in [
        ("fixture-a", "nsu=urn:demo;s=Setpoint"),
        ("fixture-b", "holding:40001"),
        ("fixture-c", "plant/p201/setpoint"),
    ] {
        let mut target = f::target();
        target.adapter = protocol.into();
        target.address = ChannelAddress::new(address).unwrap();
        target.encoding = PayloadEncoding::I16Be;
        let policy = CommandPolicy::new(
            target.clone(),
            CommandLimits {
                minimum: 0,
                maximum: 30_000,
                max_step: 100,
                max_ttl_ms: 30_000,
                max_observation_age_ms: 5_000,
            },
            Hash32::from_bytes([0x11; 32]),
            vec![ActorId::new("consumer-a").unwrap()],
            vec![ActorId::new("operator-b").unwrap()],
        )
        .unwrap();
        let observed_channel = target.id();
        let request = CommandRequest::new(
            CommandId::new("id").unwrap(),
            target,
            20_847,
            f::request("id").context().clone(),
        )
        .unwrap();
        let mut state = f::state();
        state.observation.as_mut().unwrap().channel = observed_channel;
        assert_eq!(review(&request, Some(&policy), &state), Ok(()));
        let mut chain = Chain::new(f::log());
        let sealed = chain
            .append(Record::of(&CommandAudit::requested(request)).unwrap())
            .unwrap();
        assert_eq!(Envelope::decode(&sealed.to_bytes()).unwrap(), sealed);
    }
}

#[test]
fn empty_actor_lists_and_invalid_policy_limits_fail_closed() {
    let limits = CommandLimits {
        minimum: -32_768,
        maximum: 32_767,
        max_step: 100,
        max_ttl_ms: 30_000,
        max_observation_age_ms: 5_000,
    };
    let policy = CommandPolicy::new(
        f::target(),
        limits,
        Hash32::from_bytes([0x11; 32]),
        vec![],
        vec![],
    )
    .unwrap();
    assert_eq!(
        review(&f::request("id"), Some(&policy), &f::state()),
        Err(CommandRefusal::RequesterDenied)
    );
    assert!(
        CommandPolicy::new(
            f::target(),
            CommandLimits {
                max_ttl_ms: 0,
                ..limits
            },
            Hash32::from_bytes([0x11; 32]),
            vec![],
            vec![]
        )
        .is_err()
    );
    assert!(
        CommandPolicy::new(
            f::target(),
            CommandLimits {
                minimum: 1,
                maximum: 0,
                ..limits
            },
            Hash32::from_bytes([0x11; 32]),
            vec![],
            vec![]
        )
        .is_err()
    );
    let mut context = f::request("id").context().clone();
    context.issued_at = TimestampMs::new(i64::MIN);
    context.expires_at = TimestampMs::new(i64::MAX);
    let request = changed(context, 20_847);
    assert_eq!(
        review(&request, Some(&f::policy()), &f::state()),
        Err(CommandRefusal::LifetimeExceeded)
    );
}

#[test]
fn an_observation_for_another_channel_or_log_cannot_approve_the_request() {
    let mut state = f::state();
    let mut other = f::target();
    other.address = kyubi_core::ChannelAddress::new("another-channel").unwrap();
    state.observation.as_mut().unwrap().channel = other.id();
    assert_eq!(
        review(&f::request("id"), Some(&f::policy()), &state),
        Err(CommandRefusal::ObservationUnavailable)
    );
    let mut state = f::state();
    state.observation.as_mut().unwrap().record.log = f::log();
    assert_eq!(
        review(&f::request("id"), Some(&f::policy()), &state),
        Err(CommandRefusal::ObservationUnavailable)
    );
}

#[test]
fn uncertain_bad_and_unknown_observations_never_approve() {
    for quality in [
        None,
        Some(kyubi_core::QualityClass::Uncertain),
        Some(kyubi_core::QualityClass::Bad),
    ] {
        let mut state = f::state();
        state.observation.as_mut().unwrap().quality = quality;
        assert_eq!(
            review(&f::request("id"), Some(&f::policy()), &state),
            Err(CommandRefusal::ObservationUnusable)
        );
    }
}
