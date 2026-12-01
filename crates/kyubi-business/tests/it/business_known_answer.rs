//! Independent code 13 canonical vectors; all previous record encodings stay fixed.
use kyubi_adapter_contract::submission::*;
use kyubi_business::business::*;
use kyubi_core::{Chain, EdgeId, Envelope, Hash32, LogId, Record, TimestampMs};
#[test]
fn business_native_and_snapshot_vectors_are_frozen() {
    let fixtures = include_str!("../fixtures/business-v1.txt");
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
    let mut chain = Chain::new(LogId::raw(EdgeId::new("business-test").unwrap()));
    for (index, (payload, revision, time, operation, kind)) in [
        (
            br#"{"id":"WO-1042","status":"Open"}"#.to_vec(),
            Revision::Native(IdentityPart::new("7").unwrap()),
            None,
            Operation::Upsert,
            PayloadKind::Json,
        ),
        (
            vec![0, 255],
            Revision::Content(payload_digest(&[0, 255]).unwrap()),
            Some(1761739200000),
            Operation::Deleted,
            PayloadKind::Bytes,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let value = BusinessObservation {
            identity: ObservationIdentity {
                scope: IdentityPart::new("plant-a").unwrap(),
                instance: IdentityPart::new("cmms-1").unwrap(),
                entity_kind: IdentityPart::new("work_order").unwrap(),
                external_id: IdentityPart::new("WO-1042").unwrap(),
                revision,
            },
            config_digest: Hash32::from_bytes([0; 32]),
            source_updated_at_ms: time,
            received_at: TimestampMs::new(1761739200002 + index as i64),
            operation,
            payload_kind: kind,
            content_digest: content_digest(operation, kind, &payload).unwrap(),
            payload,
        };
        value.validate().unwrap();
        let envelope = chain.append(Record::of(&value).unwrap()).unwrap();
        assert_eq!(
            envelope.hash().to_string(),
            get(format!("business_env{}", index + 1))
        );
        let bytes = get(format!("business_stored{}", index + 1))
            .as_bytes()
            .as_chunks::<2>()
            .0
            .iter()
            .map(|p| u8::from_str_radix(std::str::from_utf8(p).unwrap(), 16).unwrap())
            .collect::<Vec<_>>();
        assert_eq!(envelope.to_bytes(), bytes);
        assert_eq!(Envelope::decode(&bytes).unwrap(), envelope);
        assert_eq!(envelope.record().kind().code(), 13);
    }
}
