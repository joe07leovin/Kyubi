#![allow(clippy::unwrap_used)]
use super::*;
use kyubi_adapter_contract::{
    adapter_source::*, configuration::SecurityPolicy, connection_setup::SetupDraft,
};
use kyubi_core::{GapCause, QualityClass};
use kyubi_source_process::server::{Backend, RequestContext};
use std::{
    num::{NonZeroU32, NonZeroUsize},
    sync::atomic::Ordering,
    time::Duration,
};
#[path = "../tests/support/mod.rs"]
mod simulator;
mod tls_cases;
fn security() -> SecurityPolicy {
    SecurityPolicy {
        certificate_bytes: NonZeroUsize::new(65536).unwrap(),
        validity_days: NonZeroU32::new(1).unwrap(),
    }
}
fn ctx() -> RequestContext {
    RequestContext {
        request_id: 1,
        reply_bytes: NonZeroUsize::new(65536).unwrap(),
    }
}
fn draft(endpoint: &str) -> SetupDraft {
    let mut d = settings::declaration(package::ID)
        .unwrap()
        .initial_draft()
        .unwrap();
    for (k, v) in [
        ("endpoints", endpoint),
        ("transport", "tcp"),
        ("acknowledge_insecure", "true"),
        ("t0_ms", "100"),
        ("t1_ms", "150"),
        ("t2_ms", "50"),
        ("t3_ms", "200"),
        ("reconnect_ms", "1"),
        ("pull_ms", "10"),
        ("browse_timeout_ms", "1000"),
    ] {
        d.values.insert(k.into(), v.into());
    }
    d
}
fn channel() -> WireChannel {
    WireChannel {
        protocol: WireProtocol {
            namespace: "iec104".into(),
        },
        address: "1/1".into(),
        encoding: "bytes".into(),
        settings: [
            ("casdu".into(), "1".into()),
            ("ioa".into(), "1".into()),
            ("type_id".into(), "32".into()),
        ]
        .into(),
    }
}
async fn open(d: SetupDraft, purpose: SourcePurpose) -> (tempfile::TempDir, package::Native) {
    let dir = tempfile::tempdir().unwrap();
    let mut native = package::Native::new(dir.path().to_owned(), "test".into(), security());
    let reply = native
        .handle(
            SourceOperation::Open {
                resume: None,
                connection: "test".into(),
                purpose,
                settings: d,
                channels: if purpose == SourcePurpose::Collect {
                    vec![channel()]
                } else {
                    vec![]
                },
            },
            ctx(),
        )
        .await;
    assert!(matches!(reply, SourceResult::Opened { .. }), "{reply:?}");
    (dir, native)
}
async fn until(
    native: &mut package::Native,
    predicate: impl Fn(&WireEvent) -> bool,
) -> Vec<WireEvent> {
    tokio::time::timeout(Duration::from_secs(5), async {
        let mut all = Vec::new();
        loop {
            let reply = native
                .handle(SourceOperation::Read { limit: 1 }, ctx())
                .await;
            let SourceResult::Events { events, .. } = reply else {
                panic!("{reply:?}");
            };
            let found = events.iter().any(&predicate);
            all.extend(events);
            if found {
                return all;
            }
        }
    })
    .await
    .unwrap()
}
#[tokio::test]
async fn reconnect_interrogates_and_gap_precedes_new_readings() {
    let server = simulator::start(simulator::Mode::DropFirst).await;
    let (_dir, mut native) = open(draft(&server.address), SourcePurpose::Collect).await;
    let initial = until(
        &mut native,
        |e| matches!(e,WireEvent::Loss{cause,..}if *cause==GapCause::Disconnected.code()),
    )
    .await;
    assert!(
        initial
            .iter()
            .any(|e| matches!(e, WireEvent::Reading { .. }))
    );
    let after = until(&mut native, |e| matches!(e, WireEvent::Reading { .. })).await;
    assert!(!after.is_empty());
    assert!(server.interrogations.load(Ordering::SeqCst) >= 2);
    assert!(server.starts.load(Ordering::SeqCst) >= 2);
}
#[tokio::test]
async fn silence_and_failed_connect_gap_all_points_then_failover() {
    let silent = simulator::start(simulator::Mode::Silent).await;
    let live = simulator::start(simulator::Mode::Live).await;
    let closed = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = closed.local_addr().unwrap();
    drop(closed);
    let endpoints = format!("{address},{},{}", silent.address, live.address);
    let (_dir, mut native) = open(draft(&endpoints), SourcePurpose::Collect).await;
    let first = until(
        &mut native,
        |e| matches!(e,WireEvent::Loss{cause,..}if *cause==1),
    )
    .await;
    assert!(first.iter().any(|e| matches!(e, WireEvent::Notice { .. })));
    until(
        &mut native,
        |e| matches!(e,WireEvent::Loss{cause,..}if *cause==2),
    )
    .await;
    until(&mut native, |e| matches!(e, WireEvent::Reading { .. })).await;
    assert_eq!(live.starts.load(Ordering::SeqCst), 1);
}
#[tokio::test]
async fn unknown_asdus_leave_collection_running_without_notices_or_gaps() {
    let server = simulator::start(simulator::Mode::Unknown).await;
    let (_dir, mut native) = open(draft(&server.address), SourcePurpose::Collect).await;
    let mut events = Vec::new();
    for _ in 0..3 {
        events.extend(until(&mut native, |e| matches!(e, WireEvent::Reading { .. })).await);
    }
    assert_eq!(
        events
            .iter()
            .filter(|e| matches!(e, WireEvent::Notice { .. }))
            .count(),
        0
    );
    assert!(!events.iter().any(|e| matches!(e, WireEvent::Loss { .. })));
    assert_eq!(server.starts.load(Ordering::SeqCst), 1);
}
#[tokio::test]
async fn unknown_types_do_not_change_real_disconnect_gap_or_reconnect_readings() {
    let server = simulator::start(simulator::Mode::UnknownReconnect).await;
    let (_dir, mut native) = open(draft(&server.address), SourcePurpose::Collect).await;
    let mut events = until(
        &mut native,
        |e| matches!(e,WireEvent::Loss{cause,..}if *cause==GapCause::Disconnected.code()),
    )
    .await;
    events.extend(until(&mut native, |e| matches!(e, WireEvent::Reading { .. })).await);
    assert_eq!(
        events
            .iter()
            .filter(|e| matches!(e, WireEvent::Notice { .. }))
            .count(),
        0
    );
    assert_eq!(
        events
            .iter()
            .filter(|e| matches!(e, WireEvent::Loss { .. }))
            .count(),
        1
    );
}
#[tokio::test]
async fn browse_skips_initialisation_and_unsupported_gi_types() {
    let server = simulator::start(simulator::Mode::Unknown).await;
    let (_dir, mut native) = open(draft(&server.address), SourcePurpose::Browse).await;
    let reply = native
        .handle(
            SourceOperation::Browse {
                cursor: None,
                limit: 1,
            },
            ctx(),
        )
        .await;
    let SourceResult::Browsed {
        channels,
        complete: true,
        ..
    } = reply
    else {
        panic!("{reply:?}");
    };
    assert_eq!(channels, vec![channel()]);
}
#[tokio::test]
async fn all_monitor_causes_and_flags_preserve_readings_quality_and_raw_status() {
    let server = simulator::start(simulator::Mode::Causes).await;
    let (_dir, mut native) = open(draft(&server.address), SourcePurpose::Collect).await;
    let causes = simulator::monitor_causes();
    let last = *causes.last().unwrap();
    let events = until(
        &mut native,
        |e| matches!(e,WireEvent::Reading{sample,..}if sample.payload[1]==last),
    )
    .await;
    assert!(!events.iter().any(|e| matches!(e, WireEvent::Loss { .. })));
    let samples = events
        .iter()
        .filter_map(|e| match e {
            WireEvent::Reading { sample, .. } => Some(sample),
            _ => None,
        })
        .skip(1)
        .collect::<Vec<_>>();
    assert_eq!(samples.len(), causes.len());
    for (sample, cot) in samples.into_iter().zip(causes) {
        let status = if cot & 0x40 != 0 { 0x80 } else { 0 };
        assert_eq!(sample.payload, vec![32, cot, status, 0, 0, 0, 0, 1, 1, 26]);
        assert_eq!(sample.source_time_ms, Some(1767225600000));
        assert_eq!(sample.status, Some(u32::from(status)));
        let quality = if cot & 0x80 != 0 {
            QualityClass::Uncertain
        } else if status == 0x80 {
            QualityClass::Bad
        } else {
            QualityClass::Good
        };
        assert_eq!(sample.quality, Some(quality.code()), "COT {cot}");
    }
}
#[tokio::test]
async fn fragmented_gi_browse_import_and_clean_stop() {
    let server = simulator::start(simulator::Mode::Fragmented).await;
    let mut config = draft(&server.address);
    // Positive fragmentation test: allow Windows timer granularity under parallel RSA work.
    // Failure-supervision tests use their own deliberately short deadlines.
    for (k, v) in [
        ("t1_ms", "2000"),
        ("t3_ms", "3000"),
        ("browse_timeout_ms", "5000"),
    ] {
        config.values.insert(k.into(), v.into());
    }
    let (_dir, mut native) = open(config.clone(), SourcePurpose::Browse).await;
    let reply = native
        .handle(
            SourceOperation::Browse {
                cursor: None,
                limit: 1,
            },
            ctx(),
        )
        .await;
    let SourceResult::Browsed {
        channels,
        names,
        complete: true,
        ..
    } = reply
    else {
        panic!("{reply:?}");
    };
    assert_eq!(channels, vec![channel()]);
    assert_eq!(names.len(), 1);
    let validated = native.handle(SourceOperation::Close {}, ctx()).await;
    assert!(matches!(validated, SourceResult::Closed {}));
    let (_dir, mut native) = open(config, SourcePurpose::Collect).await;
    until(&mut native, |e| matches!(e, WireEvent::Reading { .. })).await;
    assert!(matches!(
        native.handle(SourceOperation::StopIntake {}, ctx()).await,
        SourceResult::IntakeStopped {}
    ));
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            if matches!(
                native
                    .handle(SourceOperation::Read { limit: 1 }, ctx())
                    .await,
                SourceResult::Events { finished: true, .. }
            ) {
                break;
            }
        }
    })
    .await
    .unwrap();
}
#[test]
fn all_supported_elements_are_lossless_with_correct_quality_and_time() {
    for id in [1, 3, 5, 7, 9, 11, 13, 15, 30, 31, 32, 33, 34, 35, 36, 37] {
        let (width, timed, q) = codec::layout(id).unwrap();
        for flags in [0, 0x10, 0x20, 0x40, 0x80] {
            let mut raw = vec![0; width];
            raw[q] = flags;
            if timed {
                raw.extend([0, 0, 0, 0, 1, 1, 26]);
            }
            let bytes = simulator::value(id, 3, 7, &raw);
            let codec::Asdu::Values { objects, .. } = codec::asdu(&bytes, 0).unwrap() else {
                panic!()
            };
            assert_eq!(objects[0].payload, [vec![id], raw].concat());
            assert_eq!(objects[0].status, flags);
            assert_eq!(
                objects[0].time,
                if timed { Some(1767225600000) } else { None }
            );
            let expected = if flags == 0x80 {
                QualityClass::Bad
            } else if flags == 0 || flags == 0x10 && matches!(id, 15 | 37) {
                QualityClass::Good
            } else {
                QualityClass::Uncertain
            };
            assert_eq!(objects[0].quality, expected, "id {id}, flags {flags}");
        }
    }
    assert_eq!(codec::quality(1, 1), QualityClass::Good); // SPI is not OV.
    assert_eq!(codec::quality(3, 3), QualityClass::Good); // DPI is not OV.
}
#[test]
fn settings_are_declared_and_insecure_is_never_implicit() {
    let manifest = package::manifest("source-adapter.exe".into(), "ab".repeat(32), 1).unwrap();
    manifest.validate_credentials().unwrap();
    assert!(manifest.credentials.is_empty());
    let mut d = draft("127.0.0.1:2404");
    d.values
        .insert("acknowledge_insecure".into(), "false".into());
    assert!(settings::Settings::parse(package::ID, &d).is_err());
    d.values.insert("transport".into(), "tls".into());
    assert!(settings::Settings::parse(package::ID, &d).is_ok());
}

#[tokio::test]
async fn idle_testfr_and_missing_start_confirmation_make_silence_gaps() {
    for mode in [simulator::Mode::Quiet, simulator::Mode::NoStart] {
        let server = simulator::start(mode).await;
        let (_dir, mut native) = open(draft(&server.address), SourcePurpose::Collect).await;
        let events = until(
            &mut native,
            |e| matches!(e,WireEvent::Loss{cause,..}if *cause==GapCause::Silence.code()),
        )
        .await;
        assert!(!events.is_empty());
    }
}
#[tokio::test]
async fn every_selected_channel_gap_drains_before_redundant_link_starts() {
    let live = simulator::start(simulator::Mode::Live).await;
    let unavailable = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = unavailable.local_addr().unwrap();
    drop(unavailable);
    let dir = tempfile::tempdir().unwrap();
    let mut native = package::Native::new(dir.path().to_owned(), "test".into(), security());
    let mut second = channel();
    second.address = "1/2".into();
    second.settings.insert("ioa".into(), "2".into());
    assert!(matches!(
        native
            .handle(
                SourceOperation::Open {
                    resume: None,
                    connection: "test".into(),
                    purpose: SourcePurpose::Collect,
                    settings: draft(&format!("{address},{}", live.address)),
                    channels: vec![channel(), second]
                },
                ctx()
            )
            .await,
        SourceResult::Opened { .. }
    ));
    let events = until(&mut native, |e| matches!(e, WireEvent::Loss { .. })).await;
    assert_eq!(
        events
            .iter()
            .filter(|e| matches!(e, WireEvent::Loss { .. }))
            .count(),
        1
    );
    assert_eq!(live.starts.load(Ordering::SeqCst), 0);
    until(&mut native, |e| matches!(e, WireEvent::Reading { .. })).await;
}
#[tokio::test]
async fn receive_window_acknowledgements_allow_more_than_one_window() {
    let live = simulator::start(simulator::Mode::Live).await;
    let (_dir, mut native) = open(draft(&live.address), SourcePurpose::Collect).await;
    tokio::time::timeout(Duration::from_secs(5), async {
        let mut readings = 0;
        while readings < 20 {
            let SourceResult::Events { events, .. } = native
                .handle(SourceOperation::Read { limit: 1 }, ctx())
                .await
            else {
                panic!()
            };
            assert!(!events.iter().any(|e| matches!(e, WireEvent::Loss { .. })));
            readings += events
                .iter()
                .filter(|e| matches!(e, WireEvent::Reading { .. }))
                .count();
        }
    })
    .await
    .unwrap();
}
/// What the reader seals for every monitoring type, status octet, time tag and ASDU shape,
/// for the simulator's live and cause runs, and what it refuses, recorded before the reader
/// moved onto the shared translation port.
#[tokio::test]
async fn simulator_runs_seal_what_the_golden_recorded() {
    let mut out = String::new();
    let ids: Vec<u8> = (0..=255).collect();
    for id in ids {
        let Some((width, timed, q)) = codec::layout(id) else {
            out += &format!("type {id} unsupported\n");
            continue;
        };
        out += &format!("type {id} width={width} timed={timed} status={q}\n");
        for flags in [
            0u8, 1, 2, 3, 0x0f, 0x10, 0x20, 0x40, 0x60, 0x70, 0x71, 0x80, 0xff,
        ] {
            for time in [
                vec![0x10, 0x27, 3, 4, 5, 6, 26],
                vec![0, 0, 0x80, 0, 1, 1, 0],
                vec![0, 0, 0, 0, 30, 2, 24],
            ] {
                let mut raw: Vec<u8> = (0..width as u8).map(|b| 0xa0 + b).collect();
                raw[q] = flags;
                if timed {
                    raw.extend(&time);
                }
                let bytes = simulator::value(id, 3, 0x00ab_cdef, &raw);
                let result = match codec::asdu(&bytes, 60) {
                    Ok(codec::Asdu::Values {
                        cot,
                        casdu,
                        objects,
                    }) => objects
                        .iter()
                        .map(|o| {
                            format!(
                                "cot={cot} {casdu} {}/{} t={} {} status={} {:?} {:?}",
                                o.casdu,
                                o.ioa,
                                o.type_id,
                                o.payload
                                    .iter()
                                    .map(|b| format!("{b:02x}"))
                                    .collect::<String>(),
                                o.status,
                                o.quality,
                                o.time
                            )
                        })
                        .collect::<Vec<_>>()
                        .join("; "),
                    Ok(codec::Asdu::Interrogation { casdu, cot }) => format!("gi {casdu} {cot}"),
                    Ok(codec::Asdu::Unknown) => "unknown".into(),
                    Err(e) => format!("refused {e}"),
                };
                out += &format!("  {} -> {result}\n", kyubi_hex(&bytes));
                if !timed {
                    break;
                }
            }
        }
    }
    for bytes in [
        vec![
            13, 0x82, 20, 0, 1, 0, 7, 0, 0, 1, 2, 3, 4, 0, 5, 6, 7, 8, 0x80,
        ],
        vec![1, 2, 3, 0, 1, 0, 1, 0, 0, 1, 2, 0, 0, 0],
        vec![1, 0x82, 3, 0, 1, 0, 0xff, 0xff, 0xff, 1, 1],
        vec![1, 0, 3, 0, 1, 0],
        vec![1, 1, 3, 0, 1, 0, 1, 0, 0],
        vec![1, 1, 3, 0, 1, 0, 1, 0, 0, 1, 9],
        vec![100, 1, 7, 0, 1, 0, 0, 0, 0, 20],
        vec![100, 1, 7, 0, 1, 0, 0, 0, 1, 20],
        vec![1, 1, 3],
    ] {
        out += &format!(
            "asdu {} -> {:?}\n",
            kyubi_hex(&bytes),
            match codec::asdu(&bytes, 0) {
                Ok(codec::Asdu::Values { objects, .. }) => objects
                    .iter()
                    .map(|o| format!("{}/{} {:?}", o.casdu, o.ioa, o.payload))
                    .collect::<Vec<_>>()
                    .join("; "),
                Ok(codec::Asdu::Interrogation { casdu, cot }) => format!("gi {casdu} {cot}"),
                Ok(codec::Asdu::Unknown) => "unknown".into(),
                Err(e) => format!("refused {e}"),
            }
        );
    }
    for (name, mode, want) in [
        (
            "causes",
            simulator::Mode::Causes,
            simulator::monitor_causes().len() + 1,
        ),
        ("live", simulator::Mode::Live, 3),
        ("untimed", simulator::Mode::UntimedLive, 2),
    ] {
        let server = simulator::start(mode).await;
        let (_dir, mut native) = open(draft(&server.address), SourcePurpose::Collect).await;
        let mut events = Vec::new();
        while events
            .iter()
            .filter(|e| matches!(e, WireEvent::Reading { .. }))
            .count()
            < want
        {
            events.extend(until(&mut native, |e| matches!(e, WireEvent::Reading { .. })).await);
        }
        out += &format!("run {name}\n");
        for e in events {
            if let WireEvent::Reading { selected, sample } = e {
                assert_eq!(selected, sample.channel);
                out += &format!("  {sample:?}\n");
            } else {
                out += &format!("  {e:?}\n");
            }
        }
    }
    for (casdu, ioa, tid) in [
        ("1", "1", "1"),
        ("1", "1", "2"),
        ("1", "1", "38"),
        ("1", "16777215", "37"),
        ("1", "16777216", "1"),
        ("0", "1", "1"),
        ("65535", "1", "1"),
        ("1", "1", "1; DROP TABLE x"),
    ] {
        let mut c = channel();
        c.address = format!("{casdu}/{ioa}");
        c.settings = [
            ("casdu".into(), casdu.into()),
            ("ioa".into(), ioa.into()),
            ("type_id".into(), tid.into()),
        ]
        .into();
        out += &format!("point {casdu} {ioa} {tid:?} {:?}\n", settings::point(&c));
    }
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/golden.txt");
    kyubi_clr::proof::golden(&path, &out).unwrap();
}
fn kyubi_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
#[tokio::test]
async fn information_objects_call_the_shared_translation_contract() {
    use kyubi_clr::{
        profile::{Language, Wire},
        proof::{Case, contract},
    };
    use std::{io::Write, sync::Arc};
    let limits: kyubi_clr::Limits =
        serde_json::from_str(include_str!("../../../config/translation/limits.json")).unwrap();
    let rating: toml::Value = toml::from_str(include_str!(
        "../../../connectors/native-iec104/rating.toml"
    ))
    .unwrap();
    let language = Arc::new(profile::ElementLanguage::new(0).unwrap());
    let mut file = tempfile::tempfile().unwrap();
    for (address, objects) in [
        (
            "1/1",
            vec![
                vec![32, 1, 0, 0, 0, 0, 0, 1, 1, 26],
                vec![32, 0x43, 0x80, 0, 0, 0x80, 0, 1, 1, 26],
                vec![32, 2, 0x10, 0x10, 0x27, 3, 4, 5, 6, 26],
            ],
        ),
        (
            "65534/16777215",
            vec![vec![13, 0, 0, 0xc0, 0x7f, 0x01], vec![15, 1, 2, 3, 4, 0x61]],
        ),
    ] {
        let samples: Vec<Wire> = objects
            .iter()
            .map(|bytes| Wire {
                path: address.into(),
                bytes: bytes.clone(),
            })
            .collect();
        let source = kyubi_core::SourceChannel {
            device: kyubi_core::DeviceId::new("translation-reference").unwrap(),
            adapter: "iec104".into(),
            address: kyubi_core::ChannelAddress::new(address).unwrap(),
            encoding: kyubi_core::PayloadEncoding::Bytes,
        };
        let case = Case::from_profile(language.clone(), samples, source, limits.clone()).unwrap();
        let store = kyubi_core::testing::InMemoryLogStore::new(kyubi_core::LogId::raw(
            kyubi_core::EdgeId::new("translation-reference").unwrap(),
        ));
        let (casdu, ioa) = address.split_once('/').unwrap();
        let (casdu, ioa): (u16, u32) = (casdu.parse().unwrap(), ioa.parse().unwrap());
        let measured = contract(store, case, |wire| {
            // The reader's step: frame the object as an I-frame ASDU, parse it, store it durably.
            let mut asdu = vec![wire.bytes[0], 1, 3, 0];
            asdu.extend(casdu.to_le_bytes());
            asdu.extend(&ioa.to_le_bytes()[..3]);
            asdu.extend(&wire.bytes[1..]);
            let frame = codec::Frame::I {
                send: 0,
                receive: 0,
                asdu,
            }
            .encode()
            .unwrap();
            let codec::Frame::I { asdu, .. } = codec::Frame::decode(&frame[2..]).unwrap() else {
                panic!()
            };
            let codec::Asdu::Values { objects, .. } = codec::asdu(&asdu, 0).unwrap() else {
                panic!()
            };
            file.write_all(&objects[0].payload).unwrap();
            file.sync_all().unwrap();
            Ok(())
        })
        .await
        .unwrap();
        eprintln!(
            "iec104 {address} translation per message {:?} beside its rated {} values/s",
            measured.translation_per_message, rating["values_per_second"]
        );
    }
    // Hostile objects and forged models are refused, never sealed.
    for (path, bytes) in [
        ("1/1", vec![]),
        ("1/1", vec![200, 1]),
        ("1/1", vec![1]),
        ("1/1", vec![1, 0, 0]),
        ("1/1", vec![30, 0, 0, 0, 0, 0, 30, 2, 24]),
        ("01/1", vec![1, 0]),
        ("1/16777216", vec![1, 0]),
        ("1/1'; DROP TABLE x;--", vec![1, 0]),
        ("../1", vec![1, 0]),
    ] {
        assert!(
            language
                .decode(&Wire {
                    path: path.into(),
                    bytes
                })
                .is_err(),
            "{path}"
        );
    }
    let mut model = language
        .decode(&Wire {
            path: "1/1".into(),
            bytes: vec![1, 0],
        })
        .unwrap();
    model.quality = Some(3);
    assert!(language.encode(&model).is_err());
}
#[test]
fn types_and_flags_are_data_and_hostile_tables_are_refused() {
    let types = include_str!("../../../connectors/native-iec104/types.toml");
    let flags = include_str!("../../../connectors/native-iec104/flags.toml");
    // Another monitoring type, or another quality rule, is one data change, no code.
    let more = types.replace(
        "]\n",
        "  { id = 21, width = 2, status = 0, flags = \"qds\" },\n]\n",
    );
    let p = profile::Profile::new(&more, flags).unwrap();
    assert_eq!(p.get(21).unwrap().width, 2);
    let strict = flags.replace("{ any = 0x70, quality = 2 }", "{ any = 0x71, quality = 2 }");
    let p = profile::Profile::new(types, &strict).unwrap();
    assert_eq!(p.get(1).unwrap().quality(1), QualityClass::Uncertain);
    for (types, flags) in [
        (types.replace("id = 3,", "id = 1,"), flags.to_owned()),
        (types.replace("id = 3,", "id = 100,"), flags.to_owned()),
        (types.replace("id = 3,", "id = 256,"), flags.to_owned()),
        (
            types.replace("width = 2, status = 1", "width = 2, status = 2"),
            flags.to_owned(),
        ),
        (
            types.replace("width = 2, status = 1", "width = 0, status = 0"),
            flags.to_owned(),
        ),
        (
            types.replace("width = 2, status = 1", "width = 999, status = 1"),
            flags.to_owned(),
        ),
        (
            types.replace("flags = \"counter\"", "flags = \"../counter\""),
            flags.to_owned(),
        ),
        (
            types.replace("flags = \"qds\" }", "flags = \"qds\", write = true }"),
            flags.to_owned(),
        ),
        ("type = []\n".into(), flags.to_owned()),
        ("not toml".into(), flags.to_owned()),
        (
            types.to_owned(),
            flags.replace("quality = 3", "quality = 4"),
        ),
        (
            types.to_owned(),
            flags.replace("any = 0x80, quality = 3", "quality = 3"),
        ),
        (
            types.to_owned(),
            flags.replace("otherwise = 1", "otherwise = 0"),
        ),
        (types.to_owned(), flags.replace("[counter]", "[tally]")),
        (
            types.to_owned(),
            flags.replace("otherwise = 1", "otherwise = 1\nshell = \"rm -rf /\""),
        ),
    ] {
        assert!(
            profile::Profile::new(&types, &flags).is_err(),
            "{types}\n{flags}"
        );
    }
}

#[test]
fn hostile_frames_are_refused_never_a_panic() {
    let seeds: Vec<Vec<u8>> = [1u8, 13, 30, 36]
        .iter()
        .map(|&id| {
            let (width, timed, _) = codec::layout(id).unwrap();
            let mut raw = vec![0; width];
            if timed {
                raw.extend([0, 0, 0, 0, 1, 1, 26]);
            }
            simulator::value(id, 3, 7, &raw)
        })
        .collect();
    kyubi_clr::proof::hostile_bytes(&seeds, |bytes| {
        // Each value object takes bytes of the frame: never more objects than bytes.
        match codec::asdu(bytes, 0) {
            Ok(codec::Asdu::Values { objects, .. }) => objects.len() <= bytes.len(),
            _ => true,
        }
    })
    .unwrap();
    kyubi_clr::proof::hostile_bytes(&[vec![0x68, 4, 0x43, 0, 0, 0]], |bytes| {
        let _ = codec::Frame::decode(bytes);
        true
    })
    .unwrap();
}
