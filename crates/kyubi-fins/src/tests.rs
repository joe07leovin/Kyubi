#![allow(clippy::unwrap_used)]
use super::*;
use kyubi_adapter_contract::{adapter_source::*, connection_setup::SetupDraft};
use kyubi_core::GapCause;
use kyubi_source_process::server::{Backend, RequestContext};
use std::{num::NonZeroUsize, sync::atomic::Ordering, time::Duration};
#[path = "../tests/support/mod.rs"]
mod simulator;
fn ctx() -> RequestContext {
    RequestContext {
        request_id: 1,
        reply_bytes: NonZeroUsize::new(65536).unwrap(),
    }
}
fn draft(endpoint: &str, tcp: bool) -> SetupDraft {
    let mut d = settings::declaration(package::ID)
        .unwrap()
        .initial_draft()
        .unwrap();
    for (key, value) in [
        ("endpoint", endpoint),
        ("transport", if tcp { "tcp" } else { "udp" }),
        ("acknowledge_insecure", "true"),
        ("timeout_ms", "100"),
        ("retries", "0"),
        ("poll_ms", "10"),
        ("browse_ranges", "DM0-2"),
    ] {
        d.values.insert(key.into(), value.into());
    }
    d
}
fn channel(address: &str) -> WireChannel {
    address.parse::<point::Point>().unwrap().channel()
}
async fn open(
    d: SetupDraft,
    channels: Vec<WireChannel>,
    purpose: SourcePurpose,
) -> package::Native {
    let mut native = package::Native::new("source".into());
    let result = native
        .handle(
            SourceOperation::Open {
                resume: None,
                connection: "source".into(),
                purpose,
                settings: d,
                channels,
            },
            ctx(),
        )
        .await;
    assert!(matches!(result, SourceResult::Opened { .. }), "{result:?}");
    native
}
async fn batch(native: &mut package::Native, limit: usize) -> Vec<WireEvent> {
    let result = tokio::time::timeout(
        Duration::from_secs(5),
        native.handle(SourceOperation::Read { limit }, ctx()),
    )
    .await
    .unwrap();
    let SourceResult::Events { events, .. } = result else {
        panic!("{result:?}");
    };
    events
}
#[tokio::test]
async fn udp_and_tcp_read_exact_words_bits_multiword_metadata_and_no_device_time() {
    for tcp in [false, true] {
        let server = simulator::start(tcp, simulator::Fault::None, 0).await;
        let mut real = channel("DM1");
        real.settings.insert("type".into(), "real".into());
        let mut native = open(
            draft(&server.address, tcp),
            vec![channel("DM0"), real, channel("CIO0.05"), channel("EM1:200")],
            SourcePurpose::Collect,
        )
        .await;
        let events = batch(&mut native, 10).await;
        assert_eq!(events.len(), 4);
        let expected = [
            vec![0x82, 0],
            vec![0x82, 1, 0x82, 2],
            vec![1],
            vec![0xa1, 200],
        ];
        for (event, payload) in events.into_iter().zip(expected) {
            let WireEvent::Reading { sample, .. } = event else {
                panic!()
            };
            assert_eq!(sample.payload, payload);
            assert_eq!(sample.source_time_ms, None);
            assert_eq!(sample.quality, Some(1));
            assert_eq!(sample.status, Some(0));
        }
        let reads = server.state.reads.lock().unwrap().clone();
        let dm = reads.iter().filter(|r| r.code == 0x82).collect::<Vec<_>>();
        assert_eq!(dm.len(), 1);
        assert_eq!((dm[0].word, dm[0].count), (0, 3));
        assert!(reads.iter().any(|r| r.code == 0x30 && r.bit == 5));
        if tcp {
            assert_eq!(server.state.connections.load(Ordering::SeqCst), 1);
        }
    }
}
#[tokio::test]
async fn multiword_point_reassembles_across_bounded_requests() {
    let server = simulator::start(false, simulator::Fault::None, 0).await;
    let mut d = draft(&server.address, false);
    d.values.insert("max_words".into(), "1".into());
    let mut selected = channel("DM1");
    selected.settings.insert("type".into(), "dword".into());
    let mut native = open(d, vec![selected], SourcePurpose::Collect).await;
    let events = batch(&mut native, 1).await;
    assert!(
        matches!(&events[..],[WireEvent::Reading{sample,..}]if sample.payload==[0x82,1,0x82,2])
    );
    let reads = server.state.reads.lock().unwrap();
    assert_eq!(reads.len(), 2);
    assert!(reads.iter().all(|r| r.count == 1));
}
#[tokio::test]
async fn failed_polls_gap_every_point_without_partial_readings_then_recover() {
    for (tcp, fault, cause) in [
        (false, simulator::Fault::Drop, GapCause::Silence),
        (false, simulator::Fault::End, GapCause::Disconnected),
        (false, simulator::Fault::Short, GapCause::Disconnected),
        (true, simulator::Fault::Close, GapCause::Disconnected),
        (true, simulator::Fault::Drop, GapCause::Silence),
        (true, simulator::Fault::End, GapCause::Disconnected),
        (true, simulator::Fault::Short, GapCause::Disconnected),
    ] {
        let server = simulator::start(tcp, fault, 2).await;
        let mut native = open(
            draft(&server.address, tcp),
            vec![channel("DM0"), channel("WR0")],
            SourcePurpose::Collect,
        )
        .await;
        let events = batch(&mut native, 1).await;
        assert!(
            matches!(&events[..],[WireEvent::Loss{cause:code}] if *code==cause.code()),
            "{events:?}"
        );
        let events = batch(&mut native, 10).await;
        assert_eq!(events.len(), 2);
        assert!(
            events
                .iter()
                .all(|e| matches!(e, WireEvent::Reading { .. }))
        );
        if tcp {
            assert!(server.state.connections.load(Ordering::SeqCst) >= 2);
        }
    }
}
#[tokio::test]
async fn timed_out_request_retries_with_new_sid_and_ignores_stale_sid() {
    for tcp in [false, true] {
        let server = simulator::start(tcp, simulator::Fault::Drop, 1).await;
        let mut d = draft(&server.address, tcp);
        d.values.insert("retries".into(), "1".into());
        let mut native = open(d, vec![channel("DM0")], SourcePurpose::Collect).await;
        assert!(matches!(
            &batch(&mut native, 10).await[..],
            [WireEvent::Reading { .. }]
        ));
        let reads = server.state.reads.lock().unwrap().clone();
        assert_eq!(reads.len(), 2);
        assert_ne!(reads[0].sid, reads[1].sid);
        let server = simulator::start(tcp, simulator::Fault::WrongSid, 1).await;
        let mut native = open(
            draft(&server.address, tcp),
            vec![channel("DM0")],
            SourcePurpose::Collect,
        )
        .await;
        assert!(matches!(
            &batch(&mut native, 10).await[..],
            [WireEvent::Reading { .. }]
        ));
    }
}
#[tokio::test]
async fn browse_describes_controller_and_probes_successful_words_with_bounded_pages() {
    for tcp in [false, true] {
        let server = simulator::start(tcp, simulator::Fault::Unreadable, 0).await;
        let mut d = draft(&server.address, tcp);
        d.values
            .insert("browse_ranges".into(), "DM12-14,CIO0-0".into());
        let mut native = open(d, vec![], SourcePurpose::Browse).await;
        let mut cursor = None;
        let mut channels = Vec::new();
        loop {
            let result = native
                .handle(SourceOperation::Browse { cursor, limit: 1 }, ctx())
                .await;
            let SourceResult::Browsed {
                channels: page,
                names,
                next,
                complete,
                ..
            } = result
            else {
                panic!("{result:?}");
            };
            assert_eq!(page.len(), names.len());
            assert!(page.len() <= 1);
            for name in names {
                assert_eq!(name.properties["controller_model"], "CJ2M-CPU SIM");
                assert_eq!(name.properties["controller_version"], "2.00");
                point::Point::from_channel(&name.channel).unwrap();
            }
            channels.extend(page.into_iter().map(|c| c.address));
            cursor = next;
            if complete {
                break;
            }
        }
        assert_eq!(channels, vec!["CIO0", "DM12", "DM14"]);
        let commands = server.state.commands.lock().unwrap();
        assert!(commands.contains(&[5, 1]));
        assert!(commands.contains(&[6, 1]));
    }
}
#[tokio::test]
async fn setup_refuses_insecure_before_network_and_stop_drains_admitted_poll() {
    let server = simulator::start(false, simulator::Fault::None, 0).await;
    let mut native = package::Native::new("source".into());
    let mut d = draft(&server.address, false);
    d.values
        .insert("acknowledge_insecure".into(), "false".into());
    assert!(matches!(
        native
            .handle(SourceOperation::Validate { settings: d }, ctx())
            .await,
        SourceResult::Failed {
            reason: SourceFailure::Configuration
        }
    ));
    assert!(server.state.commands.lock().unwrap().is_empty());
    let result = native
        .handle(
            SourceOperation::Validate {
                settings: draft(&server.address, false),
            },
            ctx(),
        )
        .await;
    assert!(
        matches!(result, SourceResult::Validated { .. }),
        "{result:?}"
    );
    let mut native = open(
        draft(&server.address, false),
        vec![channel("DM0"), channel("DM1")],
        SourcePurpose::Collect,
    )
    .await;
    assert_eq!(batch(&mut native, 1).await.len(), 1);
    let reads = server.state.reads.lock().unwrap().len();
    native.handle(SourceOperation::StopIntake {}, ctx()).await;
    let result = native
        .handle(SourceOperation::Read { limit: 1 }, ctx())
        .await;
    assert!(matches!(
        result,
        SourceResult::Events { finished: true, .. }
    ));
    assert_eq!(server.state.reads.lock().unwrap().len(), reads);
}
/// What a simulator run seals (channel identity, payload, quality, status, time, gaps), the
/// exact memory reads it sends, browse rows and refusals, recorded before the reader moved
/// onto the shared translation port.
#[tokio::test]
async fn simulator_runs_seal_what_the_golden_recorded() {
    let mut areas = ["CIO", "WR", "HR", "AR", "DM", "EM"]
        .map(String::from)
        .to_vec();
    areas.extend((0..=24).map(|b| format!("EM{b}:")));
    let mut out = String::new();
    for tcp in [false, true] {
        let server = simulator::start(tcp, simulator::Fault::None, 0).await;
        let mut channels = Vec::new();
        for area in &areas {
            for (i, kind) in ["word", "dword", "signed", "unsigned", "real"]
                .into_iter()
                .enumerate()
            {
                let mut c = channel(&format!("{area}{}", 7 + 2 * i));
                c.settings.insert("type".into(), kind.into());
                channels.push(c);
            }
            channels.push(channel(&format!("{area}9.03")));
            channels.push(channel(&format!("{area}9.15")));
        }
        let mut edge = channel("DM65534");
        edge.settings.insert("type".into(), "dword".into());
        channels.extend([channel("DM65535"), edge, channel("CIO65535.15")]);
        let mut native = open(
            draft(&server.address, tcp),
            channels,
            SourcePurpose::Collect,
        )
        .await;
        let mut events = Vec::new();
        while events.len() < 31 * 7 + 3 {
            events.extend(batch(&mut native, 1000).await);
        }
        out += &format!("run tcp={tcp}\n");
        for event in events {
            let WireEvent::Reading { selected, sample } = event else {
                panic!("{event:?}")
            };
            assert_eq!(selected, sample.channel);
            out += &format!(
                "reading {} {} {} {:?} {:?} {:?} {:?} {}\n",
                sample.channel.protocol.namespace,
                sample.channel.address,
                sample.channel.encoding,
                sample.channel.settings,
                sample.quality,
                sample.status,
                sample.source_time_ms,
                sample
                    .payload
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect::<String>()
            );
        }
        for r in server.state.reads.lock().unwrap().iter() {
            out += &format!(
                "read code={:02x} word={} bit={} count={}\n",
                r.code, r.word, r.bit, r.count
            );
        }
    }
    let server = simulator::start(false, simulator::Fault::End, 1).await;
    let mut native = open(
        draft(&server.address, false),
        vec![channel("DM0")],
        SourcePurpose::Collect,
    )
    .await;
    out += &format!("fault end {:?}\n", batch(&mut native, 10).await);
    let server = simulator::start(false, simulator::Fault::Unreadable, 0).await;
    let mut d = draft(&server.address, false);
    d.values
        .insert("browse_ranges".into(), "DM12-14,CIO0-1,EM24:5-5".into());
    let mut native = open(d, vec![], SourcePurpose::Browse).await;
    let result = native
        .handle(
            SourceOperation::Browse {
                cursor: None,
                limit: 100,
            },
            ctx(),
        )
        .await;
    let SourceResult::Browsed { names, .. } = result else {
        panic!("{result:?}")
    };
    for n in names {
        out += &format!(
            "browse {} {} {:?} {:?}\n",
            n.name, n.display_name, n.path, n.channel.settings
        );
    }
    for address in [
        "DM0",
        "EM:0",
        "EM0:1",
        "EM25:0",
        "EM1",
        "CIO0.16",
        "CIO0.5",
        "DM65536",
        "dm0",
        "DM0;",
        "XX0",
        "DM-1",
        "WR1:0",
        "",
        ".",
        "EM24:65535.15",
    ] {
        out += &format!(
            "parse {address:?} {:?}\n",
            address.parse::<point::Point>().map(|p| p.to_string())
        );
    }
    for (area, word, bit, kind) in [
        ("DM", "65535", "", "real"),
        ("DM", "0", "1", "word"),
        ("DM", "0", "", "bit"),
        ("DM", "0", "", "float"),
        ("EM24", "0", "", "dword"),
        ("EM25", "0", "", "word"),
        ("HR", "65534", "", "dword"),
    ] {
        let values = [
            ("area", area),
            ("address", word),
            ("bit", bit),
            ("type", kind),
        ]
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .into();
        out += &format!(
            "values {area} {word} {bit:?} {kind} {:?}\n",
            point::Point::from_values(&values).map(|p| p.channel().settings)
        );
    }
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/golden.txt");
    kyubi_clr::proof::golden(&path, &out).unwrap();
}
#[tokio::test]
async fn point_types_call_the_shared_translation_contract() {
    use kyubi_clr::{
        profile::Wire,
        proof::{Case, contract},
    };
    use std::{io::Write, sync::Arc};
    let limits: kyubi_clr::Limits =
        serde_json::from_str(include_str!("../../../config/translation/limits.json")).unwrap();
    let rating: toml::Value =
        toml::from_str(include_str!("../../../connectors/native-fins/rating.toml")).unwrap();
    let sent = codec::Header {
        icf: 0x80,
        rsv: 0,
        gct: codec::GATEWAYS,
        dna: 0,
        da1: 1,
        da2: 0,
        sna: 0,
        sa1: 2,
        sa2: 0,
        sid: 7,
    };
    let reply = codec::Header {
        icf: 0xc0,
        dna: sent.sna,
        da1: sent.sa1,
        da2: sent.sa2,
        sna: sent.dna,
        sa1: sent.da1,
        sa2: sent.da2,
        ..sent
    };
    let mut file = tempfile::tempfile().unwrap();
    for (address, kind, values) in [
        (
            "DM0",
            "word",
            vec![vec![0x12, 0x34], vec![0xff, 0xff], vec![0, 0]],
        ),
        (
            "EM24:7",
            "real",
            vec![vec![0x3f, 0x80, 0, 0], vec![0x7f, 0xc0, 0, 1]],
        ),
        ("CIO9.15", "bit", vec![vec![1], vec![0], vec![1]]),
    ] {
        let kind: point::Kind = kind.parse().unwrap();
        let language = Arc::new(kind.layout().clone());
        let samples: Vec<Wire> = values
            .iter()
            .map(|bytes| Wire {
                path: address.into(),
                bytes: bytes.clone(),
            })
            .collect();
        let source = kyubi_core::SourceChannel {
            device: kyubi_core::DeviceId::new("translation-reference").unwrap(),
            adapter: "fins".into(),
            address: kyubi_core::ChannelAddress::new(address).unwrap(),
            encoding: kind.layout().encoding(),
        };
        let case = Case::from_profile(language, samples, source, limits.clone()).unwrap();
        let store = kyubi_core::testing::InMemoryLogStore::new(kyubi_core::LogId::raw(
            kyubi_core::EdgeId::new("translation-reference").unwrap(),
        ));
        let measured = contract(store, case, |wire| {
            // The reader's step: check the reply frame, seal its value, store it durably.
            let mut frame = reply.encode().to_vec();
            frame.extend(codec::Command::Memory.bytes());
            frame.extend([0, 0]);
            frame.extend(&wire.bytes);
            let data = codec::response(&frame, sent, codec::Command::Memory).unwrap();
            file.write_all(&kind.layout().payload(address, data).unwrap())
                .unwrap();
            file.sync_all().unwrap();
            Ok(())
        })
        .await
        .unwrap();
        eprintln!(
            "fins {address} translation per message {:?} beside its rated {} values/s",
            measured.translation_per_message, rating["values_per_second"]
        );
    }
}
#[test]
fn areas_and_types_are_data_and_hostile_tables_are_refused() {
    let memory = include_str!("../../../connectors/native-fins/memory.toml");
    let layouts = include_str!("../../../connectors/native-fins/layouts.toml");
    // Another area or type is one data change, no code.
    let more = memory.replace(
        "  { name = \"DM\",",
        "  { name = \"TK\", word = 0x46, bit = 0x06 },\n  { name = \"DM\",",
    );
    let p = profile::Profile::new(
        &more,
        &format!("{layouts}\n[layout.long]\nbytes = 8\norder = \"big\"\nencoding = \"bytes\"\n"),
    )
    .unwrap();
    let tk = p.area("TK").unwrap();
    assert_eq!((p.areas[tk].word, p.areas[tk].bit), (0x46, 0x06));
    assert_eq!(p.types[p.kind("long").unwrap()].units, 4);
    assert_eq!(p.area("EM25"), Err("Unsupported EM bank".into()));
    assert_eq!(p.area("EM05"), Err("Unsupported EM bank".into()));
    assert_eq!(p.area("EM+5"), Err("Invalid EM bank".into()));
    for (memory, layouts) in [
        (
            memory.replace("word = 0xb1", "word = 0xb0"),
            layouts.to_owned(),
        ),
        (
            memory.replace("bit = 0x31", "bit = 0xb0"),
            layouts.to_owned(),
        ),
        (
            memory.replace("name = \"WR\"", "name = \"DM\""),
            layouts.to_owned(),
        ),
        (
            memory.replace("name = \"WR\"", "name = \"WR'; DROP TABLE x;--\""),
            layouts.to_owned(),
        ),
        (
            memory.replace("name = \"WR\"", "name = \"../WR\""),
            layouts.to_owned(),
        ),
        (
            memory.replace("name = \"WR\"", "name = \"\""),
            layouts.to_owned(),
        ),
        (
            memory.replace("name = \"WR\"", "name = \"WR1\""),
            layouts.to_owned(),
        ),
        (
            memory.replace("name = \"EM3\"", "name = \"EMX\""),
            layouts.to_owned(),
        ),
        (
            memory.replace("name = \"EM3\"", "name = \"DM3\""),
            layouts.to_owned(),
        ),
        (
            memory.replace("word = 0xb1", "word = 256"),
            layouts.to_owned(),
        ),
        (
            memory.replace("{ name = \"WR\",", "{ write = true, name = \"WR\","),
            layouts.to_owned(),
        ),
        (
            memory.replace("bit = \"bit\"", "bit = \"missing\""),
            layouts.to_owned(),
        ),
        (
            memory.replace("word = \"word\"", "word = \"bit\""),
            layouts.to_owned(),
        ),
        (
            memory.to_owned(),
            layouts.replacen("bytes = 1", "bytes = 2", 1),
        ),
        (
            memory.to_owned(),
            layouts.replacen("bytes = 2", "bytes = 3", 1),
        ),
        (
            memory.to_owned(),
            layouts.replacen("bytes = 2", "bytes = 99999", 1),
        ),
        (
            memory.to_owned(),
            layouts.replacen("encoding = \"bytes\"", "encoding = \"bytes; rm -rf /\"", 1),
        ),
        (
            memory.to_owned(),
            layouts.replacen("order = \"big\"", "order = \"sideways\"", 1),
        ),
        (
            "area = []\n[point]\nbit = \"bit\"\nword = \"word\"\n".into(),
            layouts.to_owned(),
        ),
        ("not toml".into(), layouts.to_owned()),
        (memory.to_owned(), "[layout]\n".into()),
    ] {
        assert!(
            profile::Profile::new(&memory, &layouts).is_err(),
            "{memory}\n{layouts}"
        );
    }
}

#[test]
fn hostile_replies_and_tcp_frames_are_refused_never_a_panic() {
    let sent = codec::Header {
        icf: 0x80,
        rsv: 0,
        gct: codec::GATEWAYS,
        dna: 0,
        da1: 1,
        da2: 0,
        sna: 0,
        sa1: 2,
        sa2: 0,
        sid: 7,
    };
    let reply = codec::Header {
        icf: 0xc0,
        rsv: 0,
        gct: codec::GATEWAYS,
        dna: 0,
        da1: 2,
        da2: 0,
        sna: 0,
        sa1: 1,
        sa2: 0,
        sid: 7,
    };
    let command = codec::Command::Memory;
    let mut seed = reply.encode().to_vec();
    seed.extend(command.bytes());
    seed.extend([0, 0, 0x12, 0x34, 0x56, 0x78]);
    kyubi_clr::proof::hostile_bytes(&[seed.clone()], |bytes| {
        codec::response(bytes, sent, command).map_or(true, |data| data.len() < bytes.len())
    })
    .unwrap();
    let frame = codec::tcp_frame(2, &seed).unwrap();
    kyubi_clr::proof::hostile_bytes(&[frame], |bytes| {
        let _ = codec::tcp_data(bytes, 2);
        if let Ok(prefix) =
            <&[u8; codec::TCP_PREFIX]>::try_from(bytes.get(..codec::TCP_PREFIX).unwrap_or(&[]))
        {
            let _ = codec::tcp_length(prefix);
        }
        true
    })
    .unwrap();
}
