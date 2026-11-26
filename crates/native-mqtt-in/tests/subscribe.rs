//! The MQTT source role against loopback brokers: every wire language round trip,
//! Sparkplug host behaviour, read-only and seal-before-acknowledge, backpressure,
//! field broker behaviour, hostile input, measured rates, record/replay/shape.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use kyubi_adapter_contract::{
    adapter_source::{
        SourceOperation, SourcePurpose, SourceResult, WireChannel, WireEvent, WireProtocol,
    },
    connection_setup::SetupDraft,
};
use kyubi_clr::profile::{Model, Wire};
use kyubi_source_process::server::{Backend, RequestContext};
use kyubi_sparkplug::proto::{
    Metric, Payload, PropertySet, PropertyValue, Template, metric::Value as V,
    property_value::Value as P,
};
use native_mqtt_in::{
    broker::{Broker, Options},
    language::{Loaded, Out, Reader, STATUS_HISTORICAL, STATUS_NO_BIRTH, Scope},
    package::{self, DOCUMENTS, Native, Plan, Policy},
    recording::{self, Speed},
    session::{Endpoint, Subscription},
};
use prost::Message;
use rumqttc::QoS;
use std::{
    collections::BTreeMap,
    net::SocketAddr,
    sync::Arc,
    time::{Duration, Instant},
};

fn policy() -> Policy {
    DOCUMENTS.policy().unwrap()
}
fn language(name: &str) -> Loaded {
    package::language(name, &policy()).unwrap()
}
async fn broker(options: Options) -> Broker {
    Broker::start("127.0.0.1:0".parse().unwrap(), options)
        .await
        .unwrap()
}
fn plain() -> Options {
    Options::new(4 * 1024 * 1024, 65_536)
}
fn endpoint(addr: SocketAddr, qos: QoS) -> Endpoint {
    let p = policy();
    Endpoint {
        host: addr.ip().to_string(),
        port: addr.port(),
        tls: None,
        client_id: package::client_id("kyubi-test-"),
        keep_alive: Duration::from_secs(30),
        login: None,
        max_packet_bytes: p.max_packet_bytes.get(),
        connect_timeout: Duration::from_secs(5),
        qos,
        clean_session: true,
        inflight: p.inflight.get(),
    }
}
async fn send(addr: SocketAddr, messages: &[(String, Vec<u8>)]) {
    let timed = messages
        .iter()
        .map(|(t, b)| (t.clone(), b.clone(), 0))
        .collect::<Vec<_>>();
    recording::publish(
        addr,
        &package::client_id("kyubi-pub-"),
        &timed,
        Speed::Max,
        recording::Pace {
            max_packet_bytes: 8 << 20,
            ..DOCUMENTS.policy().unwrap().pace()
        },
    )
    .await
    .unwrap();
}
fn sp_metric(name: Option<&str>, alias: Option<u64>, datatype: u32, value: Option<V>) -> Metric {
    Metric {
        name: name.map(str::to_owned),
        alias,
        timestamp: Some(1_700_000_000_000),
        datatype: Some(datatype),
        is_historical: None,
        is_transient: None,
        is_null: value.is_none().then_some(true),
        properties: None,
        value,
    }
}
fn props(pairs: &[(&str, P)]) -> Option<PropertySet> {
    Some(PropertySet {
        keys: pairs.iter().map(|(k, _)| (*k).to_owned()).collect(),
        values: pairs
            .iter()
            .map(|(_, v)| PropertyValue {
                r#type: Some(12),
                is_null: None,
                value: Some(v.clone()),
            })
            .collect(),
    })
}
fn sp(seq: Option<u64>, metrics: Vec<Metric>) -> Vec<u8> {
    Payload {
        timestamp: Some(1_700_000_000_000),
        metrics,
        seq,
        uuid: None,
        body: None,
    }
    .encode_to_vec()
}
fn readings(out: &[Out]) -> Vec<(String, String, u32)> {
    out.iter()
        .filter_map(|o| match o {
            Out::Reading(p) => Some((
                p.model.key.clone(),
                p.model.value.get().to_owned(),
                p.status,
            )),
            _ => None,
        })
        .collect()
}
fn gaps(out: &[Out]) -> Vec<(Scope, &'static str)> {
    out.iter()
        .filter_map(|o| match o {
            Out::Gap { scope, reason, .. } => Some((scope.clone(), *reason)),
            _ => None,
        })
        .collect()
}
fn departures(out: &[Out]) -> Vec<&'static str> {
    out.iter()
        .filter_map(|o| match o {
            Out::Departure { kind, .. } => Some(*kind),
            _ => None,
        })
        .collect()
}
fn refused(out: &[Out]) -> Vec<&'static str> {
    out.iter()
        .filter_map(|o| match o {
            Out::Refused(c) => Some(*c),
            _ => None,
        })
        .collect()
}
fn model(
    key: &str,
    value: &str,
    time: Option<i64>,
    quality: Option<u8>,
    unit: Option<&str>,
) -> Model {
    Model {
        key: key.into(),
        value: serde_json::value::RawValue::from_string(value.into()).unwrap(),
        time_ms: time,
        quality,
        unit: unit.map(Into::into),
        status: None,
    }
}

/// Representative messages of each shipped language, as models.
fn samples() -> Vec<(&'static str, Vec<Vec<Model>>)> {
    vec![
        (
            "sparkplug-b.json",
            vec![
                vec![
                    model(
                        "plant/edge1/pump3/speed",
                        "1480",
                        Some(1_700_000_000_001),
                        Some(1),
                        Some("rpm"),
                    ),
                    model(
                        "plant/edge1/pump3/running",
                        "true",
                        Some(1_700_000_000_001),
                        Some(3),
                        None,
                    ),
                ],
                vec![model(
                    "plant/edge1/pump3/note",
                    "\"seal leak\"",
                    Some(1_700_000_000_002),
                    None,
                    None,
                )],
            ],
        ),
        (
            "topic-value.json",
            vec![
                vec![model("plant/line1/pump3/speed", "1480", None, None, None)],
                vec![model(
                    "plant/line1/pump3/state",
                    "\"running\"",
                    None,
                    None,
                    None,
                )],
            ],
        ),
        (
            "uns-json.json",
            vec![
                vec![model(
                    "acme/site1/area2/line3/temp",
                    "21.5",
                    Some(1_700_000_000_000),
                    Some(1),
                    None,
                )],
                vec![model(
                    "acme/site1/area2/line3/flow",
                    "null",
                    None,
                    None,
                    None,
                )],
            ],
        ),
        (
            "iot-gateway-json.json",
            vec![
                vec![
                    model(
                        "Channel1.Device1.Tag1",
                        "12",
                        Some(1_527_867_430_640),
                        Some(1),
                        None,
                    ),
                    model(
                        "Channel1.Device1.Tag2",
                        "\"on\"",
                        Some(1_527_867_430_641),
                        Some(3),
                        None,
                    ),
                ],
                vec![model(
                    "Channel1.Device1.Tag1",
                    "13",
                    Some(1_527_867_430_700),
                    Some(1),
                    None,
                )],
            ],
        ),
        (
            "opcua-pubsub-json.json",
            vec![
                vec![
                    model(
                        "Temperature",
                        "21.5",
                        Some(1_709_208_000_500),
                        Some(1),
                        None,
                    ),
                    model("Pressure", "1.25", None, Some(3), None),
                ],
                vec![model(
                    "Temperature",
                    "21.6",
                    Some(1_709_208_001_500),
                    Some(2),
                    None,
                )],
            ],
        ),
        (
            "influx-line.json",
            vec![
                vec![
                    model(
                        r#"["weather",{"location":"us west"},"temperature"]"#,
                        "82.5",
                        Some(1_465_839_830_100),
                        None,
                        None,
                    ),
                    model(
                        r#"["weather",{"location":"us west"},"count"]"#,
                        "7",
                        Some(1_465_839_830_100),
                        None,
                        None,
                    ),
                ],
                vec![model(
                    r#"["weather",{},"label"]"#,
                    "\"a \\\"quoted\\\" word\"",
                    None,
                    None,
                    None,
                )],
            ],
        ),
    ]
}

fn json(models: &[Model]) -> String {
    serde_json::to_string(models).unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn every_shipped_language_round_trips_through_a_local_broker() {
    let b = broker(plain()).await;
    for (name, messages) in samples() {
        let loaded = language(name);
        let lang = loaded.language();
        let wires = messages
            .iter()
            .map(|m| lang.encode_all(m).unwrap())
            .collect::<Vec<_>>();
        let filters = wires
            .iter()
            .map(|w| w.path.clone())
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>();
        let mut sub = Subscription::open(&endpoint(b.address(), QoS::AtLeastOnce), &filters)
            .await
            .unwrap();
        send(
            b.address(),
            &wires
                .iter()
                .map(|w| (w.path.clone(), w.bytes.clone()))
                .collect::<Vec<_>>(),
        )
        .await;
        let mut reader = loaded.reader();
        for expected in &messages {
            let publish = sub
                .next(tokio::time::Instant::now() + Duration::from_secs(5))
                .await
                .unwrap()
                .expect("message through the broker");
            let mut out = Vec::new();
            reader.accept(&publish.topic, &publish.payload, &mut out);
            assert!(refused(&out).is_empty(), "{name}: {out:?}");
            let got = out
                .into_iter()
                .filter_map(|o| match o {
                    Out::Reading(p) => Some(p.model),
                    _ => None,
                })
                .collect::<Vec<_>>();
            assert_eq!(json(&got), json(expected), "{name}");
        }
    }
}

#[tokio::test]
async fn each_language_passes_the_shared_translation_proof() {
    use std::io::Write;
    let mut file = tempfile::tempfile().unwrap();
    for (name, messages) in samples() {
        let lang = language(name).language();
        let wires = messages
            .iter()
            .map(|m| lang.encode_all(m).unwrap())
            .collect::<Vec<_>>();
        let measured = kyubi_clr::proof::check(lang.as_ref(), &wires, |wire| {
            file.write_all(&wire.bytes).unwrap();
            file.sync_all().unwrap();
            Ok(())
        })
        .unwrap();
        eprintln!("{name}: {measured:?}");
    }
    // A one-value-per-message language also runs the swap-under-load contract.
    let lang = language("topic-value.json").language();
    let samples = (0..200)
        .map(|n| Wire {
            path: format!("plant/line1/p{}/speed", n % 10),
            bytes: n.to_string().into_bytes(),
        })
        .collect();
    let source = kyubi_core::SourceChannel {
        device: kyubi_core::DeviceId::new("mqtt-reference").unwrap(),
        adapter: policy().namespace,
        address: kyubi_core::ChannelAddress::new("plant/line1/p0/speed").unwrap(),
        encoding: kyubi_core::PayloadEncoding::Json,
    };
    let case =
        kyubi_clr::proof::Case::from_profile(lang, samples, source, policy().limits).unwrap();
    let store = kyubi_core::testing::InMemoryLogStore::new(kyubi_core::LogId::raw(
        kyubi_core::EdgeId::new("mqtt-reference").unwrap(),
    ));
    kyubi_clr::proof::contract(store, case, |wire| {
        file.write_all(&wire.bytes).unwrap();
        file.sync_all().unwrap();
        Ok(())
    })
    .await
    .unwrap();
}

#[test]
fn a_new_json_shape_needs_only_a_new_profile_file() {
    // A shape no shipped file knows: {"d":{"tag":..,"val":..,"ts":"..","ok":"Y"}} on site/feed.
    let file = br#"{"capability":"read","format":{"kind":"json"},"path":["site","feed"],"fields":{"key":["d","tag"],"value":["d","val"],"time":["d","ts"],"quality":["d","ok"]},"value_type":"json","time_format":"rfc3339","quality":{"Y":1,"N":3}}"#;
    let loaded = Loaded::load(file, policy().limits).unwrap();
    let mut reader = loaded.reader();
    let mut out = Vec::new();
    reader.accept(
        "site/feed",
        br#"{"d":{"tag":"boiler.temp","val":88.5,"ts":"2024-01-01T00:00:00Z","ok":"N"}}"#,
        &mut out,
    );
    let Out::Reading(p) = &out[0] else {
        panic!("{out:?}")
    };
    assert_eq!(
        (
            p.model.key.as_str(),
            p.model.value.get(),
            p.model.time_ms,
            p.model.quality
        ),
        ("boiler.temp", "88.5", Some(1_704_067_200_000), Some(3))
    );
    assert!(matches!(
        loaded.language().encode(&p.model),
        Err(kyubi_clr::Error::Direction)
    ));
}

fn host() -> Box<dyn Reader> {
    language("sparkplug-b.json").reader()
}

#[test]
fn births_teach_aliases_units_and_quality_and_data_is_read_by_alias() {
    let mut h = host();
    let mut out = Vec::new();
    h.accept(
        "spBv1.0/plant/NBIRTH/edge1",
        &sp(
            Some(0),
            vec![
                sp_metric(Some("bdSeq"), None, 8, Some(V::LongValue(3))),
                sp_metric(
                    Some("Node Control/Rebirth"),
                    None,
                    11,
                    Some(V::BooleanValue(false)),
                ),
            ],
        ),
        &mut out,
    );
    let mut speed = sp_metric(Some("speed"), Some(1), 10, Some(V::DoubleValue(1480.0)));
    speed.properties = props(&[
        ("engUnit", P::StringValue("rpm".into())),
        ("Quality", P::IntValue(192)),
    ]);
    let mut level = sp_metric(Some("level"), Some(2), 3, Some(V::IntValue((-5i32) as u32)));
    level.properties = props(&[("quality", P::StringValue("uncertain".into()))]);
    h.accept(
        "spBv1.0/plant/DBIRTH/edge1/pump3",
        &sp(Some(1), vec![speed, level]),
        &mut out,
    );
    let mut data = sp_metric(None, Some(2), 3, Some(V::IntValue(7)));
    data.is_historical = Some(true);
    h.accept(
        "spBv1.0/plant/DDATA/edge1/pump3",
        &sp(Some(2), vec![data, sp_metric(None, Some(1), 10, None)]),
        &mut out,
    );
    let r = readings(&out);
    assert_eq!(
        r,
        [
            ("plant/edge1/bdSeq".into(), "3".into(), 0),
            ("plant/edge1/Node Control/Rebirth".into(), "false".into(), 0),
            ("plant/edge1/pump3/speed".into(), "1480.0".into(), 0),
            ("plant/edge1/pump3/level".into(), "-5".into(), 0),
            (
                "plant/edge1/pump3/level".into(),
                "7".into(),
                STATUS_HISTORICAL
            ),
            ("plant/edge1/pump3/speed".into(), "null".into(), 0),
        ]
    );
    let speed = out
        .iter()
        .find_map(|o| match o {
            Out::Reading(p) if p.model.key.ends_with("speed") => Some(p.clone()),
            _ => None,
        })
        .unwrap();
    assert_eq!(
        (speed.model.quality, speed.model.unit.as_deref()),
        (Some(1), Some("rpm"))
    );
    assert_eq!(speed.names.unwrap().datatype.as_deref(), Some("Double"));
    assert!(
        gaps(&out).is_empty() && departures(&out).is_empty(),
        "{out:?}"
    );
}

#[test]
fn a_sequence_gap_a_death_and_a_lost_broker_are_declared_never_silent() {
    let mut h = host();
    let mut out = Vec::new();
    h.accept(
        "spBv1.0/g/NBIRTH/n",
        &sp(
            Some(0),
            vec![
                sp_metric(Some("bdSeq"), None, 8, Some(V::LongValue(1))),
                sp_metric(Some("a"), Some(1), 10, Some(V::DoubleValue(1.0))),
            ],
        ),
        &mut out,
    );
    h.accept(
        "spBv1.0/g/NDATA/n",
        &sp(
            Some(1),
            vec![sp_metric(None, Some(1), 10, Some(V::DoubleValue(2.0)))],
        ),
        &mut out,
    );
    h.accept(
        "spBv1.0/g/NDATA/n",
        &sp(
            Some(5),
            vec![sp_metric(None, Some(1), 10, Some(V::DoubleValue(3.0)))],
        ),
        &mut out,
    );
    assert_eq!(gaps(&out), [(Scope::Under("g/n/".into()), "seq_gap")]);
    assert_eq!(departures(&out), ["seq_gap"]);
    assert_eq!(readings(&out).len(), 4, "values after a gap are still kept");
    out.clear();
    // A death naming an older session is stale and ignored; the current one is a gap.
    h.accept(
        "spBv1.0/g/NDEATH/n",
        &sp(
            None,
            vec![sp_metric(Some("bdSeq"), None, 8, Some(V::LongValue(0)))],
        ),
        &mut out,
    );
    assert_eq!(departures(&out), ["stale_death"]);
    h.accept(
        "spBv1.0/g/NDEATH/n",
        &sp(
            None,
            vec![sp_metric(Some("bdSeq"), None, 8, Some(V::LongValue(1)))],
        ),
        &mut out,
    );
    assert_eq!(
        gaps(&out),
        [(Scope::Under("g/n/".into()), "source_keeps_no_history")]
    );
    h.accept("spBv1.0/g/DDEATH/n/d", &sp(Some(0), vec![]), &mut out);
    assert_eq!(
        gaps(&out)[1],
        (Scope::Under("g/n/d/".into()), "source_keeps_no_history")
    );
    out.clear();
    h.disconnected(&mut out);
    assert_eq!(gaps(&out), [(Scope::All, "source_keeps_no_history")]);
    // Recovery on the next birth: sequence restarts without a gap.
    out.clear();
    h.accept(
        "spBv1.0/g/NBIRTH/n",
        &sp(
            Some(0),
            vec![sp_metric(Some("a"), Some(1), 10, Some(V::DoubleValue(4.0)))],
        ),
        &mut out,
    );
    h.accept(
        "spBv1.0/g/NDATA/n",
        &sp(
            Some(1),
            vec![sp_metric(None, Some(1), 10, Some(V::DoubleValue(5.0)))],
        ),
        &mut out,
    );
    assert!(gaps(&out).is_empty());
    assert_eq!(readings(&out).len(), 2);
}

#[test]
fn partly_compliant_nodes_are_read_and_every_departure_is_counted() {
    let mut h = host();
    let mut out = Vec::new();
    // Data with full names and no birth ever seen (the broker keeps no births).
    h.accept(
        "spBv1.0/g/DDATA/hmi/panel",
        &sp(
            Some(17),
            vec![sp_metric(
                Some("Tank Level"),
                None,
                9,
                Some(V::FloatValue(1.1)),
            )],
        ),
        &mut out,
    );
    assert_eq!(
        readings(&out),
        [(
            "g/hmi/panel/Tank Level".into(),
            "1.1".into(),
            STATUS_NO_BIRTH
        )]
    );
    assert_eq!(departures(&out), ["data_before_birth"]);
    // No seq at all, a reset, a datatype this host cannot represent.
    out.clear();
    h.accept(
        "spBv1.0/g/DDATA/hmi/panel",
        &sp(
            None,
            vec![sp_metric(
                Some("Tank Level"),
                None,
                9,
                Some(V::FloatValue(1.2)),
            )],
        ),
        &mut out,
    );
    let mut grid = sp_metric(Some("Grid"), None, 16, None);
    grid.is_null = None;
    h.accept(
        "spBv1.0/g/DDATA/hmi/panel",
        &sp(Some(0), vec![grid]),
        &mut out,
    );
    let d = departures(&out);
    assert!(
        d.contains(&"seq_missing") && d.contains(&"seq_gap") && d.contains(&"unsupported_datatype"),
        "{d:?}"
    );
    // A birth arriving later fills the metadata in; then values are no longer marked.
    out.clear();
    h.accept("spBv1.0/g/NBIRTH/hmi", &sp(Some(0), vec![]), &mut out);
    let mut level = sp_metric(Some("Tank Level"), Some(9), 9, Some(V::FloatValue(1.3)));
    level.properties = props(&[("engUnit", P::StringValue("m".into()))]);
    h.accept(
        "spBv1.0/g/DBIRTH/hmi/panel",
        &sp(Some(1), vec![level]),
        &mut out,
    );
    h.accept(
        "spBv1.0/g/DDATA/hmi/panel",
        &sp(
            Some(2),
            vec![sp_metric(None, Some(9), 9, Some(V::FloatValue(1.4)))],
        ),
        &mut out,
    );
    let last = out
        .iter()
        .rev()
        .find_map(|o| match o {
            Out::Reading(p) => Some(p.clone()),
            _ => None,
        })
        .unwrap();
    assert_eq!((last.status, last.model.unit.as_deref()), (0, Some("m")));
}

#[test]
fn alias_only_data_waits_for_its_birth_bounded_then_is_declared_lost() {
    let mut h = host();
    let mut out = Vec::new();
    for seq in 0..3 {
        h.accept(
            "spBv1.0/g/DDATA/n/d",
            &sp(
                Some(seq),
                vec![sp_metric(
                    None,
                    Some(4),
                    10,
                    Some(V::DoubleValue(seq as f64)),
                )],
            ),
            &mut out,
        );
    }
    assert!(readings(&out).is_empty(), "held, not guessed");
    h.accept("spBv1.0/g/NBIRTH/n", &sp(Some(0), vec![]), &mut out);
    h.accept(
        "spBv1.0/g/DBIRTH/n/d",
        &sp(
            Some(1),
            vec![sp_metric(Some("x"), Some(4), 10, Some(V::DoubleValue(9.0)))],
        ),
        &mut out,
    );
    let values = readings(&out).into_iter().map(|r| r.1).collect::<Vec<_>>();
    assert_eq!(
        values,
        ["9.0", "0.0", "1.0", "2.0"],
        "held values released in order after the birth"
    );
    // Past the configured hold, the oldest is declared lost with its cause.
    let mut h = host();
    let mut out = Vec::new();
    let held = 1000;
    for seq in 0..=held {
        h.accept(
            "spBv1.0/g/DDATA/n/d",
            &sp(
                Some(seq % 256),
                vec![sp_metric(None, Some(4), 10, Some(V::DoubleValue(1.0)))],
            ),
            &mut out,
        );
    }
    assert_eq!(
        gaps(&out),
        [(Scope::Under("g/n/".into()), "alias_without_birth")]
    );
}

#[test]
fn template_instances_become_one_channel_per_member_with_the_kind_hint() {
    let mut h = host();
    let mut out = Vec::new();
    let mut member = sp_metric(Some("level"), None, 10, None);
    member.properties = props(&[
        ("engUnit", P::StringValue("m".into())),
        ("Documentation", P::StringValue("tank level".into())),
    ]);
    let definition = sp_metric(
        Some("_types_/tank"),
        None,
        19,
        Some(V::TemplateValue(Template {
            version: Some("1".into()),
            metrics: vec![member],
            template_ref: None,
            is_definition: Some(true),
        })),
    );
    h.accept(
        "spBv1.0/g/NBIRTH/n",
        &sp(Some(0), vec![definition]),
        &mut out,
    );
    let instance = |birth: bool, v: f64| {
        sp_metric(
            birth.then_some("tk-1"),
            Some(5),
            19,
            Some(V::TemplateValue(Template {
                version: Some("1".into()),
                metrics: vec![sp_metric(Some("level"), None, 10, Some(V::DoubleValue(v)))],
                template_ref: Some("tank".into()),
                is_definition: Some(false),
            })),
        )
    };
    h.accept(
        "spBv1.0/g/DBIRTH/n/d",
        &sp(Some(1), vec![instance(true, 1.5)]),
        &mut out,
    );
    h.accept(
        "spBv1.0/g/DDATA/n/d",
        &sp(Some(2), vec![instance(false, 1.75)]),
        &mut out,
    );
    let points = out
        .iter()
        .filter_map(|o| match o {
            Out::Reading(p) => Some(p.clone()),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(points.len(), 2);
    assert_eq!(points[1].model.key, "g/n/d/tk-1/level");
    assert_eq!(points[1].model.value.get(), "1.75");
    let names = points[0].names.clone().unwrap();
    assert_eq!(
        (
            names.kind.as_deref(),
            names.unit.as_deref(),
            names.documentation.as_deref()
        ),
        (Some("tank"), Some("m"), Some("tank level"))
    );
}

#[test]
fn hostile_messages_are_refused_and_counted_never_a_crash() {
    let mut h = host();
    let mut out = Vec::new();
    h.accept("spBv1.0/g/NBIRTH/n", b"\xff\xff\xff not protobuf", &mut out);
    h.accept(
        "spBv1.0/g/NBIRTH/n",
        &sp(
            Some(0),
            vec![
                sp_metric(Some("a+b"), Some(1), 10, Some(V::DoubleValue(1.0))),
                sp_metric(Some("x#"), Some(2), 10, Some(V::DoubleValue(1.0))),
                sp_metric(Some("ok"), Some(3), 10, Some(V::DoubleValue(1.0))),
                sp_metric(Some("again"), Some(3), 10, Some(V::DoubleValue(1.0))),
                sp_metric(
                    Some("'; DROP TABLE readings; --"),
                    Some(4),
                    12,
                    Some(V::StringValue("$(whoami)".into())),
                ),
            ],
        ),
        &mut out,
    );
    h.accept("not/sparkplug", b"1", &mut out);
    let huge = vec![0u8; 100 * 1024 * 1024];
    h.accept("spBv1.0/g/NDATA/n", &huge, &mut out);
    drop(huge);
    assert_eq!(
        refused(&out),
        [
            "malformed",
            "hostile_name",
            "hostile_name",
            "alias_collision",
            "not_in_language",
            "over_budget"
        ]
    );
    let names = readings(&out).into_iter().map(|r| r.0).collect::<Vec<_>>();
    assert_eq!(
        names,
        ["g/n/ok", "g/n/'; DROP TABLE readings; --"],
        "hostile text stays data"
    );
    // A file that refuses '/' in names refuses it too.
    let strict = Loaded::load(
        include_str!("../../../connectors/native-mqtt-in/languages/sparkplug-b.json")
            .replace("\"births\"", "\"metric_slash\":\"refuse\",\"births\"")
            .as_bytes(),
        policy().limits,
    )
    .unwrap();
    let mut h = strict.reader();
    let mut out = Vec::new();
    h.accept(
        "spBv1.0/g/NBIRTH/n",
        &sp(
            Some(0),
            vec![sp_metric(
                Some("a/b"),
                Some(1),
                10,
                Some(V::DoubleValue(1.0)),
            )],
        ),
        &mut out,
    );
    assert_eq!(refused(&out), ["hostile_name"]);
    // Hostile language files are refused when loaded.
    for bad in [
        &b"{"[..],
        br#"{"decoder":"shell"}"#,
        br#"{"decoder":"sparkplug_b"}"#,
        br#"{"decoder":"influx_line","path":["a/b"]}"#,
    ] {
        assert!(Loaded::load(bad, policy().limits).is_err());
    }
}

#[test]
fn a_birth_of_ten_thousand_metrics_is_learned_and_measured() {
    let mut h = host();
    let metrics = (0..10_000u64)
        .map(|i| {
            sp_metric(
                Some(&format!("m{i}")),
                Some(i + 1),
                10,
                Some(V::DoubleValue(i as f64)),
            )
        })
        .collect::<Vec<_>>();
    let birth = sp(Some(1), metrics);
    let mut out = Vec::new();
    h.accept("spBv1.0/g/NBIRTH/n", &sp(Some(0), vec![]), &mut out);
    let started = Instant::now();
    h.accept("spBv1.0/g/DBIRTH/n/d", &birth, &mut out);
    let took = started.elapsed();
    assert_eq!(readings(&out).len(), 10_000);
    let data = sp(
        Some(2),
        (0..10_000u64)
            .map(|i| sp_metric(None, Some(i + 1), 10, Some(V::DoubleValue(1.0))))
            .collect(),
    );
    out.clear();
    let started = Instant::now();
    h.accept("spBv1.0/g/DDATA/n/d", &data, &mut out);
    let data_took = started.elapsed();
    assert_eq!(readings(&out).len(), 10_000);
    eprintln!(
        "MEASURED birth_of_10000_metrics: bytes={} birth_ms={:.1} data_by_alias_ms={:.1}",
        birth.len(),
        took.as_secs_f64() * 1000.0,
        data_took.as_secs_f64() * 1000.0
    );
}

// --- the installed backend against a broker -------------------------------

struct Session {
    native: Native,
    id: u64,
}
impl Session {
    fn new() -> Self {
        Self::with(policy())
    }
    fn with(policy: Policy) -> Self {
        Self {
            native: Native::with_policy(policy),
            id: 0,
        }
    }
    async fn call(&mut self, operation: SourceOperation) -> SourceResult {
        self.id += 1;
        self.native
            .handle(
                operation,
                RequestContext {
                    request_id: self.id,
                    reply_bytes: (64 << 20).try_into().unwrap(),
                },
            )
            .await
    }
    async fn open(&mut self, s: SetupDraft, channels: Vec<WireChannel>) {
        let r = self
            .call(SourceOperation::Open {
                connection: "c".into(),
                resume: None,
                purpose: SourcePurpose::Collect,
                settings: s,
                channels,
            })
            .await;
        assert!(matches!(r, SourceResult::Opened { .. }), "{r:?}");
    }
    /// One host cycle: Read, then seal what was offered.
    async fn cycle(
        &mut self,
        limit: usize,
    ) -> (
        Vec<WireEvent>,
        bool,
        Option<kyubi_adapter_contract::adapter_source::SourceFailure>,
    ) {
        match self.call(SourceOperation::Read { limit }).await {
            SourceResult::Positioned { batch, token } => {
                let SourceResult::Events {
                    events,
                    finished,
                    issue,
                    ..
                } = *batch
                else {
                    panic!("batch")
                };
                let sealed = self.call(SourceOperation::SealedThrough { token }).await;
                assert!(
                    matches!(sealed, SourceResult::SealedThrough {}),
                    "{sealed:?}"
                );
                (events, finished, issue)
            }
            SourceResult::Events {
                events,
                finished,
                issue,
                ..
            } => (events, finished, issue),
            other => panic!("{other:?}"),
        }
    }
}
fn settings(addr: SocketAddr, language: &str, topics: &[&str]) -> SetupDraft {
    let mut s = DOCUMENTS.declaration().unwrap().initial_draft().unwrap();
    for (k, v) in [
        ("host", addr.ip().to_string()),
        ("port", addr.port().to_string()),
        ("tls", "false".into()),
        ("language", language.into()),
        ("topics", serde_json::to_string(topics).unwrap()),
        ("client_id_prefix", "kyubi-test-".into()),
    ] {
        s.values.insert(k.into(), v);
    }
    s
}
fn channel(address: &str) -> WireChannel {
    WireChannel {
        settings: BTreeMap::new(),
        protocol: WireProtocol {
            namespace: policy().namespace,
        },
        address: address.into(),
        encoding: "json".into(),
    }
}
fn values(events: &[WireEvent]) -> Vec<(String, serde_json::Value)> {
    events
        .iter()
        .filter_map(|e| match e {
            WireEvent::Reading { sample, .. } => {
                let v: serde_json::Value = serde_json::from_slice(&sample.payload).unwrap();
                Some((sample.channel.address.clone(), v["value"].clone()))
            }
            _ => None,
        })
        .collect()
}
async fn collect(s: &mut Session, want: usize, within: Duration) -> Vec<WireEvent> {
    let end = Instant::now() + within;
    let mut all = Vec::new();
    while values(&all).len() < want && Instant::now() < end {
        all.extend(s.cycle(4096).await.0);
    }
    all
}

#[tokio::test(flavor = "multi_thread")]
async fn reads_only_and_acknowledges_each_delivery_only_after_its_seal() {
    let b = broker(plain()).await;
    let mut s = Session::new();
    s.open(
        settings(b.address(), "topic-value.json", &["plant/#"]),
        vec![channel("plant/a"), channel("plant/b")],
    )
    .await;
    let reader = |b: &Broker| {
        b.stats()
            .into_iter()
            .find(|(id, _)| id.starts_with("kyubi-test-"))
            .map(|(_, s)| s)
            .unwrap_or_default()
    };
    // First Read connects; then one value arrives.
    s.cycle(16).await;
    send(b.address(), &[("plant/a".into(), b"1".to_vec())]).await;
    let token = loop {
        match s.call(SourceOperation::Read { limit: 16 }).await {
            SourceResult::Positioned { batch, token } => {
                let SourceResult::Events { events, .. } = *batch else {
                    panic!()
                };
                assert_eq!(values(&events).len(), 1);
                break token;
            }
            SourceResult::Events { .. } => {}
            other => panic!("{other:?}"),
        }
    };
    // Offered, not sealed: a second Read is refused and nothing is acknowledged.
    assert!(matches!(
        s.call(SourceOperation::Read { limit: 16 }).await,
        SourceResult::Failed { .. }
    ));
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(reader(&b).acks_sent, 0, "held at the broker until sealed");
    assert!(matches!(
        s.call(SourceOperation::SealedThrough { token }).await,
        SourceResult::SealedThrough {}
    ));
    // The next polls send the acknowledgement.
    let end = Instant::now() + Duration::from_secs(10);
    while reader(&b).acks_sent < 1 && Instant::now() < end {
        s.cycle(16).await;
    }
    assert_eq!(reader(&b).acks_sent, 1);
    // An unselected topic is counted and acknowledged at once: it will never be sealed.
    send(b.address(), &[("plant/c".into(), b"3".to_vec())]).await;
    let end = Instant::now() + Duration::from_secs(10);
    while reader(&b).acks_sent < 2 && Instant::now() < end {
        s.cycle(16).await;
    }
    let stats = reader(&b);
    assert_eq!(
        (stats.publishes_sent, stats.acks_sent),
        (0, 2),
        "no PUBLISH ever leaves the reader"
    );
    assert_eq!(stats.filters, ["plant/#"]);
    assert_eq!(s.native.status().not_selected, 1);
    s.call(SourceOperation::Close {}).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_full_handoff_stops_reading_the_broker_and_loses_nothing() {
    let b = broker(plain()).await;
    let mut small = policy();
    small.pending_events = 8.try_into().unwrap();
    let mut s = Session::with(small);
    s.open(
        settings(b.address(), "topic-value.json", &["plant/#"]),
        vec![channel("plant/a")],
    )
    .await;
    s.cycle(4).await;
    let n = 500;
    let messages = (0..n)
        .map(|i| ("plant/a".to_owned(), i.to_string().into_bytes()))
        .collect::<Vec<_>>();
    send(b.address(), &messages).await;
    let events = collect(&mut s, n, Duration::from_secs(60)).await;
    let got = values(&events)
        .into_iter()
        .map(|(_, v)| v.as_u64().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(
        got,
        (0..n as u64).collect::<Vec<_>>(),
        "no loss, doubling or reordering"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn sustained_rate_is_measured_without_loss_doubling_or_reordering() {
    let b = broker(plain()).await;
    let mut s = Session::new();
    let metrics = 10;
    let channels = (0..metrics)
        .map(|m| channel(&format!("g/n/d/m{m}")))
        .collect();
    s.open(
        settings(b.address(), "sparkplug-b.json", &["spBv1.0/g/#"]),
        channels,
    )
    .await;
    s.cycle(16).await;
    let n = 5_000u64;
    let mut messages = vec![
        ("spBv1.0/g/NBIRTH/n".to_owned(), sp(Some(0), vec![])),
        (
            "spBv1.0/g/DBIRTH/n/d".to_owned(),
            sp(
                Some(1),
                (0..metrics)
                    .map(|m| {
                        sp_metric(
                            Some(&format!("m{m}")),
                            Some(m + 1),
                            8,
                            Some(V::LongValue(0)),
                        )
                    })
                    .collect(),
            ),
        ),
    ];
    for i in 1..=n {
        messages.push((
            "spBv1.0/g/DDATA/n/d".to_owned(),
            sp(
                Some((i + 1) % 256),
                (0..metrics)
                    .map(|m| sp_metric(None, Some(m + 1), 8, Some(V::LongValue(i))))
                    .collect(),
            ),
        ));
    }
    let started = Instant::now();
    let publisher = tokio::spawn({
        let addr = b.address();
        async move { send(addr, &messages).await }
    });
    let events = collect(
        &mut s,
        ((n + 1) * metrics) as usize,
        Duration::from_secs(300),
    )
    .await;
    let took = started.elapsed();
    publisher.await.unwrap();
    let got = values(&events);
    assert_eq!(got.len() as u64, (n + 1) * metrics);
    for m in 0..metrics {
        let series = got
            .iter()
            .filter(|(a, _)| *a == format!("g/n/d/m{m}"))
            .map(|(_, v)| v.as_u64().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(series, (0..=n).collect::<Vec<_>>(), "m{m}");
    }
    assert!(!events.iter().any(|e| matches!(e, WireEvent::Gap { .. })));
    eprintln!(
        "MEASURED sustained: messages_per_second={:.0} metrics_per_second={:.0} (loopback broker, QoS 1 held until sealed, in-process host cycle)",
        (n + 2) as f64 / took.as_secs_f64(),
        ((n + 1) * metrics) as f64 / took.as_secs_f64()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_kicked_client_and_a_broker_restart_are_gaps_then_reading_resumes() {
    let b = broker(plain()).await;
    let addr = b.address();
    let mut s = Session::new();
    s.open(
        settings(addr, "topic-value.json", &["plant/#"]),
        vec![channel("plant/a")],
    )
    .await;
    s.cycle(4).await;
    send(addr, &[("plant/a".into(), b"1".to_vec())]).await;
    assert_eq!(
        values(&collect(&mut s, 1, Duration::from_secs(10)).await).len(),
        1
    );
    b.kick_all();
    let mut events = Vec::new();
    for _ in 0..5 {
        events.extend(s.cycle(16).await.0);
    }
    assert!(events.iter().any(|e| matches!(e, WireEvent::Loss { cause } if *cause == kyubi_core::GapCause::Disconnected.code())), "{events:?}");
    b.stop().await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    let b = Broker::start(addr, plain()).await.unwrap();
    // Reconnects after the retry delay and reads again.
    let end = Instant::now() + Duration::from_secs(20);
    while !s
        .native
        .status()
        .connections
        .get("connected")
        .is_some_and(|n| *n >= 3)
        && Instant::now() < end
    {
        s.cycle(16).await;
    }
    send(addr, &[("plant/a".into(), b"2".to_vec())]).await;
    let got = values(&collect(&mut s, 1, Duration::from_secs(10)).await);
    assert_eq!(got, [("plant/a".to_owned(), serde_json::json!(2))]);
    drop(b);
}

#[tokio::test(flavor = "multi_thread")]
async fn field_broker_behaviour_is_a_setting_or_a_declared_condition() {
    // A user name carrying a virtual host.
    let mut o = plain();
    o.login = Some(("site-a:kyubi".into(), "pw".into()));
    let b = broker(o).await;
    let mut s = Session::new();
    s.native
        .open_credentials(BTreeMap::from([
            (
                "username".into(),
                kyubi_credentials::SecretValue::new("kyubi".into(), 16.try_into().unwrap())
                    .unwrap(),
            ),
            (
                "password".into(),
                kyubi_credentials::SecretValue::new("pw".into(), 16.try_into().unwrap()).unwrap(),
            ),
        ]))
        .unwrap();
    let mut set = settings(b.address(), "topic-value.json", &["plant/#"]);
    set.values.insert("virtual_host".into(), "site-a".into());
    s.open(set, vec![channel("plant/a")]).await;
    s.cycle(4).await;
    assert_eq!(s.native.status().connections.get("connected"), Some(&1));
    // A granted QoS below the request is reported; a retained last value is skipped by setting.
    let mut o = plain();
    o.max_qos = QoS::AtMostOnce;
    let b = broker(o).await;
    let mut client_options = rumqttc::MqttOptions::new(
        "kyubi-retain",
        b.address().ip().to_string(),
        b.address().port(),
    );
    client_options.set_keep_alive(Duration::from_secs(5));
    let (client, mut ev) = rumqttc::AsyncClient::new(client_options, 8);
    client
        .publish("plant/a", QoS::AtLeastOnce, true, b"5".to_vec())
        .await
        .unwrap();
    let end = tokio::time::Instant::now() + Duration::from_secs(5);
    while let Ok(Ok(event)) = tokio::time::timeout_at(end, ev.poll()).await {
        if matches!(event, rumqttc::Event::Incoming(rumqttc::Packet::PubAck(_))) {
            break;
        }
    }
    let mut s = Session::new();
    let mut set = settings(b.address(), "topic-value.json", &["plant/#"]);
    set.values.insert("accept_retained".into(), "false".into());
    s.open(set, vec![channel("plant/a")]).await;
    let mut events = Vec::new();
    let end = Instant::now() + Duration::from_secs(5);
    while s.native.status().retained_skipped == 0 && Instant::now() < end {
        events.extend(s.cycle(16).await.0);
    }
    let status = s.native.status();
    assert!(status.qos_downgraded);
    assert_eq!(status.retained_skipped, 1);
    assert!(values(&events).is_empty());
    // A quiet subscription is reported with its filters, never a silent empty stream.
    let b = broker(plain()).await;
    let mut s = Session::new();
    let mut set = settings(b.address(), "topic-value.json", &["quiet/#"]);
    set.values
        .insert("empty_subscription_ms".into(), "300".into());
    s.open(set, vec![channel("quiet/a")]).await;
    let mut events = Vec::new();
    let end = Instant::now() + Duration::from_secs(5);
    while s.native.status().empty_subscription.is_none() && Instant::now() < end {
        events.extend(s.cycle(16).await.0);
    }
    events.extend(s.cycle(16).await.0);
    assert_eq!(
        s.native.status().empty_subscription,
        Some(vec!["quiet/#".to_owned()])
    );
    assert!(events.iter().any(
        |e| matches!(e, WireEvent::Loss { cause } if *cause == kyubi_core::GapCause::Silence.code())
    ));
    // A refused subscription: a failure code, or the connection closed.
    for close in [false, true] {
        let mut o = plain();
        o.refuse = vec!["plant/#".into()];
        o.close_on_refusal = close;
        let b = broker(o).await;
        let mut s = Session::new();
        s.open(
            settings(b.address(), "topic-value.json", &["plant/#"]),
            vec![channel("plant/a")],
        )
        .await;
        let mut finished = None;
        for _ in 0..5 {
            let (_, done, issue) = s.cycle(16).await;
            if done {
                finished = issue;
                break;
            }
        }
        assert_eq!(
            finished,
            Some(kyubi_adapter_contract::adapter_source::SourceFailure::Configuration),
            "close={close}"
        );
        let word = if close {
            "subscription_closed"
        } else {
            "subscription_refused"
        };
        assert_eq!(
            s.native.status().connections.get(word),
            Some(&1),
            "{:?}",
            s.native.status()
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_oversized_packet_is_refused_and_counted_and_reading_goes_on() {
    let b = broker(Options::new(8 << 20, 1024)).await;
    let mut s = Session::new();
    s.open(
        settings(b.address(), "topic-value.json", &["plant/#"]),
        vec![channel("plant/a")],
    )
    .await;
    s.cycle(4).await;
    send(b.address(), &[("plant/a".into(), vec![b'1'; 2 << 20])]).await;
    let end = Instant::now() + Duration::from_secs(10);
    while !s.native.status().refused.contains_key("oversized_packet") && Instant::now() < end {
        s.cycle(16).await;
    }
    assert_eq!(s.native.status().refused.get("oversized_packet"), Some(&1));
    let end = Instant::now() + Duration::from_secs(10);
    while !s
        .native
        .status()
        .connections
        .get("connected")
        .is_some_and(|n| *n >= 2)
        && Instant::now() < end
    {
        s.cycle(16).await;
    }
    send(b.address(), &[("plant/a".into(), b"7".to_vec())]).await;
    assert_eq!(
        values(&collect(&mut s, 1, Duration::from_secs(10)).await),
        [("plant/a".to_owned(), serde_json::json!(7))]
    );
}

#[test]
fn tls_is_required_off_loopback_and_client_ids_are_unique() {
    let p = policy();
    let mut s = DOCUMENTS.declaration().unwrap().initial_draft().unwrap();
    s.values.insert("host".into(), "10.1.2.3".into());
    s.values.insert("port".into(), "1883".into());
    s.values.insert("tls".into(), "false".into());
    assert!(Plan::new(&s, &p, None).is_err(), "plain text off loopback");
    s.values.insert("allow_plain_text".into(), "true".into());
    assert!(
        Plan::new(&s, &p, None).is_err(),
        "allowed only with a reason"
    );
    s.values
        .insert("plain_text_reason".into(), "isolated test network".into());
    assert!(Plan::new(&s, &p, None).is_ok());
    s.values.insert("tls".into(), "true".into());
    assert!(Plan::new(&s, &p, None).is_err(), "TLS needs the broker CA");
    for topics in [r##"["#"]"##, r#"["$SYS/#"]"#, r#"["plant/#"]"#, "[]"] {
        let mut t = settings("127.0.0.1:1883".parse().unwrap(), "sparkplug-b.json", &[]);
        t.values.insert("topics".into(), topics.into());
        assert!(Plan::new(&t, &p, None).is_err(), "{topics}");
    }
    for name in ["../setup.toml", "a/b.json", "missing.json"] {
        assert!(package::language(name, &p).is_err());
    }
    let ok = Plan::new(
        &settings(
            "127.0.0.1:1883".parse().unwrap(),
            "sparkplug-b.json",
            &["spBv1.0/plant/#"],
        ),
        &p,
        None,
    )
    .unwrap();
    let (a, b) = (ok.fresh().client_id, ok.fresh().client_id);
    assert!(a.starts_with("kyubi-test-") && b.starts_with("kyubi-test-") && a != b);
}

#[tokio::test(flavor = "multi_thread")]
async fn browse_offers_source_names_units_and_kind_hints() {
    let b = broker(plain()).await;
    let mut s = Session::new();
    let set = settings(b.address(), "sparkplug-b.json", &["spBv1.0/g/#"]);
    let opened = s
        .call(SourceOperation::Open {
            connection: "c".into(),
            resume: None,
            purpose: SourcePurpose::Browse,
            settings: set,
            channels: vec![],
        })
        .await;
    assert!(matches!(opened, SourceResult::Opened { .. }));
    let addr = b.address();
    let b = Arc::new(b);
    let watched = b.clone();
    let publisher = tokio::spawn(async move {
        subscribed(&watched, "spBv1.0/g/#").await;
        let mut level = sp_metric(Some("level"), Some(1), 10, Some(V::DoubleValue(2.0)));
        level.properties = props(&[
            ("engUnit", P::StringValue("m".into())),
            ("engLow", P::DoubleValue(0.0)),
            ("engHigh", P::DoubleValue(10.0)),
        ]);
        send(
            addr,
            &[
                ("spBv1.0/g/NBIRTH/n".into(), sp(Some(0), vec![])),
                ("spBv1.0/g/DBIRTH/n/tank".into(), sp(Some(1), vec![level])),
                (
                    "spBv1.0/g/DDATA/n/hmi".into(),
                    sp(
                        Some(2),
                        vec![sp_metric(Some("flow"), None, 10, Some(V::DoubleValue(1.0)))],
                    ),
                ),
            ],
        )
        .await;
    });
    let r = s
        .call(SourceOperation::Browse {
            cursor: None,
            limit: 100,
        })
        .await;
    publisher.await.unwrap();
    let SourceResult::Browsed {
        names, complete, ..
    } = r
    else {
        panic!("{r:?}")
    };
    assert!(complete);
    let level = names
        .iter()
        .find(|n| n.channel.address == "g/n/tank/level")
        .unwrap();
    assert_eq!(level.hints.unit.as_deref(), Some("m"));
    assert_eq!(level.hints.range, Some([0.0, 10.0]));
    let flow = names
        .iter()
        .find(|n| n.channel.address == "g/n/hmi/flow")
        .unwrap();
    assert_eq!(
        flow.properties.get("birth").map(String::as_str),
        Some("not_seen")
    );
}

// --- record, replay, shape -------------------------------------------------

fn scratch() -> tempfile::TempDir {
    // Recordings never go inside the repository.
    tempfile::tempdir().unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn record_replay_and_shape_keep_order_counts_and_no_source_text() {
    let source = broker(plain()).await;
    let dir = scratch();
    let file = dir.path().join("plant.jsonl");
    let secret_names = [
        "AcmeWater",
        "PumpHouse7",
        "Secret Tank Level",
        "classified-123",
    ];
    let mut messages = vec![
        (
            "spBv1.0/AcmeWater/NBIRTH/PumpHouse7".to_owned(),
            sp(
                Some(0),
                vec![sp_metric(Some("bdSeq"), None, 8, Some(V::LongValue(0)))],
            ),
        ),
        (
            "spBv1.0/AcmeWater/DBIRTH/PumpHouse7/Panel".to_owned(),
            sp(
                Some(1),
                vec![
                    sp_metric(
                        Some("Secret Tank Level"),
                        Some(1),
                        10,
                        Some(V::DoubleValue(1.0)),
                    ),
                    sp_metric(
                        Some("Mode"),
                        Some(2),
                        12,
                        Some(V::StringValue("classified-123".into())),
                    ),
                ],
            ),
        ),
    ];
    for i in 0..50u64 {
        let seq = if i == 20 { 30 } else { i + 2 };
        messages.push((
            "spBv1.0/AcmeWater/DDATA/PumpHouse7/Panel".to_owned(),
            sp(
                Some(seq % 256),
                vec![sp_metric(None, Some(1), 10, Some(V::DoubleValue(i as f64)))],
            ),
        ));
    }
    let addr = source.address();
    let recorder = tokio::spawn({
        let file = file.clone();
        async move {
            recording::record(
                &endpoint(addr, QoS::AtLeastOnce),
                &["spBv1.0/#".to_owned()],
                &file,
                recording::Bounds {
                    bytes: 1 << 20,
                    duration: Duration::from_secs(3),
                },
            )
            .await
        }
    });
    subscribed(&source, "spBv1.0/#").await;
    send(addr, &messages).await;
    let seal = recorder.await.unwrap().unwrap();
    assert_eq!(seal.messages, messages.len() as u64);
    let rec = recording::read(&file, 1 << 30).unwrap();
    assert_eq!(
        rec.messages
            .iter()
            .map(|m| (m.0.clone(), m.1.clone()))
            .collect::<Vec<_>>(),
        messages
    );
    // Tampering is found.
    let text = std::fs::read_to_string(&file).unwrap();
    let tampered = dir.path().join("tampered.jsonl");
    std::fs::write(&tampered, text.replacen("\"qos\":1", "\"qos\":0", 1)).unwrap();
    assert!(recording::read(&tampered, 1 << 30).is_err());
    // Never inside the repository.
    let inside = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("recording.jsonl");
    assert!(recording::refuse_inside_repo(&inside).is_err());
    // Replay into a fresh loopback broker: the reader sees exactly the recorded count, in order.
    let target = broker(plain()).await;
    let mut s = Session::new();
    s.open(
        settings(
            target.address(),
            "sparkplug-b.json",
            &["spBv1.0/AcmeWater/#"],
        ),
        vec![channel("AcmeWater/PumpHouse7/Panel/Secret Tank Level")],
    )
    .await;
    s.cycle(4).await;
    let sent = recording::publish(
        target.address(),
        "kyubi-replay-test",
        &rec.messages,
        Speed::Times(50.0),
        recording::Pace {
            max_packet_bytes: 8 << 20,
            ..DOCUMENTS.policy().unwrap().pace()
        },
    )
    .await
    .unwrap();
    assert_eq!(sent, rec.seal.messages);
    let events = collect(&mut s, 51, Duration::from_secs(30)).await;
    assert_eq!(
        s.native.status().messages,
        rec.seal.messages,
        "every recorded message read once"
    );
    let series = values(&events)
        .into_iter()
        .map(|(_, v)| v.as_f64().unwrap())
        .collect::<Vec<_>>();
    let mut want = vec![1.0];
    want.extend((0..50).map(f64::from));
    assert_eq!(series, want);
    assert_eq!(
        s.native.status().gaps.get("seq_gap"),
        Some(&2),
        "the recorded jump, and back"
    );
    // Shape: the same counts, none of the source's text.
    let plan = recording::shape(&rec, 42);
    let shaped = serde_json::to_string(&plan).unwrap();
    for secret in secret_names.iter().chain(["Panel", "Mode"].iter()) {
        assert!(!shaped.contains(secret), "{secret} survived");
    }
    let node = &plan.groups[0].nodes[0];
    assert_eq!(
        (
            plan.groups.len(),
            node.births,
            node.devices.len(),
            node.devices[0].data_messages,
            node.devices[0].metrics.len()
        ),
        (1, 1, 1, 50, 2)
    );
    assert_eq!(node.seq_gaps, 2);
    assert_eq!(
        recording::shape(&rec, 42),
        plan,
        "seeded: the same plan twice"
    );
    // The generated plant plays back into a broker and reads cleanly.
    let generated = recording::plant(&plan);
    let mut h = host();
    let mut out = Vec::new();
    for (topic, payload, _) in &generated {
        h.accept(topic, payload, &mut out);
        assert!(!topic.contains("Acme"));
    }
    assert!(refused(&out).is_empty());
    assert_eq!(
        gaps(&out).len() as u64,
        node.seq_gaps,
        "the planned gaps, no others"
    );
    assert!(readings(&out).len() >= 50);
}

/// Development against the live plant (owner 2026-11-18): runs only where the plant's
/// read-only login is given as instance secrets. Subscribes `spBv1.0/#` and nothing
/// else, publishes nothing, uses a fresh `kyubi-dev-` client id, keeps nothing.
#[tokio::test(flavor = "multi_thread")]
async fn live_plant_read_only_when_the_instance_has_its_secrets() {
    let get = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
    let (Some(plant_host), Some(port), Some(user), Some(password)) = (
        get("KYUBI_PLANT_MQTT_HOST"),
        get("KYUBI_PLANT_MQTT_PORT"),
        get("KYUBI_PLANT_MQTT_USER"),
        get("KYUBI_PLANT_MQTT_PASSWORD"),
    ) else {
        eprintln!(
            "SKIPPED live plant: KYUBI_PLANT_MQTT_HOST/PORT/USER/PASSWORD are not set in this environment"
        );
        return;
    };
    let tls = match get("KYUBI_PLANT_MQTT_CA") {
        Some(ca) => Some(
            kyubi_protocol::TlsOptions::from_files(
                std::path::Path::new(&ca),
                None,
                (1 << 20).try_into().unwrap(),
            )
            .unwrap(),
        ),
        None if get("KYUBI_PLANT_MQTT_PLAIN_TEXT_REASON").is_some() => None,
        None => {
            eprintln!(
                "SKIPPED live plant: give KYUBI_PLANT_MQTT_CA, or KYUBI_PLANT_MQTT_PLAIN_TEXT_REASON when a person accepted plain text"
            );
            return;
        }
    };
    let secret = |v: String| {
        let n = v.len().max(1);
        kyubi_credentials::SecretValue::new(v, n.try_into().unwrap()).unwrap()
    };
    let mut e = endpoint("127.0.0.1:1".parse().unwrap(), QoS::AtMostOnce);
    e.host = plant_host;
    e.port = port.parse().unwrap();
    e.tls = tls;
    e.client_id = package::client_id("kyubi-dev-");
    e.login = Some(kyubi_protocol::Credentials::new(
        secret(user),
        secret(password),
    ));
    let mut sub = Subscription::open(&e, &["spBv1.0/#".to_owned()])
        .await
        .expect("live broker subscription");
    let mut reader = host();
    let (mut messages, mut values) = (0, 0);
    let end = tokio::time::Instant::now() + Duration::from_secs(20);
    while let Some(p) = sub.next(end).await.unwrap() {
        messages += 1;
        let mut out = Vec::new();
        reader.accept(&p.topic, &p.payload, &mut out);
        values += readings(&out).len();
        assert!(
            refused(&out).iter().all(|c| *c != "malformed"),
            "a plant message did not decode"
        );
    }
    sub.close(Duration::from_secs(1)).await;
    // Counts only: no names, values or host leave the test.
    eprintln!(
        "LIVE plant: messages={messages} values={values} departures={:?}",
        reader
            .departures()
            .iter()
            .map(|d| d.1)
            .collect::<std::collections::BTreeSet<_>>()
    );
}

#[test]
fn null_quality_and_unknown_quality_stay_unknown() {
    let mut h = host();
    let mut out = Vec::new();
    let mut m = sp_metric(Some("x"), Some(1), 10, None);
    m.properties = props(&[("Quality", P::IntValue(500))]);
    h.accept("spBv1.0/g/NBIRTH/n", &sp(Some(0), vec![m]), &mut out);
    let Out::Reading(p) = &out[0] else { panic!() };
    assert_eq!(
        (p.model.value.get(), p.model.quality),
        ("null", None),
        "null is unknown, never 0"
    );
}

async fn subscribed(b: &Broker, filter: &str) {
    let end = Instant::now() + Duration::from_secs(10);
    while !b
        .stats()
        .values()
        .any(|s| s.filters.iter().any(|f| f == filter))
    {
        assert!(Instant::now() < end, "no subscriber for {filter}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// A recorded Sparkplug stream (EXAMPLE names) read live: data named by metric before any
/// birth is read at once (its own quality; "no birth seen" said beside it); data naming
/// its values only by alias waits raw, said in the status, and is read once the birth arrives.
/// Every sealed reading reads back as a typed value with its unit, quality and source time
/// (`kyubi_adapter_contract::sample_reading`, what outputs and trends read). The sealed
/// payloads are the recording `tests/fixtures/sparkplug_typed.txt`, which the output tests read.
#[tokio::test(flavor = "multi_thread")]
async fn sparkplug_readings_seal_as_typed_values_with_and_without_births() {
    use kyubi_adapter_contract::sample_reading::{self, Value};
    use kyubi_core::ScalarValue;
    let b = broker(plain()).await;
    let mut s = Session::new();
    s.open(
        settings(b.address(), "sparkplug-b.json", &["spBv1.0/EXAMPLE/#"]),
        vec![
            channel("EXAMPLE/Edge1/Line1/Temp"),
            channel("EXAMPLE/Edge1/Line1/Running"),
            channel("EXAMPLE/Edge1/Line1/Count"),
        ],
    )
    .await;
    s.cycle(16).await;
    // Before any birth: Temp by name, Count by alias only.
    send(
        b.address(),
        &[
            (
                "spBv1.0/EXAMPLE/DDATA/Edge1/Line1".into(),
                sp(
                    Some(0),
                    vec![sp_metric(
                        Some("Temp"),
                        None,
                        10,
                        Some(V::DoubleValue(21.5)),
                    )],
                ),
            ),
            (
                "spBv1.0/EXAMPLE/DDATA/Edge1/Line1".into(),
                sp(
                    Some(1),
                    vec![sp_metric(None, Some(3), 4, Some(V::LongValue(41)))],
                ),
            ),
        ],
    )
    .await;
    let mut events = collect(&mut s, 1, Duration::from_secs(10)).await;
    let end = Instant::now() + Duration::from_secs(10);
    while s.native.status().waiting_for_birth.is_empty() && Instant::now() < end {
        events.extend(s.cycle(16).await.0);
    }
    assert_eq!(
        s.native.status().waiting_for_birth,
        BTreeMap::from([("EXAMPLE/Edge1".to_owned(), 1)]),
        "alias-only data waits raw, said plainly"
    );
    // The births: units and aliases; the held message is read.
    let mut temp = sp_metric(Some("Temp"), Some(1), 10, Some(V::DoubleValue(21.75)));
    temp.properties = props(&[("engUnit", P::StringValue("degC".into()))]);
    send(
        b.address(),
        &[
            (
                "spBv1.0/EXAMPLE/NBIRTH/Edge1".into(),
                sp(
                    Some(0),
                    vec![sp_metric(Some("bdSeq"), None, 8, Some(V::LongValue(1)))],
                ),
            ),
            (
                "spBv1.0/EXAMPLE/DBIRTH/Edge1/Line1".into(),
                sp(
                    Some(1),
                    vec![
                        temp,
                        sp_metric(Some("Running"), Some(2), 11, Some(V::BooleanValue(true))),
                        sp_metric(Some("Count"), Some(3), 4, Some(V::LongValue(40))),
                    ],
                ),
            ),
        ],
    )
    .await;
    events.extend(collect(&mut s, 4, Duration::from_secs(10)).await);
    let end = Instant::now() + Duration::from_secs(10);
    while values(&events).len() < 5 && Instant::now() < end {
        events.extend(s.cycle(16).await.0);
    }
    assert!(
        s.native.status().waiting_for_birth.is_empty(),
        "read once born"
    );
    let mut recording = String::new();
    let mut typed = Vec::new();
    for e in &events {
        let WireEvent::Reading { sample, .. } = e else {
            continue;
        };
        let text = std::str::from_utf8(&sample.payload).unwrap();
        recording.push_str(&format!(
            "{}\t{}\t{text}\n",
            sample.channel.address,
            sample.quality.map_or("-".to_owned(), |q| q.to_string())
        ));
        assert!(
            sample.status.is_none() || sample.quality.is_some(),
            "status bits only beside a quality: the host refuses them alone"
        );
        let r = sample_reading::read(&sample.payload).expect("a typed reading");
        assert_eq!(r.key, sample.channel.address, "point = the raw address");
        assert_eq!(r.time_ms, Some(1_700_000_000_000));
        typed.push((
            r.key.clone(),
            r.value.clone(),
            r.unit.clone(),
            r.before_description(),
            sample.quality,
        ));
    }
    let a = |k: &str| format!("EXAMPLE/Edge1/Line1/{k}");
    assert_eq!(
        typed,
        [
            (
                a("Temp"),
                Value::Scalar(ScalarValue::Float64(21.5)),
                None,
                true,
                None
            ),
            (
                a("Temp"),
                Value::Scalar(ScalarValue::Float64(21.75)),
                Some("degC".into()),
                false,
                None
            ),
            (
                a("Running"),
                Value::Scalar(ScalarValue::Boolean(true)),
                None,
                false,
                None
            ),
            (
                a("Count"),
                Value::Scalar(ScalarValue::Signed(40)),
                None,
                false,
                None
            ),
            (
                a("Count"),
                Value::Scalar(ScalarValue::Signed(41)),
                None,
                false,
                None
            ),
        ],
        "{recording}"
    );
    kyubi_clr::proof::golden(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/sparkplug_typed.txt"),
        &recording,
    )
    .unwrap();
    s.call(SourceOperation::Close {}).await;
}

/// Kyubi joins a running edge node: DDATA only, never a birth (EXAMPLE names). Each metric is
/// read by its name with the datatype and time the DDATA itself carries: typed values, the
/// metric's own quality (unknown when it gives none, never lowered), "no birth seen" said
/// beside it. The sealed payloads are `tests/fixtures/sparkplug_ddata_only.txt`, which the
/// webhook test delivers.
#[tokio::test(flavor = "multi_thread")]
async fn ddata_without_any_birth_seals_typed_readings_by_metric_name() {
    use kyubi_adapter_contract::sample_reading::{self, Value};
    use kyubi_core::ScalarValue;
    let b = broker(plain()).await;
    let mut s = Session::new();
    let a = |k: &str| format!("EXAMPLE/Edge2/Mixer/Area1/Tank1/{k}");
    s.open(
        settings(b.address(), "sparkplug-b.json", &["spBv1.0/EXAMPLE/#"]),
        ["Level", "Speed", "Running", "Mode"]
            .iter()
            .map(|k| channel(&a(k)))
            .collect(),
    )
    .await;
    s.cycle(16).await;
    let mut good = sp_metric(Some("Area1/Tank1/Speed"), None, 4, Some(V::LongValue(1450)));
    good.properties = props(&[("Quality", P::IntValue(192))]);
    send(
        b.address(),
        &[
            (
                "spBv1.0/EXAMPLE/DDATA/Edge2/Mixer".into(),
                sp(
                    Some(7),
                    vec![
                        sp_metric(
                            Some("Area1/Tank1/Level"),
                            None,
                            10,
                            Some(V::DoubleValue(3.9568)),
                        ),
                        good,
                    ],
                ),
            ),
            (
                "spBv1.0/EXAMPLE/DDATA/Edge2/Mixer".into(),
                sp(
                    Some(8),
                    vec![
                        sp_metric(
                            Some("Area1/Tank1/Running"),
                            None,
                            11,
                            Some(V::BooleanValue(true)),
                        ),
                        sp_metric(
                            Some("Area1/Tank1/Mode"),
                            None,
                            12,
                            Some(V::StringValue("auto".into())),
                        ),
                    ],
                ),
            ),
        ],
    )
    .await;
    let events = collect(&mut s, 4, Duration::from_secs(10)).await;
    let mut recording = String::new();
    let mut typed = Vec::new();
    for e in &events {
        let WireEvent::Reading { sample, .. } = e else {
            continue;
        };
        let text = std::str::from_utf8(&sample.payload).unwrap();
        recording.push_str(&format!(
            "{}\t{}\t{text}\n",
            sample.channel.address,
            sample.quality.map_or("-".to_owned(), |q| q.to_string())
        ));
        assert!(
            sample.status.is_none() || sample.quality.is_some(),
            "status bits only beside a quality: the host refuses them alone"
        );
        let r = sample_reading::read(&sample.payload).expect("a typed reading");
        assert_eq!(r.key, sample.channel.address);
        assert_eq!(r.time_ms, Some(1_700_000_000_000));
        assert_eq!(sample.source_time_ms, Some(1_700_000_000_000));
        assert!(r.before_description());
        typed.push((r.key.clone(), r.value.clone(), sample.quality));
    }
    assert_eq!(
        typed,
        [
            (
                a("Level"),
                Value::Scalar(ScalarValue::Float64(3.9568)),
                None
            ),
            (
                a("Speed"),
                Value::Scalar(ScalarValue::Signed(1450)),
                Some(1)
            ),
            (
                a("Running"),
                Value::Scalar(ScalarValue::Boolean(true)),
                None
            ),
            (a("Mode"), Value::Text("auto".into()), None),
        ],
        "{recording}"
    );
    kyubi_clr::proof::golden(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/sparkplug_ddata_only.txt"),
        &recording,
    )
    .unwrap();
    s.call(SourceOperation::Close {}).await;
}
