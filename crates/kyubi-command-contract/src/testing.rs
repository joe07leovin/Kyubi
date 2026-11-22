//! Deterministic command fixtures shared by canonical and WAL tests.

// Test-only module: fixtures panic by design.
#![expect(
    clippy::unwrap_used,
    reason = "Test fixtures deliberately panic on invalid constants"
)]
use crate::command::*;
use kyubi_core::{
    ActorId, ChannelAddress, DeviceId, EdgeId, Hash32, LogId, PayloadEncoding, Record, RecordRef,
    SeqId, SourceChannel, TimestampMs,
};
/// First fixture request time.
pub const ISSUED: i64 = 1_761_739_200_000;
/// The static simulator channel, using its stable namespace URI.
///
/// # Panics
/// The test fixture or generated value fails its domain invariants.
pub fn target() -> SourceChannel {
    SourceChannel {
        device: DeviceId::new("opc-plc").unwrap(),
        adapter: "fixture-a".into(),
        address: ChannelAddress::new(
            "nsu=http://microsoft.com/Opc/OpcPlc/ReferenceTest;s=Scalar_Static_Int16",
        )
        .unwrap(),
        encoding: PayloadEncoding::I16Be,
    }
}
/// A bounded fixture request.
///
/// # Panics
/// The test fixture or generated value fails its domain invariants.
pub fn request(id: &str) -> CommandRequest {
    CommandRequest::new(
        CommandId::new(id).unwrap(),
        target(),
        20_847,
        CommandContext {
            by: ActorId::new("consumer-a").unwrap(),
            issued_at: TimestampMs::new(ISSUED),
            received_at: TimestampMs::new(ISSUED + 10),
            expires_at: TimestampMs::new(ISSUED + 30_000),
            reason: "simulator round trip".into(),
            policy: Hash32::from_bytes([0x11; 32]),
        },
    )
    .unwrap()
}
/// Explicit policy; no real plant target is included.
///
/// # Panics
/// The test fixture or generated value fails its domain invariants.
pub fn policy() -> CommandPolicy {
    CommandPolicy::new(
        target(),
        CommandLimits {
            minimum: -32_768.0,
            maximum: 32_767.0,
            max_step: 100.0,
            max_ttl_ms: 30_000,
            max_observation_age_ms: 5_000,
        },
        Hash32::from_bytes([0x11; 32]),
        vec![ActorId::new("consumer-a").unwrap()],
        vec![ActorId::new("operator-b").unwrap()],
    )
    .unwrap()
}
/// Trusted observation and distinct approver.
///
/// # Panics
/// The test fixture or generated value fails its domain invariants.
pub fn state() -> CommandReview {
    CommandReview {
        now: TimestampMs::new(ISSUED + 20),
        authenticated_requester: Some(ActorId::new("consumer-a").unwrap()),
        approver: Some(ActorId::new("operator-b").unwrap()),
        kill_switch: Some(false),
        retained: false,
        observation: Some(observation()),
        rate_limit_ok: true,
    }
}
/// The fixture's dedicated audit chain.
///
/// # Panics
/// The test fixture or generated value fails its domain invariants.
pub fn log() -> LogId {
    LogId::write(EdgeId::new("pbg-salts-edge01").unwrap())
}
/// Reference into that chain.
///
/// # Panics
/// The test fixture or generated value fails its domain invariants.
pub fn at(n: u64) -> RecordRef {
    RecordRef {
        log: log(),
        seq: SeqId::new(n).unwrap(),
    }
}
/// Request, approval, second request and refusal, with correct parent references.
///
/// # Panics
/// The test fixture or generated value fails its domain invariants.
pub fn records() -> Vec<Record> {
    let first = request("demo-0001");
    let second = request("demo-0002");
    let mut blocked = state();
    blocked.kill_switch = Some(true);
    vec![
        Record::of(&CommandAudit::requested(first.clone())).unwrap(),
        Record::of(
            &CommandAudit::reviewed(
                at(1),
                &first,
                Some(&policy()),
                &state(),
                ActorId::new("gateway").unwrap(),
            )
            .unwrap(),
        )
        .unwrap(),
        Record::of(&CommandAudit::requested(second.clone())).unwrap(),
        Record::of(
            &CommandAudit::reviewed(
                at(3),
                &second,
                Some(&policy()),
                &blocked,
                ActorId::new("gateway").unwrap(),
            )
            .unwrap(),
        )
        .unwrap(),
    ]
}

/// The exact raw reading used by approval fixtures.
///
/// # Panics
/// The test fixture or generated value fails its domain invariants.
pub fn observation() -> CommandObservation {
    CommandObservation {
        channel: target().id(),
        quality: Some(kyubi_core::QualityClass::Good),
        record: RecordRef {
            log: LogId::raw(log().edge),
            seq: SeqId::new(12).unwrap(),
        },
        value: 20_846,
        at: TimestampMs::new(ISSUED + 10),
    }
}
