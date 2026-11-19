//! Our own Sparkplug output read back by the source through a local broker: the
//! output's pinned payload bytes (`kyubi-mqtt/tests/fixtures/sparkplug`, checked
//! byte for byte by the output's own tests) give the same channels, values, units,
//! names and quality.
#![allow(clippy::unwrap_used)]
use native_mqtt_in::{
    broker::{Broker, Options},
    language::{Out, Point, STATUS_HISTORICAL},
    package,
    recording::{self, Speed},
    session::{Endpoint, Subscription},
};
use std::time::Duration;

/// The output's pinned messages, in order: each file holds `topic hex` lines.
fn pinned(names: &[&str]) -> Vec<(String, Vec<u8>)> {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../kyubi-mqtt/tests/fixtures/sparkplug");
    names
        .iter()
        .flat_map(|name| {
            std::fs::read_to_string(folder.join(format!("{name}.hex")))
                .unwrap()
                .lines()
                .map(|line| {
                    let (topic, hex) = line.trim().split_once(' ').unwrap();
                    let bytes = (0..hex.len())
                        .step_by(2)
                        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
                        .collect();
                    (topic.to_owned(), bytes)
                })
                .collect::<Vec<_>>()
        })
        .collect()
}

async fn through_broker(messages: &[(String, Vec<u8>)]) -> Vec<Point> {
    let policy = package::DOCUMENTS.policy().unwrap();
    let broker = Broker::start("127.0.0.1:0".parse().unwrap(), Options::new(4 << 20, 4096))
        .await
        .unwrap();
    let endpoint = Endpoint {
        host: "127.0.0.1".into(),
        port: broker.address().port(),
        tls: None,
        client_id: package::client_id("kyubi-test-"),
        keep_alive: Duration::from_secs(30),
        login: None,
        max_packet_bytes: policy.max_packet_bytes.get(),
        connect_timeout: Duration::from_secs(5),
        qos: rumqttc::QoS::AtLeastOnce,
        clean_session: true,
        inflight: policy.inflight.get(),
    };
    let mut subscription = Subscription::open(&endpoint, &["spBv1.0/#".to_owned()])
        .await
        .unwrap();
    let timed: Vec<_> = messages
        .iter()
        .map(|(t, b)| (t.clone(), b.clone(), 0))
        .collect();
    recording::publish(
        broker.address(),
        "kyubi-output",
        &timed,
        Speed::Max,
        &recording::Publishing {
            max_packet_bytes: 4 << 20,
            ..recording::Publishing::from(&policy)
        },
    )
    .await
    .unwrap();
    let mut reader = package::language("sparkplug-b.json", &policy)
        .unwrap()
        .reader();
    let mut out = Vec::new();
    for _ in messages {
        let p = subscription
            .next(tokio::time::Instant::now() + Duration::from_secs(5))
            .await
            .unwrap()
            .unwrap(); // every published message arrives
        reader.accept(&p.topic, &p.payload, &mut out);
    }
    assert!(
        !out.iter()
            .any(|o| matches!(o, Out::Refused(_) | Out::Gap { .. })),
        "{out:?}"
    );
    out.into_iter()
        .filter_map(|o| match o {
            Out::Reading(p) => Some(*p),
            _ => None,
        })
        .collect()
}

/// Our flat output, read back: the same channels, values, units, names and quality.
#[tokio::test(flavor = "multi_thread")]
async fn our_flat_output_reads_back_as_the_same_channels_values_and_units() {
    let sent = pinned(&[
        "nbirth",
        "dbirth_p101",
        "dbirth_tk201",
        "ddata_value",
        "ddata_signed",
        "ddata_gap",
        "ddata_backfill",
    ]);
    let points = through_broker(&sent).await;
    let series = |suffix: &str| {
        points
            .iter()
            .filter(|p| p.model.key.ends_with(suffix))
            .map(|p| {
                (
                    p.model.value.get().to_owned(),
                    p.model.quality,
                    p.model.unit.clone(),
                    p.status,
                )
            })
            .collect::<Vec<_>>()
    };
    let device = "gis/edge01/gis-pbg-salts-u200-tk-201";
    assert!(
        points
            .iter()
            .any(|p| p.model.key == format!("{device}/level"))
    );
    let level = series("tk-201/level");
    // Birth (no record yet: bad, unknown), value and backfill (no source quality: the
    // output says uncertain), gap (bad, unknown); the backfill is historical.
    assert_eq!(
        level
            .iter()
            .map(|l| (l.0.as_str(), l.1, l.3))
            .collect::<Vec<_>>(),
        [
            ("null", Some(3), 0),
            ("2.5", Some(2), 0),
            ("null", Some(3), 0),
            ("1.25", Some(2), STATUS_HISTORICAL),
        ]
    );
    assert!(level.iter().all(|l| l.2.as_deref() == Some("m")));
    let temp = series("tk-201/temp");
    assert_eq!(
        temp.last().map(|t| (t.0.as_str(), t.2.as_deref())),
        Some(("-3", Some("degC")))
    );
    assert!(!series("p-101/run").is_empty());
    let names = points
        .iter()
        .find(|p| p.model.key.ends_with("tk-201/temp"))
        .and_then(|p| p.names.clone())
        .unwrap();
    assert_eq!(
        (names.name.as_str(), names.datatype.as_deref()),
        ("temp", Some("Int16"))
    );
}

/// Our templated output, read back by the source through a local broker.
#[tokio::test(flavor = "multi_thread")]
async fn our_template_output_reads_back_per_member_with_kind_and_unit() {
    let sent = pinned(&["templates"]);
    let points = through_broker(&sent).await;
    let level = points
        .iter()
        .filter(|p| p.model.key == "gis/edge01/gis-tk-1/tank/level")
        .collect::<Vec<_>>();
    assert_eq!(
        level
            .iter()
            .map(|p| p.model.value.get())
            .collect::<Vec<_>>(),
        ["null", "2.5"],
        "birth (no value yet, unknown), then the data value: {:?}",
        points.iter().map(|p| &p.model.key).collect::<Vec<_>>()
    );
    let names = level[1].names.clone().unwrap();
    assert_eq!(names.kind.as_deref(), Some("tank"));
    assert_eq!(level[1].model.unit.as_deref(), Some("m"));
    assert_eq!(
        level[1].model.quality,
        Some(2),
        "no source quality: the output says uncertain"
    );
    // Every member of every instance is a channel.
    for thing in [
        "gis-tk-1/tank/level",
        "gis-tk-1/tank/temp",
        "gis-tk-2/tank/level",
        "gis-p-1/pump/run",
        "gis-x-1/flow",
    ] {
        assert!(
            points
                .iter()
                .any(|p| p.model.key == format!("gis/edge01/{thing}")),
            "{thing}"
        );
    }
}
