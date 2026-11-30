#![allow(clippy::unwrap_used, clippy::expect_used)]
use super::*;
use kyubi_command_contract::command::{
    CommandAudit, CommandContext, CommandId, CommandRefusal, CommandRequest,
};
use kyubi_core::Record;
use kyubi_core::{
    ActorId, Chain, ChannelAddress, DeviceId, EdgeId, Hash32, LogId, PayloadEncoding, RecordRef,
    SeqId, SourceChannel, TimestampMs,
};

const NOW: i64 = 1_800_000_000_000;

fn settings() -> WriteSettings {
    WriteSettings {
        max_waiting: 3,
        last_writes: 2,
        max_known: 10,
    }
}

fn log() -> LogId {
    LogId::write(EdgeId::new("edge-a").unwrap())
}

fn request(id: &str, value: i16, at: i64) -> CommandRequest {
    CommandRequest::new(
        CommandId::new(id).unwrap(),
        SourceChannel {
            device: DeviceId::new("pump-1").unwrap(),
            adapter: "fixture-write".into(),
            address: ChannelAddress::new("pump-1/speed_sp").unwrap(),
            encoding: PayloadEncoding::I16Be,
        },
        i64::from(value),
        CommandContext {
            by: ActorId::new("consumer-a").unwrap(),
            issued_at: TimestampMs::new(at),
            received_at: TimestampMs::new(at),
            expires_at: TimestampMs::new(at + 600_000),
            reason: "raise the speed for the next batch".into(),
            policy: Hash32::from_bytes([7; 32]),
        },
    )
    .unwrap()
}

fn at_ref(seq: u64) -> RecordRef {
    RecordRef {
        log: log(),
        seq: SeqId::new(seq).unwrap(),
    }
}

fn result(id: &str, at: i64, outcome: ExecutionResult) -> Record {
    Record::of(
        &CommandExecutionRecord::new(
            ActorId::new("gateway").unwrap(),
            TimestampMs::new(at),
            ExecutionEvent::Result {
                id: CommandId::new(id).unwrap(),
                previous: at_ref(1),
                outcome,
                note: "sent once".into(),
            },
        )
        .unwrap(),
    )
    .unwrap()
}

fn fed(records: Vec<Record>) -> Writes {
    let mut chain = Chain::new(log());
    let mut writes = Writes::new(settings());
    for record in records {
        writes.feed(&chain.append(record).unwrap());
    }
    writes
}

#[test]
fn a_request_waits_until_it_ends_or_expires() {
    let asked = request("w-1", 42, NOW - 60_000);
    let writes = fed(vec![
        Record::of(&CommandAudit::requested(asked.clone())).unwrap(),
    ]);
    let waiting = writes.waiting(NOW);
    assert_eq!(waiting.len(), 1);
    assert_eq!(
        (
            waiting[0].source.as_str(),
            waiting[0].value,
            waiting[0].by.as_str()
        ),
        ("pump-1", 42.0, "consumer-a")
    );
    assert_eq!(waiting[0].expires_ms, NOW + 540_000);
    // Ten minutes after it was asked it is no longer waiting.
    assert!(writes.waiting(NOW + 600_000).is_empty());

    let rejected = CommandAudit::denied(
        at_ref(1),
        &asked,
        ActorId::new("operator-b").unwrap(),
        TimestampMs::new(NOW - 30_000),
        CommandRefusal::ApproverDenied,
    )
    .unwrap();
    let writes = fed(vec![
        Record::of(&CommandAudit::requested(asked)).unwrap(),
        Record::of(&rejected).unwrap(),
    ]);
    assert!(writes.waiting(NOW).is_empty());
    assert_eq!(writes.last()[0].outcome, Outcome::Rejected);
    assert_eq!(
        writes.last()[0].target,
        Some(("pump-1".into(), "pump-1/speed_sp".into(), 42.0))
    );
}

#[test]
fn the_last_writes_are_newest_first_with_how_each_ended_and_capped() {
    let writes = fed(vec![
        Record::of(&CommandAudit::requested(request("w-1", 10, NOW - 9_000))).unwrap(),
        Record::of(&CommandAudit::requested(request("w-2", 20, NOW - 8_000))).unwrap(),
        Record::of(&CommandAudit::requested(request("w-3", 30, NOW - 7_000))).unwrap(),
        result("w-1", NOW - 6_000, ExecutionResult::Accepted(0)),
        result("w-2", NOW - 5_000, ExecutionResult::NotSent),
        result("w-3", NOW - 4_000, ExecutionResult::Uncertain),
    ]);
    let last = writes.last();
    assert_eq!(last.len(), 2);
    assert_eq!(
        (last[0].id.as_str(), last[0].outcome),
        ("w-3", Outcome::Uncertain)
    );
    assert_eq!(
        (last[1].id.as_str(), last[1].outcome),
        ("w-2", Outcome::NotSent)
    );
    assert_eq!(last[0].target.as_ref().map(|t| t.2), Some(30.0));
    assert!(writes.waiting(NOW).is_empty());
}

#[test]
fn a_write_receipt_keeps_the_attempt_and_independent_readback() {
    let request = request("w-1", 42, NOW);
    let id = request.id().clone();
    let channel = request.target().id();
    let reading = |value, seq, at| CommandObservation {
        record: RecordRef {
            log: LogId::raw(log().edge.clone()),
            seq: SeqId::new(seq).unwrap(),
        },
        channel,
        quality: Some(kyubi_core::QualityClass::Good),
        value,
        at: TimestampMs::new(at),
    };
    let event = |at, event| {
        Record::of(
            &CommandExecutionRecord::new(
                ActorId::new("gateway").unwrap(),
                TimestampMs::new(at),
                event,
            )
            .unwrap(),
        )
        .unwrap()
    };
    let baseline = reading(40, 12, NOW);
    let readback = reading(42, 13, NOW + 4);
    let writes = fed(vec![
        Record::of(&CommandAudit::requested(request)).unwrap(),
        event(
            NOW + 1,
            ExecutionEvent::Attempt {
                id: id.clone(),
                approval: at_ref(1),
                baseline: baseline.clone(),
            },
        ),
        result("w-1", NOW + 2, ExecutionResult::Accepted(0)),
        event(
            NOW + 4,
            ExecutionEvent::Confirmed {
                id,
                previous: at_ref(3),
                observation: readback.clone(),
            },
        ),
    ]);
    let last = writes.last();
    let receipt = &last[0].receipt;
    assert_eq!(last[0].sequence.get(), 4);
    assert_eq!(receipt.requested.as_ref().unwrap().1, "consumer-a");
    assert_eq!(
        receipt.attempted.as_ref().unwrap().2.as_ref(),
        Some(&baseline)
    );
    assert_eq!(receipt.readback.as_ref(), Some(&readback));
}

#[test]
fn requests_beyond_the_cap_are_counted_not_kept() {
    let records = (0..5)
        .map(|i| {
            Record::of(&CommandAudit::requested(request(
                &format!("w-{i}"),
                i,
                NOW - 1_000,
            )))
            .unwrap()
        })
        .collect();
    let writes = fed(records);
    assert_eq!(writes.waiting(NOW).len(), 3);
    assert_eq!(writes.not_kept(), 2);
}

#[test]
fn an_approved_command_stays_open_until_it_is_sent_as_the_gateway_counts_it() {
    use kyubi_command_contract::testing;
    let mut chain = Chain::new(testing::log());
    let mut writes = Writes::new(settings());
    // Request and approval of demo-0001, request and refusal of demo-0002.
    for record in testing::records() {
        writes.feed(&chain.append(record).unwrap());
    }
    // Approved and not yet sent: open (no longer waiting for its review).
    assert!(!writes.is_waiting("demo-0001"));
    assert!(writes.is_open("demo-0001"));
    assert!(!writes.is_open("demo-0002"));
    let attempt = CommandExecutionRecord::new(
        ActorId::new("gateway").unwrap(),
        TimestampMs::new(testing::ISSUED + 30),
        ExecutionEvent::Attempt {
            id: CommandId::new("demo-0001").unwrap(),
            approval: testing::at(2),
            baseline: testing::observation(),
        },
    )
    .unwrap();
    writes.feed(&chain.append(Record::of(&attempt).unwrap()).unwrap());
    assert!(!writes.is_open("demo-0001"));
}

fn requested_at(ids: std::ops::Range<i16>, at: i64) -> Vec<Record> {
    ids.map(|i| Record::of(&CommandAudit::requested(request(&format!("w-{i}"), i, at))).unwrap())
        .collect()
}

#[test]
fn an_open_command_past_its_sealed_expiry_is_not_open() {
    let mut records = requested_at(0..1, NOW);
    // A later record seals a time past w-0's expiry (at + 600 000).
    records.extend(requested_at(1..2, NOW + 600_000));
    let writes = fed(records);
    assert!(!writes.is_open("w-0"));
    assert!(writes.is_open("w-1"));
}

#[test]
fn at_the_cap_expired_commands_make_room_for_a_new_one() {
    let mut records = requested_at(0..3, NOW);
    records.extend(requested_at(3..4, NOW + 700_000));
    let writes = fed(records);
    assert!(writes.is_open("w-3"));
    assert!((0..3).all(|i| !writes.is_open(&format!("w-{i}"))));
}

#[test]
fn beyond_the_cap_an_open_command_is_never_counted_closed() {
    let writes = fed(requested_at(0..5, NOW));
    // The cap keeps three; the two not kept still count open, never closed.
    assert!((0..5).all(|i| writes.is_open(&format!("w-{i}"))));
    // Once past every expiry, nothing not kept counts open any more.
    let mut records = requested_at(0..5, NOW);
    records.extend(requested_at(5..6, NOW + 600_000));
    let writes = fed(records);
    assert!((0..5).all(|i| !writes.is_open(&format!("w-{i}"))));
    assert!(writes.is_open("w-5"));
}
