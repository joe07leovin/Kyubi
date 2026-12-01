#![expect(
    clippy::unwrap_used,
    reason = "Fixture construction deliberately panics on invalid test data"
)]
//! Independent codec vectors and malformed references for business execution.
use kyubi_adapter_contract::submission::{IdentityPart, Revision};
use kyubi_business::business_execution::*;
use kyubi_core::{
    ActorId, Chain, EdgeId, Envelope, Hash32, LogId, LogKind, Record, RecordRef, SeqId, TimestampMs,
};
fn part(value: &str) -> IdentityPart {
    IdentityPart::new(value).unwrap()
}
fn reference(kind: LogKind, seq: u64) -> RecordRef {
    RecordRef {
        log: LogId {
            edge: EdgeId::new("execution-test").unwrap(),
            kind,
        },
        seq: SeqId::new(seq).unwrap(),
    }
}
fn baseline() -> BusinessEvidence {
    BusinessEvidence {
        record: reference(LogKind::Raw, 7),
        received_at: TimestampMs::new(100),
        config_digest: Hash32::from_bytes([2; 32]),
        revision: Revision::Native(part("r1")),
        content_digest: Hash32::from_bytes([3; 32]),
    }
}
#[test]
fn all_execution_variants_match_independent_bytes_and_hashes() {
    let mut events = vec![BusinessExecutionEvent::Intent {
        approval: reference(LogKind::Write, 2),
        baseline: baseline(),
    }];
    for result in [
        BusinessExecutionResult::Accepted(None),
        BusinessExecutionResult::Accepted(Some(part("receipt"))),
        BusinessExecutionResult::Rejected(part("denied")),
        BusinessExecutionResult::PreconditionFailed,
        BusinessExecutionResult::Uncertain,
        BusinessExecutionResult::NotSent(part("not-connected")),
    ] {
        events.push(BusinessExecutionEvent::Outcome {
            previous: reference(LogKind::Write, 3),
            result,
        });
    }
    let mut confirmation = baseline();
    confirmation.record.seq = SeqId::new(8).unwrap();
    confirmation.received_at = TimestampMs::new(115);
    confirmation.revision = Revision::Content(Hash32::from_bytes([4; 32]));
    confirmation.content_digest = Hash32::from_bytes([5; 32]);
    events.push(BusinessExecutionEvent::Confirmed {
        previous: reference(LogKind::Write, 4),
        evidence: confirmation,
    });
    let fixtures = include_str!("../fixtures/business-execution-v1.txt");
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
    let mut chain = Chain::new(reference(LogKind::Write, 1).log);
    for (index, event) in events.into_iter().enumerate() {
        let audit = BusinessExecutionRecord::new(
            reference(LogKind::Write, 1),
            ActorId::new("gateway").unwrap(),
            TimestampMs::new(120),
            event,
        )
        .unwrap();
        let envelope = chain.append(Record::of(&audit).unwrap()).unwrap();
        assert_eq!(
            envelope.hash().to_string(),
            get(format!("execution_env{}", index + 1))
        );
        let bytes = get(format!("execution_stored{}", index + 1))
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
}
#[test]
fn foreign_and_future_evidence_cannot_form_execution_records() {
    for field in ["root", "previous", "foreign", "future", "not-raw", "actor"] {
        let mut root = reference(LogKind::Write, 1);
        let mut previous = reference(LogKind::Write, 2);
        let mut evidence = baseline();
        let mut actor = ActorId::new("gateway").unwrap();
        match field {
            "root" => root.log.kind = LogKind::Raw,
            "previous" => previous.log.kind = LogKind::Raw,
            "foreign" => evidence.record.log.edge = EdgeId::new("other").unwrap(),
            "future" => evidence.received_at = TimestampMs::new(121),
            "not-raw" => evidence.record.log.kind = LogKind::Write,
            _ => actor = ActorId::new("\u{1b}gateway").unwrap(),
        }
        assert!(
            BusinessExecutionRecord::new(
                root,
                actor,
                TimestampMs::new(120),
                BusinessExecutionEvent::Intent {
                    approval: previous,
                    baseline: evidence
                }
            )
            .is_err(),
            "{field}"
        );
    }
}

#[test]
fn manual_business_check_roundtrips_and_preserves_the_uncertainty_message() {
    let audit = BusinessExecutionRecord::new(
        reference(LogKind::Write, 1),
        ActorId::new("host").unwrap(),
        TimestampMs::new(200),
        BusinessExecutionEvent::ManualCheckRequired {
            previous: reference(LogKind::Write, 4),
        },
    )
    .unwrap();
    assert!(
        audit
            .to_string()
            .contains("a person must check the machine")
    );
    let mut chain = Chain::new(reference(LogKind::Write, 1).log);
    let envelope = chain.append(Record::of(&audit).unwrap()).unwrap();
    assert_eq!(Envelope::decode(&envelope.to_bytes()).unwrap(), envelope);
}
