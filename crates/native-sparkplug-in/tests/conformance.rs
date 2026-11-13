//! The unchanged shared source suite against the loopback broker and fixture
//! edge node, plus the Sparkplug state rules on the decoder itself.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use kyubi_core::{
    GapCause, QualityClass,
    adapter_capabilities::SourceDefinition,
    adapter_source::{WireChannel, WireEvent},
    installed_sources::{InstalledConnection, SourcePolicy},
};
use kyubi_source_process::conformance;
use native_sparkplug_in::{ProtoMetric, ProtoPayload, encode_payload, metric::Value};
use std::{collections::VecDeque, process::Stdio};
use tokio::io::{AsyncBufReadExt, BufReader};

async fn simulator() -> (tokio::process::Child, String) {
    let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_native-sparkplug-in"))
        .args(["--simulate", "127.0.0.1:0"])
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let ready = lines.next_line().await.unwrap().unwrap();
    (child, ready.strip_prefix("READY ").unwrap().to_owned())
}

fn channels() -> Vec<WireChannel> {
    native_sparkplug_in::FIXTURE_CHANNELS
        .iter()
        .map(|(address, encoding)| native_sparkplug_in::channel(address, encoding).unwrap())
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn sparkplug_in_passes_unchanged_shared_suite() {
    let directory = tempfile::tempdir().unwrap();
    let installation = conformance::install_native(
        directory.path(),
        std::path::Path::new(env!("CARGO_BIN_EXE_native-sparkplug-in")),
        native_sparkplug_in::manifest,
    )
    .unwrap();
    let policy = kyubi_config::bootstrap_policy().unwrap();
    let (_simulator, endpoint) = simulator().await;
    let (host, port) = endpoint.rsplit_once(':').unwrap();
    let mut settings = installation.package.manifest.setup.initial_draft().unwrap();
    for (key, value) in [
        ("host", host),
        ("port", port),
        ("client_id", "conformance"),
        ("group", native_sparkplug_in::FIXTURE_GROUP),
    ] {
        settings.values.insert(key.into(), value.into());
    }
    let mut source_policy: SourcePolicy =
        toml::from_str(kyubi_config::installed_sources::DEFAULTS).unwrap();
    source_policy.interval_ms = std::num::NonZeroU64::new(50).unwrap();
    let definition = SourceDefinition {
        connection: InstalledConnection {
            id: "sparkplug-in".into(),
            adapter: installation.package.manifest.id.clone(),
            version: installation.package.manifest.version.clone(),
            digest: installation.package.digest.clone(),
            runtime: None,
            resource: kyubi_core::adapter::ResourceKind::Signals,
            enabled: true,
            settings,
            channels: channels(),
            policy: source_policy,
        },
        runtime_profile: None,
        security: policy.security,
    };
    let mut cases = conformance::case_document();
    cases["cases"] = serde_json::json!([{"state":installation.state,"edge":"sparkplug-in-fixture","definition":definition,"history":null}]);
    conformance::qualify_cases(&serde_json::to_vec(&cases).unwrap()).await;
}

fn metric(
    name: Option<&str>,
    alias: u64,
    datatype: Option<u32>,
    value: Option<Value>,
) -> ProtoMetric {
    ProtoMetric {
        name: name.map(Into::into),
        alias: Some(alias),
        timestamp: None,
        datatype,
        is_historical: None,
        is_transient: None,
        is_null: None,
        properties: None,
        value,
    }
}

fn publish(topic: &str, seq: Option<u64>, metrics: Vec<ProtoMetric>) -> rumqttc::Publish {
    rumqttc::Publish::new(
        topic,
        rumqttc::QoS::AtMostOnce,
        encode_payload(&ProtoPayload {
            timestamp: Some(1_000),
            metrics,
            seq,
            uuid: None,
            body: None,
        }),
    )
}

fn birth(seq: u64, bd_seq: u64) -> rumqttc::Publish {
    publish(
        "spBv1.0/plant/NBIRTH/edge1",
        Some(seq),
        vec![
            metric(Some("bdSeq"), 0, Some(8), Some(Value::LongValue(bd_seq))),
            metric(Some("Counter"), 1, Some(8), Some(Value::LongValue(7))),
            metric(
                Some("Temperature"),
                2,
                Some(10),
                Some(Value::DoubleValue(1.5)),
            ),
        ],
    )
}

fn data(seq: u64, metrics: Vec<ProtoMetric>) -> rumqttc::Publish {
    publish("spBv1.0/plant/NDATA/edge1", Some(seq), metrics)
}

fn run(messages: Vec<rumqttc::Publish>) -> Vec<WireEvent> {
    let mut decoder = native_sparkplug_in::decoder_for(&channels()).unwrap();
    let mut out = VecDeque::new();
    for message in messages {
        decoder.accept(message, &mut out);
    }
    out.into_iter().collect()
}

fn gaps(events: &[WireEvent], cause: GapCause) -> usize {
    events
        .iter()
        .filter(|e| matches!(e, WireEvent::Gap { cause: c, .. } if *c == cause.code()))
        .count()
}

#[test]
fn births_name_aliases_and_data_by_alias_are_readings() {
    let events = run(vec![
        birth(0, 3),
        data(1, vec![metric(None, 1, None, Some(Value::LongValue(8)))]),
    ]);
    let readings: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            WireEvent::Reading { selected, sample } => Some((selected, sample)),
            _ => None,
        })
        .collect();
    assert_eq!(readings.len(), 3, "{events:?}");
    let (selected, sample) = readings[2];
    assert_eq!(selected.address, "plant/edge1//Counter");
    assert_eq!(sample.payload, 8_u64.to_be_bytes());
    assert_eq!(sample.source_time_ms, Some(1_000));
    assert_eq!(sample.quality, Some(QualityClass::Good.code()));
}

#[test]
fn a_broken_sequence_is_loss_for_that_node_only() {
    let events = run(vec![
        birth(0, 3),
        data(1, vec![metric(None, 1, None, Some(Value::LongValue(8)))]),
        data(5, vec![metric(None, 1, None, Some(Value::LongValue(9)))]),
    ]);
    // Two node metrics are selected; the device metric belongs to dev1, also under edge1.
    assert_eq!(gaps(&events, GapCause::Overflow), 3, "{events:?}");
    assert!(
        matches!(events.last(), Some(WireEvent::Reading { sample, .. }) if sample.payload == 9_u64.to_be_bytes()),
        "the value after the gap is still kept"
    );
}

#[test]
fn data_before_any_birth_cannot_be_named_and_is_loss() {
    let events = run(vec![data(
        4,
        vec![metric(None, 1, None, Some(Value::LongValue(8)))],
    )]);
    assert_eq!(gaps(&events, GapCause::Overflow), 3, "{events:?}");
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, WireEvent::Reading { .. }))
    );
}

#[test]
fn deaths_are_loss_and_stale_deaths_are_ignored() {
    let death = |bd_seq| {
        publish(
            "spBv1.0/plant/NDEATH/edge1",
            None,
            vec![metric(
                Some("bdSeq"),
                0,
                Some(8),
                Some(Value::LongValue(bd_seq)),
            )],
        )
    };
    let current = run(vec![birth(0, 3), death(3)]);
    assert!(
        matches!(current.last(), Some(WireEvent::Loss { cause }) if *cause == GapCause::Disconnected.code())
    );
    let stale = run(vec![birth(0, 3), death(2)]);
    assert!(!stale.iter().any(|e| matches!(e, WireEvent::Loss { .. })));
}

#[test]
fn unsupported_types_are_reported_and_nulls_are_kept() {
    let mut null = metric(None, 2, None, None);
    null.is_null = Some(true);
    let events = run(vec![
        birth(0, 3),
        // A data set has no single value here: reported, not dropped silently.
        data(1, vec![metric(None, 1, None, None)]),
        data(2, vec![null]),
    ]);
    assert_eq!(gaps(&events, GapCause::EncodeFailure), 1, "{events:?}");
    let Some(WireEvent::Reading { sample, .. }) = events.last() else {
        panic!("null reading expected: {events:?}");
    };
    assert!(sample.payload.is_empty());
    assert_eq!(sample.channel.encoding, "bytes");
    assert_eq!(sample.quality, Some(QualityClass::Bad.code()));
}

#[test]
fn signed_and_mismatched_values_keep_their_real_type() {
    let selected = vec![native_sparkplug_in::channel("plant/edge1//Small", "i8").unwrap()];
    let mut decoder = native_sparkplug_in::decoder_for(&selected).unwrap();
    let mut out = VecDeque::new();
    decoder.accept(
        publish(
            "spBv1.0/plant/NBIRTH/edge1",
            Some(0),
            vec![metric(
                Some("Small"),
                1,
                Some(1),
                Some(Value::IntValue(0xFFFF_FFFF)),
            )],
        ),
        &mut out,
    );
    // The edge node now reports a double for the same metric: kept as f64be.
    decoder.accept(
        publish(
            "spBv1.0/plant/NDATA/edge1",
            Some(1),
            vec![metric(
                Some("Small"),
                1,
                Some(10),
                Some(Value::DoubleValue(2.5)),
            )],
        ),
        &mut out,
    );
    let samples: Vec<_> = out
        .iter()
        .filter_map(|e| match e {
            WireEvent::Reading { sample, .. } => Some(sample),
            _ => None,
        })
        .collect();
    assert_eq!(samples[0].payload, (-1_i8).to_be_bytes());
    assert_eq!(samples[0].channel.encoding, "i8");
    assert_eq!(samples[1].channel.encoding, "f64be");
    assert_eq!(samples[1].payload, 2.5_f64.to_be_bytes());
}
