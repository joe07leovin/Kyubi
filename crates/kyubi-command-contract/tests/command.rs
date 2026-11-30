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
fn changed(context: CommandContext, value: i64) -> CommandRequest {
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
        minimum: 0.0,
        maximum: 100.0,
        max_step: 100.0,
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
    // A value its target's encoding does not hold, a NaN, or a text target: refused.
    use kyubi_core::PayloadEncoding as E;
    for (encoding, value) in [
        (E::Bool, 2),
        (E::U8, 256),
        (E::I8, -129),
        (E::U16Be, -1),
        (E::F32Be, i64::from(f32::NAN.to_bits())),
        (E::F32Be, -1),
        (E::Utf8, 0),
        (E::Bytes, 0),
    ] {
        let mut target = f::target();
        target.encoding = encoding;
        assert!(
            CommandRequest::new(
                CommandId::new("id").unwrap(),
                target,
                value,
                req.context().clone()
            )
            .is_err(),
            "{encoding:?} {value}"
        );
    }
    let mut target = f::target();
    target.encoding = E::Utf8;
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
                minimum: 0.0,
                maximum: 30_000.0,
                max_step: 100.0,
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
        minimum: -32_768.0,
        maximum: 32_767.0,
        max_step: 100.0,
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
                minimum: 1.0,
                maximum: 0.0,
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

#[test]
fn every_number_encoding_round_trips_its_values_exactly() {
    use kyubi_command_contract::command::value::{from_number, number, raw, scalar};
    use kyubi_core::{PayloadEncoding as E, ScalarValue as S};
    for (encoding, n) in [
        (E::Bool, 1.0),
        (E::I8, -128.0),
        (E::U8, 255.0),
        (E::I16Be, -32_768.0),
        (E::U16Be, 65_535.0),
        (E::I32Be, -2_147_483_648.0),
        (E::U32Be, 4_294_967_295.0),
        (E::I64Be, -9_007_199_254_740_992.0),
        (E::U64Be, 9_007_199_254_740_992.0),
        (E::F32Be, 21.5),
        (E::F64Be, -0.1),
    ] {
        let sealed = from_number(encoding, n).unwrap();
        assert_eq!(number(encoding, sealed), Some(n), "{encoding:?}");
        // The same value as the payload a reading of it would carry, decoded by the core.
        let typed = scalar(encoding, sealed).unwrap();
        assert_eq!(raw(encoding, typed), Some(sealed));
    }
    // Whole numbers only for integers; nothing beyond an integer's range or exactness.
    assert_eq!(from_number(E::I16Be, 1.5), None);
    assert_eq!(from_number(E::I16Be, 40_000.0), None);
    assert_eq!(from_number(E::I64Be, 1e19), None);
    assert_eq!(from_number(E::Bool, 0.5), None);
    assert_eq!(from_number(E::F64Be, f64::NAN), None);
    // An unsigned 64-bit value above i64::MAX travels as its bits.
    let big = raw(E::U64Be, S::Unsigned(u64::MAX)).unwrap();
    assert_eq!(scalar(E::U64Be, big), Some(S::Unsigned(u64::MAX)));
    // A float read back equals the command only when it is the very same float.
    let a = from_number(E::F32Be, 0.1).unwrap();
    assert_eq!(raw(E::F32Be, S::Float32(0.1)), Some(a));
    assert_ne!(raw(E::F32Be, S::Float32(0.100_000_01)), Some(a));
}

#[test]
fn a_business_request_seals_its_parameters_and_a_device_request_keeps_its_bytes() {
    use kyubi_core::{PayloadEncoding, Record};
    let device = f::request("dev");
    let mut target = f::target();
    target.encoding = PayloadEncoding::Json;
    target.address = kyubi_core::ChannelAddress::new("open-work-order").unwrap();
    let business = CommandRequest::new(
        CommandId::new("wo-1").unwrap(),
        target.clone(),
        0,
        device.context().clone(),
    )
    .unwrap()
    .with_parameters(
        br#"{"asset":"P-101","description":"vibration high, inspect"}"#.to_vec(),
        4096,
    )
    .unwrap();
    let audit = CommandAudit::requested(business.clone());
    let back = Record::of(&audit)
        .unwrap()
        .open::<CommandAudit>()
        .unwrap()
        .unwrap();
    assert_eq!(back.request().unwrap().parameters(), business.parameters());
    assert!(back.request().unwrap().same_intent(&business));
    // Not an object, too large, a number point, or a value on a business point: refused.
    let plain = || {
        CommandRequest::new(
            CommandId::new("wo-2").unwrap(),
            target.clone(),
            0,
            device.context().clone(),
        )
        .unwrap()
    };
    for bad in [
        b"[1]".to_vec(),
        b"not json".to_vec(),
        vec![b' '; 5000],
        Vec::new(),
    ] {
        assert!(plain().with_parameters(bad, 4096).is_err());
    }
    assert!(
        device
            .clone()
            .with_parameters(b"{}".to_vec(), 4096)
            .is_err()
    );
    // The limit is the caller's setting: the same object fits a larger one.
    assert!(plain().with_parameters(br#"{"a":1}"#.to_vec(), 6).is_err());
    assert!(plain().with_parameters(br#"{"a":1}"#.to_vec(), 7).is_ok());
    assert!(
        CommandRequest::new(
            CommandId::new("wo-3").unwrap(),
            target,
            7,
            device.context().clone()
        )
        .is_err()
    );
}

#[test]
fn one_tolerance_per_point_from_its_datatype_device_step_and_deadband() {
    use kyubi_command_contract::command::value::{from_number, tolerance, within};
    use kyubi_core::PayloadEncoding as E;
    // An integer reads back exactly unless the device rounds or a deadband hides a change.
    assert_eq!(tolerance(E::I16Be, 0.0, 0.0, 100.0, None), 0.0);
    assert_eq!(tolerance(E::I16Be, 5.0, 0.0, 100.0, None), 5.0);
    assert_eq!(tolerance(E::I16Be, 0.0, 2.0, 100.0, None), 2.0);
    // A setting tightens, never below what the device resolves, never above what is derived.
    assert_eq!(tolerance(E::I16Be, 1.0, 4.0, 100.0, Some(2.0)), 2.0);
    assert_eq!(tolerance(E::I16Be, 1.0, 4.0, 100.0, Some(0.5)), 4.0);
    assert_eq!(tolerance(E::I16Be, 1.0, 4.0, 100.0, Some(9.0)), 4.0);
    // A float rounds at its own precision.
    let f = tolerance(E::F32Be, 0.0, 0.0, 1000.0, None);
    assert!(f > 0.0 && f < 0.001, "{f}");
    let sent = from_number(E::F32Be, 12.34).unwrap();
    let kept = from_number(E::F32Be, 12.3).unwrap();
    assert!(!within(E::F32Be, kept, sent, 0.01));
    assert!(within(E::F32Be, kept, sent, 0.05));
    assert!(within(E::I16Be, 7, 7, f64::NAN), "equal is always within");
    assert!(!within(E::I16Be, 7, 8, f64::NAN));
}

#[test]
fn a_confirmation_within_a_tolerance_seals_the_tolerance() {
    use kyubi_command_contract::command_execution::{CommandExecutionRecord, ExecutionEvent};
    let record = |tolerance: f64| {
        CommandExecutionRecord::new(
            ActorId::new("gateway").unwrap(),
            TimestampMs::new(f::ISSUED + 40),
            ExecutionEvent::ConfirmedWithin {
                id: f::request("one").id().clone(),
                previous: f::at(3),
                observation: f::observation(),
                tolerance: tolerance.to_bits(),
            },
        )
    };
    let sealed = record(0.5).unwrap();
    let encoded = kyubi_core::Record::of(&sealed).unwrap();
    let opened = encoded.open::<CommandExecutionRecord>().unwrap().unwrap();
    assert_eq!(opened, sealed);
    assert!(record(f64::NAN).is_err());
    assert!(record(-1.0).is_err());
    assert!(record(f64::INFINITY).is_err());
}
