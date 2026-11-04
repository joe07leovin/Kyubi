//! Independent runtime audit encoding; existing record fixtures are unchanged.
#![allow(clippy::unwrap_used)]
use selvedge_core::runtime_config::{ActivationOutcome as Outcome, RuntimeConfigChange};
use selvedge_core::{
    ActorId, Chain, EdgeId, Envelope, Hash32, LogId, Record, RecordRef, SeqId, TimestampMs,
};
#[test]
fn runtime_audit_matches_independent_spec_and_rejects_invalid_values() {
    let edge = EdgeId::new("pbg-salts-edge01").unwrap();
    let mut chain = Chain::new(LogId::raw(edge.clone()));
    let fixtures = include_str!("fixtures/runtime-v1.txt");
    for (index, outcome) in [
        Outcome::Started,
        Outcome::Prepared,
        Outcome::Activated,
        Outcome::Rejected,
        Outcome::Failed,
        Outcome::Restored,
    ]
    .into_iter()
    .enumerate()
    {
        let audit = RuntimeConfigChange {
            by: ActorId::new("run").unwrap(),
            at: TimestampMs::new(1761739200001 + index as i64),
            from: (index != 0).then_some(Hash32::from_bytes([0x33; 32])),
            to: Hash32::from_bytes([0x44; 32]),
            bundle: Some("0002".into()),
            imported: Some(RecordRef {
                log: LogId::mapping(edge.clone()),
                seq: SeqId::new(7).unwrap(),
            }),
            outcome,
            reason: "runtime fixture".into(),
        };
        audit.validate().unwrap();
        let mut invalid = audit.clone();
        invalid.reason = "x".repeat(129);
        assert!(invalid.validate().is_err());
        let envelope = chain.append(Record::RuntimeConfig(audit)).unwrap();
        let fixture = |name: String| {
            fixtures
                .lines()
                .find_map(|line| {
                    line.split_once(' ')
                        .filter(|(key, _)| *key == name)
                        .map(|(_, value)| value)
                })
                .unwrap()
        };
        assert_eq!(
            envelope.hash().to_string(),
            fixture(format!("runtime_env{}", index + 1))
        );
        let expected: Vec<u8> = fixture(format!("runtime_stored{}", index + 1))
            .as_bytes()
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
            .collect();
        assert_eq!(envelope.to_bytes(), expected);
        assert_eq!(Envelope::decode(&expected).unwrap(), envelope);
    }
}
