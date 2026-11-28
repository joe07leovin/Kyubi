#![allow(clippy::unwrap_used)]
use super::*;
use kyubi_core::{Envelope, Hash32, RecordKind};
fn sample() -> FoldedReadings {
    use kyubi_core::*;
    let reading = RawReading {
        channel: SourceChannel {
            device: DeviceId::new("fixture").unwrap(),
            adapter: "fixture".into(),
            address: ChannelAddress::new("point").unwrap(),
            encoding: PayloadEncoding::U64Be,
        },
        payload: 42_u64.to_be_bytes().to_vec().into(),
        run: RunId::new(1),
        t_wall: TimestampMs::new(2),
        t_mono: MonoNs::new(3),
        t_origin: None,
        source_id: None,
        source_quality: None,
        late: None,
    };
    crate::testing::receipt(reading, 9)
}
#[test]
fn accounting_round_trip_preserves_original_evidence_and_exact_observation() {
    let receipt = sample();
    let record = Record::of(&receipt).unwrap();
    let e = Envelope::seal(SeqId::new(4).unwrap(), Hash32::from_bytes([0; 32]), record);
    let view = reading_view(&e).unwrap();
    assert_eq!(view.id(), e.id());
    assert_eq!(view.hash(), e.hash());
    assert_eq!(view.to_bytes(), e.to_bytes());
    assert_eq!(latest(e.record()).unwrap().unwrap().as_ref(), &receipt.last);
    assert_eq!(message_count(e.record()).unwrap(), 9);
    assert_eq!(
        Record::from_bytes(&e.record().to_bytes())
            .unwrap()
            .open::<FoldedReadings>()
            .unwrap()
            .unwrap(),
        receipt
    );
}
#[test]
fn invalid_count_identity_order_version_and_last_value_refuse() {
    let mut bad = sample();
    bad.count = 0;
    assert!(Record::of(&bad).is_err());
    let mut bad = sample();
    bad.last_mono += 1;
    assert!(Record::of(&bad).is_err());
    let mut bad = sample();
    bad.last.run = RunId::new(bad.run.get() + 1);
    assert!(Record::of(&bad).is_err());
    let mut bad = sample();
    bad.message_ids = vec![SourceMessageId::new("id").unwrap(); 10];
    assert!(Record::of(&bad).is_err());
    let r = sample();
    let mut e = Encoder::default();
    r.encode_body(&mut e);
    let bytes = e.into_bytes();
    assert!(FoldedReadings::decode_body("FoldedReadings", 2, &mut Decoder::new(&bytes)).is_err());
    assert!(
        FoldedReadings::decode_body(
            "FoldedReadings",
            1,
            &mut Decoder::new(&bytes[..bytes.len() - 1])
        )
        .is_err()
    );
}
#[test]
fn reporting_policy_digest_prevents_mismatched_explanation() {
    let evidence = b"effective policy".to_vec();
    let p = ReportingPolicy {
        digest: ReportingPolicy::digest(&evidence),
        evidence,
    };
    let record = Record::of(&p).unwrap();
    validate(&record).unwrap();
    let mut bad = p;
    bad.evidence.push(0);
    assert!(Record::of(&bad).is_err());
}
