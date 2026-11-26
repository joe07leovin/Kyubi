//! The Logix reader against an in-process EtherNet/IP simulator.
#![allow(clippy::unwrap_used)]
use super::*;
use std::sync::{Arc, Mutex};
use tokio::net::TcpListener;

#[derive(Default)]
struct Controller {
    /// Tag path to (type code, little-endian data).
    tags: BTreeMap<String, (u16, Vec<u8>)>,
    /// Symbol list for browse: (name, type word).
    symbols: Vec<(String, u16)>,
    /// Services seen (inside Unconnected Send and packets).
    services: Vec<u8>,
    /// Requests per packet seen.
    packets: Vec<usize>,
    /// Refuse the session.
    refuse_session: bool,
    /// Browse answers this many symbols per reply.
    page: usize,
}

/// Decode a request path back to a tag name (the reader's own segments, read independently).
fn tag_of(path: &[u8]) -> String {
    let mut out = String::new();
    let mut i = 0;
    while i < path.len() {
        match path[i] {
            0x91 => {
                let n = usize::from(path[i + 1]);
                if !out.is_empty() {
                    out.push('.');
                }
                out.push_str(std::str::from_utf8(&path[i + 2..i + 2 + n]).unwrap());
                i += 2 + n + n % 2;
            }
            0x28 => {
                out.push_str(&format!("[{}]", path[i + 1]));
                i += 2;
            }
            _ => return String::new(),
        }
    }
    out
}

fn read_tag_reply(c: &mut Controller, request: &[u8]) -> Vec<u8> {
    c.services.push(request[0]);
    let words = usize::from(request[1]);
    let path = &request[2..2 + words * 2];
    match c.tags.get(&tag_of(path)) {
        Some((code, data)) => {
            let mut out = vec![0xCC, 0, 0, 0];
            out.extend(code.to_le_bytes());
            out.extend(data);
            out
        }
        // 0x04 path segment error (no such tag).
        None => vec![0xCC, 0, 0x04, 0],
    }
}

fn answer(c: &mut Controller, cip: &[u8]) -> Vec<u8> {
    match cip[0] {
        0x52 => {
            c.services.push(0x52);
            let len = usize::from(u16::from_le_bytes([cip[8], cip[9]]));
            answer(c, &cip[10..10 + len])
        }
        0x0A => {
            c.services.push(0x0A);
            let body = &cip[6..];
            let n = usize::from(u16::from_le_bytes([body[0], body[1]]));
            c.packets.push(n);
            let offsets: Vec<usize> = (0..n)
                .map(|i| usize::from(u16::from_le_bytes([body[2 + 2 * i], body[3 + 2 * i]])))
                .collect();
            let replies: Vec<Vec<u8>> = (0..n)
                .map(|i| {
                    let end = offsets.get(i + 1).copied().unwrap_or(body.len());
                    read_tag_reply(c, &body[offsets[i]..end])
                })
                .collect();
            let failed = replies.iter().any(|r| r[2] != 0);
            let mut out = vec![0x8A, 0, if failed { 0x1E } else { 0 }, 0];
            out.extend(u16::try_from(n).unwrap().to_le_bytes());
            let mut offset = 2 + 2 * n;
            for r in &replies {
                out.extend(u16::try_from(offset).unwrap().to_le_bytes());
                offset += r.len();
            }
            for r in replies {
                out.extend(r);
            }
            out
        }
        0x4C => read_tag_reply(c, cip),
        0x55 => {
            c.services.push(0x55);
            let start = u32::from_le_bytes([cip[6], cip[7], cip[8], cip[9]]) as usize;
            let page: Vec<(usize, &(String, u16))> = c
                .symbols
                .iter()
                .enumerate()
                .skip(start)
                .take(c.page.max(1))
                .collect();
            let more = start + page.len() < c.symbols.len();
            let mut out = vec![0xD5, 0, if more { 6 } else { 0 }, 0];
            for (i, (name, ty)) in page {
                out.extend(u32::try_from(i).unwrap().to_le_bytes());
                out.extend(u16::try_from(name.len()).unwrap().to_le_bytes());
                out.extend(name.as_bytes());
                out.extend(ty.to_le_bytes());
            }
            out
        }
        // Anything else: service not supported (0x08).
        service => {
            c.services.push(service);
            vec![service | 0x80, 0, 0x08, 0]
        }
    }
}

async fn simulator(controller: Arc<Mutex<Controller>>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap().to_string();
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            let controller = controller.clone();
            tokio::spawn(async move {
                loop {
                    let mut head = [0u8; 24];
                    if socket.read_exact(&mut head).await.is_err() {
                        return;
                    }
                    let mut data = vec![0; usize::from(u16::from_le_bytes([head[2], head[3]]))];
                    socket.read_exact(&mut data).await.unwrap();
                    let command = u16::from_le_bytes([head[0], head[1]]);
                    let reply = match command {
                        0x65 if controller.lock().unwrap().refuse_session => {
                            let mut r = encapsulation(0x65, 0, &[1, 0, 0, 0]);
                            r[8] = 0x69;
                            r
                        }
                        0x65 => encapsulation(0x65, 0x1234_5678, &[1, 0, 0, 0]),
                        0x6F => {
                            let len = usize::from(u16::from_le_bytes([data[14], data[15]]));
                            let cip = &data[16..16 + len];
                            let reply = answer(&mut controller.lock().unwrap(), cip);
                            let mut d = vec![0u8; 4];
                            d.extend(0u16.to_le_bytes());
                            d.extend(2u16.to_le_bytes());
                            d.extend([0, 0, 0, 0]);
                            d.extend(0x00B2u16.to_le_bytes());
                            d.extend(u16::try_from(reply.len()).unwrap().to_le_bytes());
                            d.extend(reply);
                            encapsulation(
                                0x6F,
                                u32::from_le_bytes([head[4], head[5], head[6], head[7]]),
                                &d,
                            )
                        }
                        _ => return,
                    };
                    socket.write_all(&reply).await.unwrap();
                }
            });
        }
    });
    address
}

fn plant() -> Arc<Mutex<Controller>> {
    let mut c = Controller {
        page: 2,
        ..Default::default()
    };
    c.tags
        .insert("Tank_Level".into(), (0xCA, 3.25f32.to_le_bytes().to_vec()));
    c.tags
        .insert("Program:MainProgram.Pump_Run".into(), (0xC1, vec![1]));
    c.tags.insert(
        "Recipe.Speed".into(),
        (0xC4, (-1500i32).to_le_bytes().to_vec()),
    );
    c.tags
        .insert("Temps[3]".into(), (0xCA, 71.5f32.to_le_bytes().to_vec()));
    c.symbols = vec![
        ("Tank_Level".into(), 0xCA),
        ("Recipe".into(), 0x8F00 | 0x0123),
        ("Temps".into(), 0x2000 | 0xCA),
        ("__SystemTag".into(), 0xC4),
        ("Count".into(), 0xC4),
    ];
    Arc::new(Mutex::new(c))
}

fn draft(endpoint: &str, slot: &str, points: &[&str]) -> SetupDraft {
    let mut s = DOCUMENTS.declaration().unwrap().initial_draft().unwrap();
    s.values.insert("endpoint".into(), endpoint.into());
    s.values.insert("slot".into(), slot.into());
    s.values
        .insert("points".into(), serde_json::to_string(points).unwrap());
    s
}

fn seal(t: Typed) -> Vec<u8> {
    kyubi_clr::seal::seal(&t).1.as_bytes().to_vec()
}

#[test]
fn tag_paths_and_hostile_names() {
    assert_eq!(path("Tank").unwrap(), [0x91, 4, b'T', b'a', b'n', b'k']);
    assert_eq!(
        path("Abc").unwrap(),
        [0x91, 3, b'A', b'b', b'c', 0],
        "padded to a word"
    );
    assert_eq!(&path("T[3]").unwrap()[2..], &[b'T', 0, 0x28, 3]);
    assert_eq!(&path("T[300]").unwrap()[4..], &[0x29, 0, 0x2C, 0x01]);
    assert_eq!(
        Point::parse("Program:Main.Run:BOOL").unwrap().tag,
        "Program:Main.Run"
    );
    for hostile in [
        "",
        "Tank",
        "Tank:FLOAT",
        "1Tank:DINT",
        "Ta nk:DINT",
        "Tank[x]:DINT",
        "Tank[3:DINT",
        "a..b:DINT",
        "Tank;rm:DINT",
    ] {
        assert!(Point::parse(hostile).is_err(), "{hostile}");
    }
}

#[test]
fn only_read_services_are_built() {
    assert_eq!(read_tag(&path("A").unwrap())[0], 0x4C);
    assert_eq!(multiple(&[read_tag(&path("A").unwrap())])[0], 0x0A);
    assert_eq!(browse_request(0)[0], 0x55);
    let routed = send(1, Some(2), &read_tag(&path("A").unwrap()));
    assert_eq!(routed[40], 0x52, "Unconnected Send to the slot");
    assert_eq!(&routed[routed.len() - 4..], &[1, 0, 1, 2]);
}

#[tokio::test(flavor = "multi_thread")]
async fn tags_are_read_by_name_in_packets_directly_and_through_a_slot() {
    for slot in ["", "0"] {
        let c = plant();
        let endpoint = simulator(c.clone()).await;
        let s = draft(
            &endpoint,
            slot,
            &[
                "Tank_Level:REAL",
                "Program:MainProgram.Pump_Run:BOOL",
                "Recipe.Speed:DINT",
                "Temps[3]:REAL",
            ],
        );
        let channels = Peer::channels(&s).unwrap();
        let (mut peer, versions) = Peer::open(&s, &CredentialValues::default()).await.unwrap();
        assert_eq!(versions[0].version.as_deref(), Some("cip"));
        c.lock().unwrap().services.clear();
        let events = peer.poll(&channels).await.unwrap();
        let got: BTreeMap<String, Vec<u8>> = events
            .iter()
            .filter_map(|e| match e {
                WireEvent::Reading { sample, .. } => {
                    Some((sample.channel.address.clone(), sample.payload.clone()))
                }
                _ => None,
            })
            .collect();
        assert_eq!(got["Tank_Level:REAL"], seal(Typed::F32(3.25)));
        assert_eq!(
            got["Program:MainProgram.Pump_Run:BOOL"],
            seal(Typed::Bool(true))
        );
        assert_eq!(got["Recipe.Speed:DINT"], seal(Typed::I32(-1500)));
        assert_eq!(got["Temps[3]:REAL"], seal(Typed::F32(71.5)));
        let c = c.lock().unwrap();
        assert_eq!(c.packets.last(), Some(&4), "one packet for four tags");
        assert!(
            c.services.iter().all(|s| matches!(s, 0x0A | 0x4C | 0x52)),
            "reads only: {:?}",
            c.services
        );
        assert_eq!(
            c.services.contains(&0x52),
            slot == "0",
            "routed only with a slot"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn browse_lists_live_tags_with_types_structures_and_arrays_page_by_page() {
    let c = plant();
    let endpoint = simulator(c.clone()).await;
    let s = draft(&endpoint, "", &["Tank_Level:REAL"]);
    let (mut peer, _) = Peer::open(&s, &CredentialValues::default()).await.unwrap();
    let channels = peer.browse(&s).await.unwrap();
    let names = peer.names();
    let shown: BTreeMap<&str, &str> = names
        .iter()
        .map(|n| (n.name.as_str(), n.properties["cip.type"].as_str()))
        .collect();
    assert_eq!(shown["Tank_Level"], "REAL");
    assert_eq!(shown["Recipe"], "structure 0x0f23");
    assert_eq!(shown["Count"], "DINT");
    assert!(
        !shown.contains_key("__SystemTag"),
        "the controller's own tags are left out"
    );
    assert_eq!(
        names.iter().find(|n| n.name == "Temps").unwrap().properties["cip.dimensions"],
        "1"
    );
    // Scalars become channels; a structure and an array wait for a person to choose.
    let addresses: Vec<&str> = channels.iter().map(|c| c.address.as_str()).collect();
    assert!(
        addresses.contains(&"Count:DINT")
            && !addresses
                .iter()
                .any(|a| a.starts_with("Recipe") || a.starts_with("Temps")),
        "{addresses:?}"
    );
    assert!(
        c.lock()
            .unwrap()
            .services
            .iter()
            .filter(|s| **s == 0x55)
            .count()
            >= 3,
        "paged"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_missing_tag_a_wrong_type_and_a_device_that_is_not_logix_are_refused() {
    let c = plant();
    let endpoint = simulator(c.clone()).await;
    assert_eq!(
        Peer::open(
            &draft(&endpoint, "", &["Nowhere:DINT"]),
            &CredentialValues::default()
        )
        .await
        .unwrap_err(),
        SourceFailure::Configuration
    );
    let s = draft(&endpoint, "", &["Tank_Level:REAL", "Recipe.Speed:REAL"]);
    let channels = Peer::channels(&s).unwrap();
    let (mut peer, _) = Peer::open(&s, &CredentialValues::default()).await.unwrap();
    assert_eq!(
        peer.poll(&channels).await.unwrap_err(),
        SourceFailure::Configuration,
        "DINT read as REAL"
    );
    c.lock().unwrap().refuse_session = true;
    assert_eq!(
        Peer::open(
            &draft(&endpoint, "", &["Tank_Level:REAL"]),
            &CredentialValues::default()
        )
        .await
        .unwrap_err(),
        SourceFailure::Unsupported
    );
    let mut bad = draft(&endpoint, "99", &["Tank_Level:REAL"]);
    assert!(Peer::channels(&bad).is_err());
    bad.values.insert("slot".into(), "".into());
    assert!(Peer::channels(&bad).is_ok());
}

#[test]
fn packets_stay_within_their_limits_and_replies_that_do_not_answer_are_refused() {
    let l = limits().unwrap();
    let points: Vec<Point> = (0..100)
        .map(|i| Point::parse(&format!("T{i}:LREAL")).unwrap())
        .collect();
    let plan = plan(&points, &l);
    assert!(plan.iter().all(|p| p.len() <= l.services_per_packet));
    assert_eq!(plan.iter().map(Vec::len).sum::<usize>(), 100);
    assert!(
        multiple_reply(&[0x8A, 0, 0, 0, 2, 0], 1).is_err(),
        "another count"
    );
    assert!(
        multiple_reply(&[0x8B, 0, 0, 0, 1, 0, 4, 0, 0xCC, 0, 0, 0, 0xC4, 0], 1).is_err(),
        "another service"
    );
    assert!(cip_reply(&[0u8; 10], 1).is_err());
    assert!(value(0xCA, &[0, 0]).is_err(), "short");
}
