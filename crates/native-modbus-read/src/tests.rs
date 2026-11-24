//! The Modbus reader against an in-process simulator (Modbus TCP and RTU through a gateway).
#![allow(clippy::unwrap_used)]
use super::*;
use std::sync::{Arc, Mutex};
use tokio::net::TcpListener;

fn limits_() -> Limits {
    limits().unwrap()
}

/// A device image: per unit, 65536 registers (holding = input image) and coils.
#[derive(Default)]
struct Image {
    registers: BTreeMap<(u8, u16), u16>,
    coils: BTreeMap<(u8, u16), bool>,
    /// Requests seen: (unit, function, start, count).
    seen: Vec<(u8, u8, u16, u16)>,
    /// Answer every request with this exception code.
    exception: Option<u8>,
    /// Device identification objects.
    identity: Vec<(u8, String)>,
}

fn answer(image: &Mutex<Image>, unit: u8, pdu: &[u8]) -> Vec<u8> {
    let mut image = image.lock().unwrap();
    let function = pdu[0];
    if function == 0x2B && pdu.len() == 4 && pdu[1] == 0x0E {
        image.seen.push((unit, function, 0, 0));
        if image.identity.is_empty() {
            return vec![0xAB, 1];
        }
        let mut out = vec![
            0x2B,
            0x0E,
            1,
            0x01,
            0,
            0,
            u8::try_from(image.identity.len()).unwrap(),
        ];
        for (id, text) in image.identity.clone() {
            out.push(id);
            out.push(u8::try_from(text.len()).unwrap());
            out.extend(text.as_bytes());
        }
        return out;
    }
    let start = u16::from_be_bytes([pdu[1], pdu[2]]);
    let count = u16::from_be_bytes([pdu[3], pdu[4]]);
    image.seen.push((unit, function, start, count));
    if let Some(code) = image.exception {
        return vec![function | 0x80, code];
    }
    match function {
        3 | 4 => {
            let mut out = vec![function, u8::try_from(count * 2).unwrap()];
            for r in start..start + count {
                out.extend(
                    image
                        .registers
                        .get(&(unit, r))
                        .copied()
                        .unwrap_or(0)
                        .to_be_bytes(),
                );
            }
            out
        }
        1 | 2 => {
            let mut data = vec![0u8; usize::from(count).div_ceil(8)];
            for i in 0..count {
                if image
                    .coils
                    .get(&(unit, start + i))
                    .copied()
                    .unwrap_or(false)
                {
                    data[usize::from(i) / 8] |= 1 << (i % 8);
                }
            }
            let mut out = vec![function, u8::try_from(data.len()).unwrap()];
            out.extend(data);
            out
        }
        _ => vec![function | 0x80, 1],
    }
}

/// Serve the image on loopback with `framing`; the address.
async fn simulator(framing: Framing, image: Arc<Mutex<Image>>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap().to_string();
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            let image = image.clone();
            tokio::spawn(async move {
                loop {
                    match framing {
                        Framing::Tcp => {
                            let mut h = [0u8; 7];
                            if socket.read_exact(&mut h).await.is_err() {
                                return;
                            }
                            let len = usize::from(u16::from_be_bytes([h[4], h[5]]));
                            let mut pdu = vec![0; len - 1];
                            socket.read_exact(&mut pdu).await.unwrap();
                            let reply = answer(&image, h[6], &pdu);
                            let mut out = h[..4].to_vec();
                            out.extend(u16::try_from(reply.len() + 1).unwrap().to_be_bytes());
                            out.push(h[6]);
                            out.extend(reply);
                            socket.write_all(&out).await.unwrap();
                        }
                        Framing::RtuOverTcp => {
                            let mut f = [0u8; 8];
                            if socket.read_exact(&mut f).await.is_err() {
                                return;
                            }
                            assert_eq!(crc16(&f[..6]).to_le_bytes(), [f[6], f[7]]);
                            let mut out = vec![f[0]];
                            out.extend(answer(&image, f[0], &f[1..6]));
                            out.extend(crc16(&out).to_le_bytes());
                            socket.write_all(&out).await.unwrap();
                        }
                    }
                }
            });
        }
    });
    address
}

fn draft(endpoint: &str, framing: &str, points: &[&str], groups: &str) -> SetupDraft {
    let mut s = DOCUMENTS.declaration().unwrap().initial_draft().unwrap();
    s.values.insert("endpoint".into(), endpoint.into());
    s.values.insert("framing".into(), framing.into());
    s.values
        .insert("points".into(), serde_json::to_string(points).unwrap());
    s.values.insert("groups".into(), groups.into());
    s
}

fn typed(events: &[WireEvent]) -> Vec<(String, Vec<u8>)> {
    events
        .iter()
        .filter_map(|e| match e {
            WireEvent::Reading { sample, .. } => {
                Some((sample.channel.address.clone(), sample.payload.clone()))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn points_parse_and_hostile_addresses_are_refused() {
    let p = Point::parse("1/holding/100/float32/CDAB").unwrap();
    assert_eq!(
        (p.unit, p.table, p.register, p.kind, p.order),
        (1, Table::Holding, 100, Kind::F32, Order::Cdab)
    );
    assert_eq!(p.encoding(), "f32be");
    assert_eq!(Point::parse("7/coil/0/bool").unwrap().encoding(), "bool");
    assert_eq!(Point::parse("7/input/3/bit15").unwrap().kind, Kind::Bit(15));
    assert_eq!(
        Point::parse("7/holding/3/string8").unwrap().encoding(),
        "utf8"
    );
    for hostile in [
        "1/holding/65535/float32",
        "248/holding/0/uint16",
        "1/coil/0/float32",
        "1/holding/0/bool",
        "1/holding/0/uint16;rm -rf /",
        "1/holding/-1/uint16",
        "1/holding/0/bit16",
        "1/holding/0/string0",
        "1/holding/0/string126",
        "1/coil/0/bool/ABCD",
        "1/register/0/uint16",
        "1/holding/0/float32/ABDC",
        "1/holding/0",
        "",
    ] {
        assert!(Point::parse(hostile).is_err(), "{hostile}");
    }
}

#[test]
fn only_read_functions_are_ever_built_with_tcp_and_rtu_framing() {
    let batch = |table| Batch {
        unit: 1,
        table,
        start: 0,
        count: 10,
        members: vec![],
    };
    for table in [Table::Coil, Table::Discrete, Table::Holding, Table::Input] {
        let f = table.function();
        assert!((1..=4).contains(&f));
        assert_eq!(request(Framing::Tcp, 7, &batch(table))[7], f);
        assert_eq!(request(Framing::RtuOverTcp, 7, &batch(table))[1], f);
    }
    // MBAP: transaction, protocol 0, length 6, unit; then 03 0000 000A.
    assert_eq!(
        request(Framing::Tcp, 0x1234, &batch(Table::Holding)),
        [0x12, 0x34, 0, 0, 0, 6, 1, 3, 0, 0, 0, 10]
    );
    // The specification's own RTU example: 01 03 0000 000A C5CD.
    assert_eq!(
        request(Framing::RtuOverTcp, 0, &batch(Table::Holding)),
        [1, 3, 0, 0, 0, 10, 0xC5, 0xCD]
    );
}

#[test]
fn batches_stay_within_the_protocol_and_merge_only_close_points() {
    let l = limits_();
    let points: Vec<Point> = [
        "1/holding/0/uint16",
        "1/holding/2/float32",
        "1/holding/100/uint16",
        "2/holding/0/uint16",
        "1/coil/0/bool",
        "1/coil/1999/bool",
        "1/holding/200/float64",
        "1/holding/320/uint16",
    ]
    .iter()
    .map(|a| Point::parse(a).unwrap())
    .collect();
    let b = plan(&points, &l);
    let spans: Vec<(u8, Table, u16, u16)> = b
        .iter()
        .map(|b| (b.unit, b.table, b.start, b.count))
        .collect();
    assert_eq!(
        spans,
        [
            (1, Table::Coil, 0, 1),
            (1, Table::Coil, 1999, 1),
            (1, Table::Holding, 0, 4),
            (1, Table::Holding, 100, 1),
            (1, Table::Holding, 200, 4),
            (1, Table::Holding, 320, 1),
            (2, Table::Holding, 0, 1),
        ]
    );
    assert!(b.iter().all(|b| if b.table.bits() {
        b.count <= l.max_bits
    } else {
        b.count <= l.max_registers
    }));
}

#[test]
fn word_and_byte_orders_and_types_decode_exactly() {
    // 123.456f32 = 0x42F6E979: ABCD 42F6 E979; CDAB E979 42F6; BADC F642 79E9; DCBA 79E9 F642.
    for (order, wire) in [
        ("ABCD", [0x42, 0xF6, 0xE9, 0x79]),
        ("CDAB", [0xE9, 0x79, 0x42, 0xF6]),
        ("BADC", [0xF6, 0x42, 0x79, 0xE9]),
        ("DCBA", [0x79, 0xE9, 0xF6, 0x42]),
    ] {
        let p = Point::parse(&format!("1/holding/0/float32/{order}")).unwrap();
        assert_eq!(p.value(0, &wire).unwrap(), Typed::F32(123.456), "{order}");
    }
    let p = |a: &str| Point::parse(a).unwrap();
    assert_eq!(
        p("1/holding/1/int16")
            .value(0, &[0, 0, 0xFF, 0xFE])
            .unwrap(),
        Typed::I16(-2)
    );
    assert_eq!(
        p("1/holding/0/uint32").value(0, &[0, 1, 0, 2]).unwrap(),
        Typed::U32(65538)
    );
    assert_eq!(
        p("1/holding/0/bit3").value(0, &[0, 0b1000]).unwrap(),
        Typed::Bool(true)
    );
    assert_eq!(
        p("1/holding/0/string2").value(0, b"AB C").unwrap(),
        Typed::Utf8("AB C".into())
    );
    assert_eq!(
        p("1/coil/9/bool").value(0, &[0, 0b10]).unwrap(),
        Typed::Bool(true)
    );
    // A reply shorter than its points is refused, never read past.
    assert!(p("1/holding/0/float64").value(0, &[0, 0]).is_err());
}

#[test]
fn replies_that_do_not_answer_the_request_are_refused() {
    let batch = Batch {
        unit: 1,
        table: Table::Holding,
        start: 0,
        count: 2,
        members: vec![],
    };
    assert_eq!(
        reply_data(&batch, 1, &[3, 4, 0, 1, 0, 2]).unwrap(),
        [0, 1, 0, 2]
    );
    assert!(
        reply_data(&batch, 2, &[3, 4, 0, 1, 0, 2]).is_err(),
        "another unit"
    );
    assert!(
        reply_data(&batch, 1, &[4, 4, 0, 1, 0, 2]).is_err(),
        "another function"
    );
    assert!(reply_data(&batch, 1, &[3, 2, 0, 1]).is_err(), "short");
    assert!(reply_data(&batch, 1, &[3, 4, 0, 1, 0]).is_err(), "cut");
    assert_eq!(
        reply_data(&batch, 1, &[0x83, 2]).unwrap_err(),
        SourceFailure::Configuration
    );
    assert_eq!(
        reply_data(&batch, 1, &[0x83, 6]).unwrap_err(),
        SourceFailure::Disconnected
    );
    assert!(reply_data(&batch, 1, &[]).is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn many_units_through_one_gateway_in_batches_over_tcp_and_rtu() {
    for framing in [Framing::Tcp, Framing::RtuOverTcp] {
        let image = Arc::new(Mutex::new(Image::default()));
        {
            let mut i = image.lock().unwrap();
            let f = 230.5f32.to_be_bytes();
            i.registers
                .insert((1, 10), u16::from_be_bytes([f[2], f[3]]));
            i.registers
                .insert((1, 11), u16::from_be_bytes([f[0], f[1]]));
            i.registers.insert((1, 12), 3);
            i.registers.insert((9, 0), 0xFFFF);
            i.coils.insert((9, 5), true);
        }
        let endpoint = simulator(framing, image.clone()).await;
        let s = draft(
            &endpoint,
            framing.label(),
            &[
                "1/holding/10/float32/CDAB",
                "1/holding/12/uint16",
                "9/input/0/int16",
                "9/coil/5/bool",
            ],
            "[]",
        );
        let channels = Peer::channels(&s).unwrap();
        let (mut peer, versions) = Peer::open(&s, &CredentialValues::default()).await.unwrap();
        assert_eq!(versions[0].version.as_deref(), Some(framing.label()));
        image.lock().unwrap().seen.clear();
        let got = typed(&peer.poll(&channels).await.unwrap());
        let seal = |t: Typed| kyubi_clr::seal::seal(&t).1.as_bytes().to_vec();
        let want: BTreeMap<String, Vec<u8>> = [
            ("1/holding/10/float32/CDAB", seal(Typed::F32(230.5))),
            ("1/holding/12/uint16", seal(Typed::U16(3))),
            ("9/input/0/int16", seal(Typed::I16(-1))),
            ("9/coil/5/bool", seal(Typed::Bool(true))),
        ]
        .into_iter()
        .map(|(a, b)| (a.to_owned(), b))
        .collect();
        assert_eq!(
            got.into_iter().collect::<BTreeMap<_, _>>(),
            want,
            "{framing:?}"
        );
        // Three requests: unit 1 holding 10..13 in one batch, unit 9 coils, unit 9 inputs.
        let seen = image.lock().unwrap().seen.clone();
        assert_eq!(seen.len(), 3, "{seen:?}");
        assert!(seen.contains(&(1, 3, 10, 3)));
        assert!(
            seen.iter().all(|s| (1..=4).contains(&s.1)),
            "read functions only"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn polling_groups_hold_their_points_to_their_rate() {
    let image = Arc::new(Mutex::new(Image::default()));
    let endpoint = simulator(Framing::Tcp, image.clone()).await;
    let s = draft(
        &endpoint,
        "tcp",
        &["1/holding/0/uint16", "1/holding/500/uint16"],
        r#"[{"every_ms": 60000, "points": ["1/holding/500/uint16"]}]"#,
    );
    let channels = Peer::channels(&s).unwrap();
    let (mut peer, _) = Peer::open(&s, &CredentialValues::default()).await.unwrap();
    let first = typed(&peer.poll(&channels).await.unwrap());
    let second = typed(&peer.poll(&channels).await.unwrap());
    assert_eq!(first.len(), 2);
    assert_eq!(second.len(), 1, "the slow group waits its minute");
    assert_eq!(second[0].0, "1/holding/0/uint16");
    // A group faster than the policy allows, or a point in two groups, is refused.
    let fast = draft(
        &endpoint,
        "tcp",
        &["1/holding/0/uint16"],
        r#"[{"every_ms": 1, "points": ["1/holding/0/uint16"]}]"#,
    );
    assert!(Peer::channels(&fast).is_err());
    let twice = draft(
        &endpoint,
        "tcp",
        &["1/holding/0/uint16"],
        r#"[{"every_ms": 1000, "points": ["1/holding/0/uint16"]}, {"every_ms": 2000, "points": ["1/holding/0/uint16"]}]"#,
    );
    assert!(Peer::channels(&twice).is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn exceptions_and_a_silent_device_fail_the_poll_plainly() {
    let image = Arc::new(Mutex::new(Image::default()));
    let endpoint = simulator(Framing::Tcp, image.clone()).await;
    let s = draft(&endpoint, "tcp", &["1/holding/0/uint16"], "[]");
    let channels = Peer::channels(&s).unwrap();
    let (mut peer, _) = Peer::open(&s, &CredentialValues::default()).await.unwrap();
    image.lock().unwrap().exception = Some(2);
    assert_eq!(
        peer.poll(&channels).await.unwrap_err(),
        SourceFailure::Configuration
    );
    image.lock().unwrap().exception = Some(6);
    assert_eq!(
        peer.poll(&channels).await.unwrap_err(),
        SourceFailure::Disconnected
    );
    // A peer that never answers: the poll ends at the policy's timeout.
    let quiet = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = quiet.local_addr().unwrap().to_string();
    tokio::spawn(async move {
        let _held = quiet.accept().await;
        tokio::time::sleep(Duration::from_secs(30)).await;
    });
    let s = draft(&address, "tcp", &["1/holding/0/uint16"], "[]");
    let started = Instant::now();
    assert!(Peer::open(&s, &CredentialValues::default()).await.is_err());
    assert!(started.elapsed() < Duration::from_secs(10));
    // Credentials are never taken: Modbus has none.
    let mut c = CredentialValues::default();
    c.insert(
        "password".into(),
        kyubi_credentials::SecretValue::new("EXAMPLE".into(), 64.try_into().unwrap()).unwrap(),
    );
    assert!(Peer::open(&s, &c).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn identity_first_then_a_bounded_probe_reports_what_it_saw() {
    let image = Arc::new(Mutex::new(Image::default()));
    {
        let mut i = image.lock().unwrap();
        i.identity = vec![
            (0, "EXAMPLE".into()),
            (1, "EXAMPLE-EM3".into()),
            (2, "1.0".into()),
        ];
        i.registers.insert((1, 101), 7);
    }
    let endpoint = simulator(Framing::Tcp, image.clone()).await;
    let mut s = draft(&endpoint, "tcp", &["1/holding/0/uint16"], "[]");
    s.values.insert("probe".into(), "1/holding/100/4".into());
    let (mut peer, _) = Peer::open(&s, &CredentialValues::default()).await.unwrap();
    image.lock().unwrap().seen.clear();
    let started = Instant::now();
    let browsed = peer.browse(&s).await.unwrap();
    assert_eq!(browsed.len(), 5, "the declared point and the four probed");
    let names = peer.names();
    let r101 = names
        .iter()
        .find(|n| n.channel.address == "1/holding/101/uint16")
        .unwrap();
    assert_eq!(r101.properties["probe.values"], "7,7,7");
    assert_eq!(r101.properties["identity.vendor"], "EXAMPLE");
    assert_eq!(r101.properties["identity.product_code"], "EXAMPLE-EM3");
    // Bounded: one identification and one read per round, paced.
    let seen = image.lock().unwrap().seen.clone();
    let l = limits_();
    assert_eq!(seen.len(), 1 + l.probe_rounds as usize, "{seen:?}");
    assert!(seen.iter().all(|s| matches!(s.1, 3 | 0x2B)), "reads only");
    assert!(
        started.elapsed() >= Duration::from_millis(l.probe_pause_ms * u64::from(l.probe_rounds))
    );
    // A device without identification still gets probed.
    image.lock().unwrap().identity.clear();
    peer.browse(&s).await.unwrap();
    assert!(!peer.names()[0].properties.contains_key("identity.vendor"));
    // Over the bound, or malformed, a probe is refused.
    for bad in [
        "1/holding/0/100000",
        "1/holding/65535/2",
        "1/holding/0/0",
        "1/holding/0",
        "x/holding/0/1",
    ] {
        s.values.insert("probe".into(), bad.into());
        assert!(peer.browse(&s).await.is_err(), "{bad}");
    }
}

#[test]
fn identification_replies_are_parsed_or_refused() {
    let ok = [
        0x2B, 0x0E, 1, 1, 0, 0, 2, 0, 3, b'A', b'B', b'C', 1, 1, b'X',
    ];
    let objects = discovery::identification(&ok).unwrap();
    assert_eq!(objects[&0], "ABC");
    assert_eq!(objects[&1], "X");
    assert!(discovery::identification(&[0xAB, 1]).is_err());
    assert!(
        discovery::identification(&[0x2B, 0x0E, 1, 1, 0, 0, 2, 0, 30, b'A']).is_err(),
        "cut"
    );
    assert_eq!(
        discovery::identification_request(5, 9),
        [0, 5, 0, 0, 0, 5, 9, 0x2B, 0x0E, 1, 0]
    );
}
