#![expect(
    clippy::unwrap_used,
    reason = "Fixture construction deliberately panics on invalid test data"
)]
//! Independent execution encoding vectors; old command and raw fixtures stay frozen.
use kyubi_command_contract::command::{CommandId, CommandObservation};
use kyubi_command_contract::command_execution::{
    CommandExecutionRecord as Audit, ExecutionEvent as Event, ExecutionResult as Result,
};
use kyubi_command_contract::testing as f;
use kyubi_core::{ActorId, Chain, Envelope, Hash32, Record, SeqId, TimestampMs};
fn obs(seq: u64, value: i64, at: i64) -> CommandObservation {
    CommandObservation {
        record: kyubi_core::RecordRef {
            log: f::observation().record.log,
            seq: SeqId::new(seq).unwrap(),
        },
        value,
        at: TimestampMs::new(f::ISSUED + at),
        ..f::observation()
    }
}
#[test]
fn execution_bytes_and_hashes_match_independent_python() {
    let id = || CommandId::new("demo-0001").unwrap();
    let events = [
        (
            20,
            Event::Attempt {
                id: id(),
                approval: f::at(2),
                baseline: obs(12, 20846, 10),
            },
        ),
        (
            30,
            Event::Result {
                id: id(),
                previous: f::at(5),
                outcome: Result::Accepted(0),
                note: "accepted".into(),
            },
        ),
        (
            40,
            Event::Result {
                id: id(),
                previous: f::at(6),
                outcome: Result::Uncertain,
                note: "timeout".into(),
            },
        ),
        (
            50,
            Event::Confirmed {
                id: id(),
                previous: f::at(7),
                observation: obs(13, 20847, 45),
            },
        ),
        (
            60,
            Event::IngressRefused {
                id: Some(CommandId::new("bad-input").unwrap()),
                digest: Hash32::from_bytes([0x22; 32]),
                reason: "invalid input".into(),
            },
        ),
    ];
    let mut chain = Chain::new(f::log());
    for record in f::records() {
        chain.append(record).unwrap();
    }
    let fixtures = include_str!("../fixtures/execution-v1.txt");
    for (index, (at, event)) in events.into_iter().enumerate() {
        let envelope = chain
            .append(
                Record::of(
                    &Audit::new(
                        ActorId::new("gateway").unwrap(),
                        TimestampMs::new(f::ISSUED + at),
                        event,
                    )
                    .unwrap(),
                )
                .unwrap(),
            )
            .unwrap();
        let value = |name: String| {
            fixtures
                .lines()
                .find_map(|line| {
                    line.split_once(' ')
                        .filter(|(k, _)| *k == name)
                        .map(|(_, v)| v)
                })
                .unwrap()
        };
        assert_eq!(
            envelope.hash().to_string(),
            value(format!("execution_env{}", index + 5))
        );
        let bytes: Vec<_> = value(format!("execution_stored{}", index + 5))
            .as_bytes()
            .as_chunks::<2>()
            .0
            .iter()
            .map(|p| u8::from_str_radix(std::str::from_utf8(p).unwrap(), 16).unwrap())
            .collect();
        assert_eq!(envelope.to_bytes(), bytes);
        assert_eq!(Envelope::decode(&bytes).unwrap(), envelope);
    }
}

#[test]
fn manual_check_record_roundtrips_and_says_the_machine_needs_a_person() {
    let audit = Audit::new(
        ActorId::new("host").unwrap(),
        TimestampMs::new(f::ISSUED + 100),
        Event::ManualCheckRequired {
            id: f::request("one").id().clone(),
            previous: f::at(4),
        },
    )
    .unwrap();
    assert!(
        audit
            .to_string()
            .contains("a person must check the machine")
    );
    let mut chain = Chain::new(f::log());
    let envelope = chain.append(Record::of(&audit).unwrap()).unwrap();
    assert_eq!(Envelope::decode(&envelope.to_bytes()).unwrap(), envelope);
}
