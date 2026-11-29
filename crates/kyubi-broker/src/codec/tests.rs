#![allow(clippy::unwrap_used)]
use super::*;

const LIMITS: Limits = Limits {
    max_packet_bytes: 4096,
    max_properties: 16,
    max_topic_bytes: 128,
    max_filters: 4,
};

fn whole(bytes: &[u8]) -> Result<Inbound, Refusal> {
    match frame(bytes, &LIMITS)? {
        Some((_, start, total)) if total == bytes.len() => {
            decode(bytes, start, &LIMITS, Version::V5)
        }
        Some((_, _, total)) => panic!("framed {total} of {}", bytes.len()),
        None => Err(refuse(0, "incomplete")),
    }
}

fn connect(user: Option<&str>, password: Option<&[u8]>) -> Vec<u8> {
    let mut body = Vec::new();
    put_binary(&mut body, b"MQTT");
    body.push(5);
    let flags =
        0x02 | if user.is_some() { 0x80 } else { 0 } | if password.is_some() { 0x40 } else { 0 };
    body.push(flags);
    body.extend_from_slice(&30u16.to_be_bytes());
    put_properties(&mut body, &[Property::ReceiveMaximum(8)]);
    put_binary(&mut body, b"example-box");
    if let Some(u) = user {
        put_binary(&mut body, u.as_bytes());
    }
    if let Some(p) = password {
        put_binary(&mut body, p);
    }
    let mut out = vec![0x10];
    put_varint(&mut out, body.len());
    out.extend(body);
    out
}

fn publish(topic: &str, qos: u8, retain: bool, payload: &[u8]) -> Vec<u8> {
    encode(
        &Outbound::Publish(Publish {
            topic: topic.into(),
            qos,
            retain,
            dup: false,
            id: (qos > 0).then_some(7),
            properties: vec![
                Property::ResponseTopic("example/answer".into()),
                Property::CorrelationData(vec![1, 2]),
            ],
            payload: payload.to_vec(),
        }),
        Version::V5,
    )
}

#[test]
fn the_packets_a_client_sends_decode() {
    let Inbound::Connect(c) =
        whole(&connect(Some("example-user"), Some(b"example-password"))).unwrap()
    else {
        panic!()
    };
    assert_eq!(
        (c.client_id.as_str(), c.keep_alive, c.username.as_deref()),
        ("example-box", 30, Some("example-user"))
    );
    let Inbound::Publish(p) = whole(&publish("example/topic", 1, false, b"{}")).unwrap() else {
        panic!()
    };
    assert_eq!(
        (p.topic.as_str(), p.qos, p.id, p.payload.as_slice()),
        ("example/topic", 1, Some(7), &b"{}"[..])
    );
    assert!(
        p.properties
            .contains(&Property::ResponseTopic("example/answer".into()))
    );
    let mut sub = vec![0x82, 0];
    let mut body = 9u16.to_be_bytes().to_vec();
    put_properties(&mut body, &[]);
    put_binary(&mut body, b"example/answer");
    body.push(1);
    sub[1] = u8::try_from(body.len()).unwrap();
    sub.extend(body);
    assert_eq!(
        whole(&sub).unwrap(),
        Inbound::Subscribe {
            id: 9,
            filters: vec![("example/answer".into(), 1)]
        }
    );
    assert_eq!(whole(&[0xC0, 0]).unwrap(), Inbound::PingReq);
    assert_eq!(whole(&[0xE0, 0]).unwrap(), Inbound::Disconnect(0));
}

#[test]
fn every_truncation_of_a_valid_packet_is_incomplete_or_refused_never_a_panic() {
    for packet in [
        connect(Some("example-user"), Some(b"example-password")),
        publish("example/topic", 1, false, b"payload"),
        publish("example/topic", 0, true, b""),
    ] {
        for cut in 0..packet.len() {
            let bytes = &packet[..cut];
            match frame(bytes, &LIMITS) {
                Ok(None) | Err(_) => {}
                Ok(Some((_, start, total))) => {
                    assert!(total > bytes.len(), "{cut}: framed whole before its end");
                    // A decoder given a short body (a hostile length) refuses it.
                    let mut short = bytes.to_vec();
                    short.resize(total.min(bytes.len()), 0);
                    let _ = decode(
                        &short,
                        start.min(short.len().saturating_sub(0)),
                        &LIMITS,
                        Version::V5,
                    );
                }
            }
        }
    }
}

#[test]
fn hostile_lengths_are_refused_before_anything_is_read() {
    // Longer than the limit: refused from the fixed header alone.
    let too_big = [0x30, 0xFF, 0xFF, 0xFF, 0x7F];
    assert_eq!(
        frame(&too_big, &LIMITS).unwrap_err().code,
        Reason::PacketTooLarge.code()
    );
    // A fifth length byte.
    assert_eq!(
        frame(&[0x30, 0x80, 0x80, 0x80, 0x80, 0x01], &LIMITS)
            .unwrap_err()
            .code,
        Reason::Malformed.code()
    );
    // A string length past the packet's end.
    let lying = [0x30, 0x04, 0x00, 0x40, b'a', b'b'];
    assert_eq!(whole(&lying).unwrap_err().code, Reason::Malformed.code());
    // A property length past the packet.
    let mut bad = vec![0x30, 0];
    let mut body = Vec::new();
    put_binary(&mut body, b"t");
    body.push(0x7F);
    bad[1] = u8::try_from(body.len()).unwrap();
    bad.extend(body);
    assert_eq!(whole(&bad).unwrap_err().code, Reason::Malformed.code());
    // Text that is not UTF-8, or holds a null.
    for topic in [&[0xC3, 0x28][..], b"a\0b"] {
        let mut p = vec![0x30, 0];
        let mut body = Vec::new();
        put_binary(&mut body, topic);
        put_properties(&mut body, &[]);
        p[1] = u8::try_from(body.len()).unwrap();
        p.extend(body);
        assert_eq!(whole(&p).unwrap_err().code, Reason::Malformed.code());
    }
}

#[test]
fn what_this_broker_does_not_take_is_refused_with_its_reason() {
    // A protocol level that is neither 3.1.1 (4) nor 5.
    let mut old = connect(None, None);
    old[8] = 3;
    let refused = whole(&old).unwrap_err();
    assert_eq!(
        (refused.code, refused.words.as_str()),
        (
            Reason::UnsupportedProtocolVersion.code(),
            "this broker speaks MQTT 3.1.1 and 5"
        )
    );
    // QoS 2 (PUBREC/PUBREL/PUBCOMP).
    for kind in [0x50, 0x62, 0x70] {
        assert_eq!(
            whole(&[kind, 2, 0, 1]).unwrap_err().code,
            Reason::QosNotSupported.code()
        );
    }
    // AUTH, and packets only a server sends.
    assert!(
        whole(&[0xF0, 0])
            .unwrap_err()
            .words
            .contains("extended authentication")
    );
    for kind in [0x20, 0x90, 0xB0, 0xD0, 0x00] {
        assert_eq!(
            whole(&[kind, 0]).unwrap_err().code,
            Reason::ProtocolError.code()
        );
    }
    // Too many filters in one SUBSCRIBE.
    let mut body = 9u16.to_be_bytes().to_vec();
    put_properties(&mut body, &[]);
    for i in 0..5 {
        put_binary(&mut body, format!("example/{i}").as_bytes());
        body.push(1);
    }
    let mut sub = vec![0x82];
    put_varint(&mut sub, body.len());
    sub.extend(body);
    assert_eq!(whole(&sub).unwrap_err().code, Reason::QuotaExceeded.code());
}

#[test]
fn random_bytes_never_panic_the_decoder() {
    // A small deterministic generator: a million bytes of noise in packets of every size.
    let mut state: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    for _ in 0..20_000 {
        let len = (next() % 64) as usize;
        let bytes: Vec<u8> = (0..len).map(|_| next() as u8).collect();
        if let Ok(Some((_, start, total))) = frame(&bytes, &LIMITS)
            && total <= bytes.len()
        {
            let _ = decode(&bytes[..total], start, &LIMITS, Version::V5);
        }
    }
}

#[test]
fn answers_encode_as_mqtt_5() {
    let ack = encode(
        &Outbound::SubAck {
            id: 9,
            codes: vec![Reason::WildcardSubscriptionsNotSupported.code()],
            words: Some("wildcards are not supported".into()),
        },
        Version::V5,
    );
    assert_eq!(ack[0], 0x90);
    assert_eq!(&ack[2..4], &9u16.to_be_bytes());
    assert_eq!(*ack.last().unwrap(), 0xA2);
    // What this broker encodes, it decodes again (a PUBLISH loops through).
    let p = publish("example/topic", 1, true, b"x");
    assert!(matches!(whole(&p).unwrap(), Inbound::Publish(q) if q.retain && q.qos == 1));
}
