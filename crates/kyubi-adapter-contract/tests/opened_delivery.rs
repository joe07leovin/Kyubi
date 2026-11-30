//! Encryption at rest and outputs: the host opens each record for an authorised output and
//! passes the inner record beside the sealed (encrypted) bytes; the evidence, hashes and chain
//! stay the sealed ones, and a package never holds a key.
#![allow(clippy::unwrap_used)]
use kyubi_adapter_contract::adapter_sink::{
    Operation, decode_chain, decode_delivery, host_wire, is_opened, opened_of, to_delivery,
    with_opened,
};
use kyubi_core::{
    Chain, ChannelAddress, DeviceId, EdgeId, Envelope, LogId, MonoNs, PayloadEncoding, RawReading,
    Record, RunId, SourceChannel, TimestampMs,
};

fn reading(n: u8) -> Record {
    Record::RawPayload(RawReading {
        channel: SourceChannel {
            device: DeviceId::new("example-broker").unwrap(),
            adapter: "native-mqtt-in".into(),
            address: ChannelAddress::new("EXAMPLE/Edge2/Mixer/Area1/Tank1/Level").unwrap(),
            encoding: PayloadEncoding::Json,
        },
        payload: format!(r#"{{"key":"k","value":{n},"topic":"t"}}"#)
            .into_bytes()
            .into(),
        run: RunId::new(1),
        t_wall: TimestampMs::new(2),
        t_mono: MonoNs::new(0),
        t_origin: Some(TimestampMs::new(1)),
        source_id: None,
        source_quality: None,
        late: None,
    })
}

/// Sealed records standing in for encrypted ones (their stored kind differs from the opened
/// record, as an Encrypted record's does), each opened as the cipher-reading log opens it.
fn opened_chain() -> Vec<Envelope> {
    let log = LogId::raw(EdgeId::new("example-edge").unwrap());
    let mut chain = Chain::new(log);
    kyubi_core::testing::sample_records(1..4)
        .into_iter()
        .enumerate()
        .map(|(n, sealed)| {
            let envelope = chain.append(sealed).unwrap();
            envelope.opened(reading(u8::try_from(n).unwrap()))
        })
        .collect()
}

#[test]
fn an_opened_record_reaches_the_output_with_its_sealed_evidence() {
    let batch = opened_chain();
    assert!(batch.iter().all(is_opened));
    // Inside the engine (host to delivery).
    let wire: Vec<_> = batch.iter().map(host_wire).collect();
    let inside = decode_chain(&wire).unwrap();
    // Across the process boundary (delivery to package), through the request's JSON.
    let (envelopes, old_layouts) = to_delivery(&inside);
    let operation = Operation::Deliver {
        envelopes,
        window: None,
        old_layouts,
        opened: opened_of(&inside),
        contract: None,
        lines: vec![],
        // A record in force travels as any envelope does, its opened inner record with it.
        in_force: Some(kyubi_adapter_contract::adapter_sink::in_force_wire(
            &inside[0],
        )),
    };
    let text = serde_json::to_string(&operation).unwrap();
    let Operation::Deliver {
        envelopes,
        old_layouts,
        opened,
        in_force,
        ..
    } = serde_json::from_str(&text).unwrap()
    else {
        panic!()
    };
    let in_force =
        kyubi_adapter_contract::adapter_sink::decode_in_force(&in_force.unwrap()).unwrap();
    assert_eq!(in_force.record(), inside[0].record());
    assert_eq!(in_force.hash(), inside[0].hash());
    assert!(kyubi_adapter_contract::adapter_sink::decode_in_force(b"\x03\x00").is_err());
    let package = with_opened(decode_delivery(&envelopes, &old_layouts).unwrap(), &opened).unwrap();
    for (sent, got) in batch.iter().zip(&package) {
        assert_eq!(got.record(), sent.record(), "the inner record");
        assert_eq!(
            got.to_bytes(),
            sent.to_bytes(),
            "the sealed bytes, unchanged"
        );
        assert_eq!((got.id(), got.hash()), (sent.id(), sent.hash()));
    }
}

#[test]
fn without_encryption_nothing_is_added_and_a_bad_opened_entry_is_refused() {
    let log = LogId::raw(EdgeId::new("example-edge").unwrap());
    let mut chain = Chain::new(log);
    let plain = vec![chain.append(reading(1)).unwrap()];
    assert!(!is_opened(&plain[0]));
    assert_eq!(host_wire(&plain[0]), plain[0].to_wire());
    assert!(opened_of(&plain).is_empty());
    let mut bad = opened_of(&opened_chain());
    bad[0].index = 9;
    assert!(with_opened(plain.clone(), &bad).is_err());
    bad[0].index = 0;
    bad[0].record = vec![0xff];
    assert!(with_opened(plain, &bad).is_err());
}
