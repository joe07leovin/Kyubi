//! The S7 reader against an in-process S7comm simulator.
#![allow(clippy::unwrap_used)]
use super::*;
use std::sync::{Arc, Mutex};
use tokio::net::TcpListener;

#[derive(Default)]
struct Plc {
    /// Area code and DB to bytes.
    memory: BTreeMap<(u8, u16), Vec<u8>>,
    /// Refuse the ISO connection (S7comm-plus only).
    refuse_connection: bool,
    /// Refuse Read Var with an error class (PUT/GET off).
    put_get_off: bool,
    /// Optimized DBs: an item there answers "object does not exist".
    optimized: Vec<u16>,
    /// Functions seen in jobs.
    functions: Vec<u8>,
    /// Items per read request seen.
    items: Vec<usize>,
}

fn ack(reference: u16, params: &[u8], data: &[u8], error: (u8, u8)) -> Vec<u8> {
    let mut s7 = vec![0x32, 3, 0, 0];
    s7.extend(reference.to_be_bytes());
    s7.extend(u16::try_from(params.len()).unwrap().to_be_bytes());
    s7.extend(u16::try_from(data.len()).unwrap().to_be_bytes());
    s7.extend([error.0, error.1]);
    s7.extend(params);
    s7.extend(data);
    let mut cotp = vec![2, 0xF0, 0x80];
    cotp.extend(s7);
    tpkt(&cotp)
}

async fn frame(socket: &mut tokio::net::TcpStream) -> Option<Vec<u8>> {
    let mut head = [0u8; 4];
    socket.read_exact(&mut head).await.ok()?;
    let mut rest = vec![0; usize::from(u16::from_be_bytes([head[2], head[3]])) - 4];
    socket.read_exact(&mut rest).await.ok()?;
    Some(rest)
}

async fn simulator(plc: Arc<Mutex<Plc>>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap().to_string();
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            let plc = plc.clone();
            tokio::spawn(async move {
                let Some(cr) = frame(&mut socket).await else {
                    return;
                };
                assert_eq!(cr[1], 0xE0, "a connection request first");
                if plc.lock().unwrap().refuse_connection {
                    return;
                }
                socket
                    .write_all(&tpkt(&[0x11, 0xD0, 0, 1, 0, 1, 0]))
                    .await
                    .unwrap();
                while let Some(body) = frame(&mut socket).await {
                    let s7 = &body[3..];
                    let reference = u16::from_be_bytes([s7[4], s7[5]]);
                    let plen = usize::from(u16::from_be_bytes([s7[6], s7[7]]));
                    let p = &s7[10..10 + plen];
                    let reply = {
                        let mut plc = plc.lock().unwrap();
                        plc.functions.push(p[0]);
                        match p[0] {
                            0xF0 => ack(reference, &[0xF0, 0, 0, 1, 0, 1, 0x01, 0xE0], &[], (0, 0)),
                            0x04 if plc.put_get_off => ack(reference, &[], &[], (0x81, 0x04)),
                            0x04 => {
                                let count = usize::from(p[1]);
                                plc.items.push(count);
                                let mut data = Vec::new();
                                for i in 0..count {
                                    let item = &p[2 + 12 * i..14 + 12 * i];
                                    let (transport, length) = (
                                        item[3],
                                        usize::from(u16::from_be_bytes([item[4], item[5]])),
                                    );
                                    let db = u16::from_be_bytes([item[6], item[7]]);
                                    let area = item[8];
                                    let address =
                                        u32::from_be_bytes([0, item[9], item[10], item[11]])
                                            as usize;
                                    let memory = plc.memory.get(&(area, db)).cloned();
                                    let mut value = match memory {
                                        _ if plc.optimized.contains(&db) && area == 0x84 => {
                                            vec![0x0A, 0, 0, 0]
                                        }
                                        None => vec![0x0A, 0, 0, 0],
                                        Some(m) if transport == 1 => {
                                            let bit = m
                                                .get(address / 8)
                                                .map_or(0, |b| b >> (address % 8) & 1);
                                            vec![0xFF, 3, 0, 1, bit]
                                        }
                                        Some(m) => {
                                            let start = address / 8;
                                            let bytes =
                                                m.get(start..start + length).map(<[u8]>::to_vec);
                                            match bytes {
                                                Some(b) => {
                                                    let mut v = vec![0xFF, 4];
                                                    v.extend(
                                                        u16::try_from(length * 8)
                                                            .unwrap()
                                                            .to_be_bytes(),
                                                    );
                                                    v.extend(b);
                                                    v
                                                }
                                                None => vec![0x05, 0, 0, 0],
                                            }
                                        }
                                    };
                                    if i + 1 < count && value.len() % 2 == 1 {
                                        value.push(0);
                                    }
                                    data.extend(value);
                                }
                                ack(
                                    reference,
                                    &[0x04, u8::try_from(count).unwrap()],
                                    &data,
                                    (0, 0),
                                )
                            }
                            _ => ack(reference, &[], &[], (0x81, 0x04)),
                        }
                    };
                    socket.write_all(&reply).await.unwrap();
                }
            });
        }
    });
    address
}

fn draft(endpoint: &str, points: &[&str], symbols: &str) -> SetupDraft {
    let mut s = DOCUMENTS.declaration().unwrap().initial_draft().unwrap();
    s.values.insert("endpoint".into(), endpoint.into());
    s.values
        .insert("points".into(), serde_json::to_string(points).unwrap());
    s.values.insert("symbols".into(), symbols.into());
    s
}

fn image() -> Arc<Mutex<Plc>> {
    let mut plc = Plc::default();
    let mut db1 = vec![0u8; 16];
    db1[0..4].copy_from_slice(&21.5f32.to_be_bytes());
    db1[4] = 0b0000_0100;
    db1[6..8].copy_from_slice(&(-7i16).to_be_bytes());
    plc.memory.insert((0x84, 1), db1);
    plc.memory.insert((0x83, 0), vec![0x12, 0x34, 0b1]);
    plc.memory.insert((0x81, 0), vec![0b10]);
    Arc::new(Mutex::new(plc))
}

fn payloads(events: &[WireEvent]) -> BTreeMap<String, Vec<u8>> {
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

fn seal(t: Typed) -> Vec<u8> {
    kyubi_clr::seal::seal(&t).1.as_bytes().to_vec()
}

#[test]
fn addresses_parse_and_hostile_ones_are_refused() {
    let p = Point::parse("DB1.DBD0:REAL").unwrap();
    assert_eq!((p.area, p.byte, p.kind), (Area::Db(1), 0, Kind::Real));
    assert_eq!(Point::parse("db1.dbx4.2").unwrap().bit, 2);
    assert_eq!(Point::parse("MW10").unwrap().kind, Kind::Word);
    assert_eq!(
        Point::parse("I0.1").unwrap(),
        Point {
            area: Area::Inputs,
            byte: 0,
            bit: 1,
            kind: Kind::Bool
        }
    );
    assert_eq!(
        Point::parse("E0.1").unwrap().area,
        Area::Inputs,
        "German mnemonics"
    );
    assert_eq!(Point::parse("QB2").unwrap().encoding(), "u8");
    for hostile in [
        "DB0.DBW0",
        "DB1.DBX0.8",
        "MW10:REAL",
        "MD4:INT",
        "M0.0:WORD",
        "T1",
        "DB1.DBW",
        "MW-1",
        "DB1.DBW0;rm",
        "MD99999999",
        "",
    ] {
        assert!(Point::parse(hostile).is_err(), "{hostile}");
    }
}

#[test]
fn only_connection_setup_and_read_var_are_built() {
    let cr = connect_request(0, 1);
    assert_eq!(&cr[..4], &[3, 0, 0, 22]);
    assert_eq!(cr[5], 0xE0);
    assert_eq!(cr[18], 1, "called TSAP rack 0 slot 1");
    assert_eq!(connect_request(0, 2)[18], 2);
    let setup = setup_request(1, 480);
    assert_eq!(setup[17], 0xF0);
    let read = read_request(2, &[Point::parse("DB1.DBD0:REAL").unwrap()]);
    assert_eq!(read[17], 0x04, "Read Var");
    assert_eq!(
        &read[19..31],
        &[0x12, 0x0A, 0x10, 2, 0, 4, 0, 1, 0x84, 0, 0, 0]
    );
}

#[test]
fn requests_hold_their_items_within_the_pdu() {
    let l = limits().unwrap();
    let points: Vec<Point> = (0..40)
        .map(|i| Point::parse(&format!("MD{}", i * 4)).unwrap())
        .collect();
    let plan = plan(&points, &l, 240);
    assert!(plan.iter().all(|r| r.len() <= l.items_per_request));
    assert_eq!(plan.iter().map(Vec::len).sum::<usize>(), 40);
    assert!(plan.len() >= 3, "{plan:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn data_blocks_markers_and_inputs_read_by_address_and_by_symbol() {
    let plc = image();
    let endpoint = simulator(plc.clone()).await;
    let s = draft(
        &endpoint,
        &[
            "DB1.DBD0:REAL",
            "DB1.DBX4.2",
            "DB1.DBW6:INT",
            "MW0",
            "M2.0",
            "I0.1",
            "Tank_Level",
        ],
        r#"{"Tank_Level": "%DB1.DBD0:REAL"}"#,
    );
    let channels = Peer::channels(&s).unwrap();
    let (mut peer, versions) = Peer::open(&s, &CredentialValues::default()).await.unwrap();
    assert_eq!(versions[0].version.as_deref(), Some("s7comm"));
    let got = payloads(&peer.poll(&channels).await.unwrap());
    assert_eq!(got["DB1.DBD0:REAL"], seal(Typed::F32(21.5)));
    assert_eq!(
        got["Tank_Level"],
        seal(Typed::F32(21.5)),
        "a symbol from the TIA tag table"
    );
    assert_eq!(got["DB1.DBX4.2"], seal(Typed::Bool(true)));
    assert_eq!(got["DB1.DBW6:INT"], seal(Typed::I16(-7)));
    assert_eq!(got["MW0"], seal(Typed::U16(0x1234)));
    assert_eq!(got["M2.0"], seal(Typed::Bool(true)));
    assert_eq!(got["I0.1"], seal(Typed::Bool(true)));
    let plc = plc.lock().unwrap();
    assert!(
        plc.functions.iter().all(|f| matches!(f, 0xF0 | 0x04)),
        "setup and Read Var only: {:?}",
        plc.functions
    );
    assert_eq!(
        plc.items.last(),
        Some(&7),
        "one request for all seven points"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn put_get_off_optimized_blocks_and_s7comm_plus_only_are_explained_not_forced() {
    // PUT/GET off: the read job is refused.
    let plc = image();
    plc.lock().unwrap().put_get_off = true;
    let endpoint = simulator(plc.clone()).await;
    let s = draft(&endpoint, &["MW0"], "{}");
    assert_eq!(
        Peer::open(&s, &CredentialValues::default())
            .await
            .unwrap_err(),
        SourceFailure::Unsupported
    );
    assert!(Refusal::PutGet.words().contains("PUT/GET"));
    // An optimized data block: no such object by address.
    let plc = image();
    plc.lock().unwrap().optimized.push(1);
    let endpoint = simulator(plc.clone()).await;
    let s = draft(&endpoint, &["DB1.DBD0:REAL"], "{}");
    assert_eq!(
        Peer::open(&s, &CredentialValues::default())
            .await
            .unwrap_err(),
        SourceFailure::Configuration
    );
    assert!(Refusal::Address.words().contains("optimized"));
    // S7comm-plus only: the ISO connection is refused.
    let plc = image();
    plc.lock().unwrap().refuse_connection = true;
    let endpoint = simulator(plc).await;
    let s = draft(&endpoint, &["MW0"], "{}");
    assert_eq!(
        Peer::open(&s, &CredentialValues::default())
            .await
            .unwrap_err(),
        SourceFailure::Unsupported
    );
    assert!(Refusal::Connection.words().contains("OPC UA"));
    // A symbol nobody declared, a slot beyond the rack, credentials: refused before any I/O.
    assert!(Peer::channels(&draft(&endpoint, &["Nowhere"], "{}")).is_err());
    let mut bad = draft(&endpoint, &["MW0"], "{}");
    bad.values.insert("slot".into(), "40".into());
    assert!(Peer::channels(&bad).is_err());
}

#[test]
fn replies_that_do_not_answer_are_refused() {
    let good = ack(5, &[4, 1], &[0xFF, 4, 0, 16, 0x12, 0x34], (0, 0));
    assert_eq!(read_reply(&good, 5, 1).unwrap()[0], Ok(vec![0x12, 0x34]));
    assert!(read_reply(&good, 6, 1).is_err(), "another job's reply");
    assert!(read_reply(&good, 5, 2).is_err(), "another count");
    assert!(read_reply(&good[..good.len() - 1], 5, 1).is_err(), "cut");
    assert_eq!(
        read_reply(&ack(5, &[4, 1], &[0x0A, 0, 0, 0], (0, 0)), 5, 1).unwrap()[0],
        Err(Refusal::Address)
    );
    assert!(read_reply(&ack(5, &[], &[], (0x81, 4)), 5, 1).is_err());
}
