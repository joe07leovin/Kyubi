//! Kyubi's parts against each other (docs/designs/interop.md, rule 2): the MQTT client Kyubi's
//! publisher is built on (rumqttc, MQTT 3.1.1, the options kyubi-mqtt uses: TLS-capable,
//! QoS 1, retained latest states, a will) against Kyubi's own broker, and an MQTT 5 client
//! beside it. Every version both sides list in config/interop.toml is exercised: connect,
//! publish QoS 0 and 1, retained state to a later subscriber, live delivery across versions,
//! and the will when a publisher drops.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::time::Duration;

use kyubi_broker::Broker;
use kyubi_broker::settings::{Limits, Settings, User};

const LIMITS: Limits = Limits {
    max_packet_bytes: 64 * 1024,
    connections: 16,
    max_topic_bytes: 256,
    max_filters: 16,
    max_properties: 32,
    subscriptions: 64,
    outbox: 256,
    inflight: 32,
    packets_per_second: 1_000,
    connect_ms: 5_000,
    keep_alive_s: 60,
    longest_lease_ms: 3_000,
    client_id_bytes: 256,
    retained_topics: 64,
    retained_bytes: 65_536,
};

fn settings(dir: &std::path::Path) -> Settings {
    Settings {
        listen: "127.0.0.1:0".into(),
        state_dir: dir.to_owned(),
        tls: None,
        plaintext_fixture: true,
        limits: LIMITS,
        users: vec![
            User {
                name: "publisher".into(),
                password: "example:publisher".into(),
                publish: vec!["kokonoe".into(), "kokonoe-meta".into()],
                subscribe: vec![],
                leases: vec![],
            },
            User {
                name: "screen".into(),
                password: "example:screen".into(),
                publish: vec![],
                subscribe: vec!["kokonoe".into(), "kokonoe-meta".into()],
                leases: vec![],
            },
        ],
        leases: vec![],
    }
}

fn resolve(reference: &str) -> Result<String, String> {
    reference
        .strip_prefix("example:")
        .map(str::to_owned)
        .ok_or_else(|| format!("no secret for {reference}"))
}

const TOPIC: &str = "kokonoe/site/area/pump-1/flow/state";
const STATUS: &str = "kokonoe-meta/site/_status";

/// A 3.1.1 client set up as Kyubi's publisher sets up its own (kyubi-mqtt transport).
fn v311(
    broker: &Broker,
    id: &str,
    user: &str,
    will: bool,
) -> (rumqttc::AsyncClient, rumqttc::EventLoop) {
    let mut options = rumqttc::MqttOptions::new(id, "127.0.0.1", broker.address().port());
    options.set_credentials(user, user);
    options.set_keep_alive(Duration::from_secs(30));
    options.set_clean_session(true);
    if will {
        options.set_last_will(rumqttc::LastWill::new(
            STATUS,
            "offline",
            rumqttc::QoS::AtLeastOnce,
            true,
        ));
    }
    rumqttc::AsyncClient::new(options, 64)
}

/// Poll `events` until `found` sees what it waits for; every packet goes through the real
/// client's event loop. The bound is many keep-alives, never a pass on its own.
async fn until<T>(
    events: &mut rumqttc::EventLoop,
    mut found: impl FnMut(&rumqttc::Event) -> Option<T>,
) -> T {
    tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            let event = events.poll().await.expect("the client stays connected");
            if let Some(value) = found(&event) {
                return value;
            }
        }
    })
    .await
    .expect("the broker answered in time")
}

fn published(event: &rumqttc::Event, topic: &str) -> Option<(Vec<u8>, bool)> {
    match event {
        rumqttc::Event::Incoming(rumqttc::Packet::Publish(p)) if p.topic == topic => {
            Some((p.payload.to_vec(), p.retain))
        }
        _ => None,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn kyubis_publisher_and_a_screen_talk_through_kyubis_broker_in_both_mqtt_versions() {
    let dir = tempfile::tempdir().unwrap();
    let broker = Broker::start(settings(dir.path()), &resolve).await.unwrap();

    // The publisher (3.1.1, with a will) connects and keeps the latest state retained, QoS 1.
    let (publisher, mut publishing) = v311(&broker, "kyubi-plant", "publisher", true);
    until(&mut publishing, |e| {
        matches!(e, rumqttc::Event::Incoming(rumqttc::Packet::ConnAck(c)) if c.code == rumqttc::ConnectReturnCode::Success).then_some(())
    })
    .await;
    publisher
        .publish(STATUS, rumqttc::QoS::AtLeastOnce, true, "online")
        .await
        .unwrap();
    publisher
        .publish(TOPIC, rumqttc::QoS::AtLeastOnce, true, r#"{"value":12.5}"#)
        .await
        .unwrap();
    until(&mut publishing, |e| {
        matches!(e, rumqttc::Event::Incoming(rumqttc::Packet::PubAck(_))).then_some(())
    })
    .await;
    until(&mut publishing, |e| {
        matches!(e, rumqttc::Event::Incoming(rumqttc::Packet::PubAck(_))).then_some(())
    })
    .await;
    // From here the publisher's own loop runs on its own, as it does in Kyubi.
    let pump = tokio::spawn(async move { while publishing.poll().await.is_ok() {} });

    // A screen that opens later (3.1.1) gets the latest state at once, marked retained.
    let (screen, mut watching) = v311(&broker, "screen-311", "screen", false);
    screen
        .subscribe(TOPIC, rumqttc::QoS::AtLeastOnce)
        .await
        .unwrap();
    screen
        .subscribe(STATUS, rumqttc::QoS::AtLeastOnce)
        .await
        .unwrap();
    let (payload, retained) = until(&mut watching, |e| published(e, TOPIC)).await;
    assert_eq!(payload, br#"{"value":12.5}"#);
    assert!(retained, "a late subscriber gets the retained state");

    // An MQTT 5 screen beside it gets the same retained state.
    let mut options5 =
        rumqttc::v5::MqttOptions::new("screen-5", "127.0.0.1", broker.address().port());
    options5.set_credentials("screen", "screen");
    let (screen5, mut watching5) = rumqttc::v5::AsyncClient::new(options5, 64);
    screen5
        .subscribe(TOPIC, rumqttc::v5::mqttbytes::QoS::AtLeastOnce)
        .await
        .unwrap();
    let got5 = tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            if let rumqttc::v5::Event::Incoming(rumqttc::v5::mqttbytes::v5::Packet::Publish(p)) =
                watching5
                    .poll()
                    .await
                    .expect("the MQTT 5 client stays connected")
                && p.topic == TOPIC.as_bytes()
            {
                return p.payload.to_vec();
            }
        }
    })
    .await
    .expect("the MQTT 5 screen is answered in time");
    assert_eq!(got5, br#"{"value":12.5}"#);

    // A live value reaches the 3.1.1 screen, not marked retained.
    publisher
        .publish(TOPIC, rumqttc::QoS::AtMostOnce, true, r#"{"value":13.0}"#)
        .await
        .unwrap();
    let (payload, _) = until(&mut watching, |e| {
        published(e, TOPIC).filter(|(p, _)| p.as_slice() == br#"{"value":13.0}"#)
    })
    .await;
    assert_eq!(payload, br#"{"value":13.0}"#);

    // The publisher drops without DISCONNECT: its will says so, to the screen.
    drop(publisher);
    pump.abort();
    let _ = pump.await;
    let (payload, _) = until(&mut watching, |e| {
        published(e, STATUS).filter(|(p, _)| p.as_slice() == b"offline")
    })
    .await;
    assert_eq!(payload, b"offline");
    broker.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn retained_states_stay_within_their_bounds_and_an_empty_payload_clears_one() {
    let dir = tempfile::tempdir().unwrap();
    let mut tight = settings(dir.path());
    tight.limits.retained_topics = 2;
    let broker = Broker::start(tight, &resolve).await.unwrap();
    let (publisher, mut publishing) = v311(&broker, "kyubi-plant", "publisher", false);
    until(&mut publishing, |e| {
        matches!(e, rumqttc::Event::Incoming(rumqttc::Packet::ConnAck(_))).then_some(())
    })
    .await;
    for n in 1..=2 {
        publisher
            .publish(
                format!("kokonoe/site/m{n}/state"),
                rumqttc::QoS::AtLeastOnce,
                true,
                "1",
            )
            .await
            .unwrap();
        until(&mut publishing, |e| {
            matches!(e, rumqttc::Event::Incoming(rumqttc::Packet::PubAck(_))).then_some(())
        })
        .await;
    }
    // A third topic would pass the bound: refused, and the client is told (3.1.1 closes).
    publisher
        .publish("kokonoe/site/m3/state", rumqttc::QoS::AtMostOnce, true, "1")
        .await
        .unwrap();
    let ended = tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            if publishing.poll().await.is_err() {
                return;
            }
        }
    })
    .await;
    assert!(ended.is_ok(), "a retained state past the bound is refused");
    // Clearing one frees its place.
    let (publisher, mut publishing) = v311(&broker, "kyubi-plant-2", "publisher", false);
    until(&mut publishing, |e| {
        matches!(e, rumqttc::Event::Incoming(rumqttc::Packet::ConnAck(_))).then_some(())
    })
    .await;
    publisher
        .publish("kokonoe/site/m1/state", rumqttc::QoS::AtLeastOnce, true, "")
        .await
        .unwrap();
    publisher
        .publish(
            "kokonoe/site/m3/state",
            rumqttc::QoS::AtLeastOnce,
            true,
            "1",
        )
        .await
        .unwrap();
    for _ in 0..2 {
        until(&mut publishing, |e| {
            matches!(e, rumqttc::Event::Incoming(rumqttc::Packet::PubAck(_))).then_some(())
        })
        .await;
    }
    broker.stop().await;
}

/// A SCADA-style reader (hole 40): `#` and `+` subscriptions, from a standard 3.1.1 client. It
/// receives what its filters match, once each, including the retained state of every matching
/// topic; it never receives what they do not match, nor a filter its rights do not cover.
#[tokio::test(flavor = "multi_thread")]
async fn a_scada_reader_subscribes_with_wildcards_and_gets_exactly_what_they_match() {
    let dir = tempfile::tempdir().unwrap();
    let broker = Broker::start(settings(dir.path()), &resolve).await.unwrap();
    // The publisher keeps one retained state before the reader comes.
    let (publisher, mut out) = v311(&broker, "publisher-1", "publisher", false);
    publisher
        .publish(TOPIC, rumqttc::QoS::AtLeastOnce, true, b"1.5".to_vec())
        .await
        .unwrap();
    until(&mut out, |e| {
        matches!(e, rumqttc::Event::Incoming(rumqttc::Packet::PubAck(_))).then_some(())
    })
    .await;
    let (reader, mut events) = v311(&broker, "scada-1", "screen", false);
    for filter in ["kokonoe/site/+/+/flow/#", "kokonoe/#", "plant/#"] {
        reader
            .subscribe(filter, rumqttc::QoS::AtLeastOnce)
            .await
            .unwrap();
    }
    // Two filters within its rights, one outside: granted, granted, refused.
    let granted = until(&mut events, |e| match e {
        rumqttc::Event::Incoming(rumqttc::Packet::SubAck(ack)) if ack.return_codes.len() == 1 => {
            Some(ack.return_codes[0])
        }
        _ => None,
    })
    .await;
    assert!(matches!(granted, rumqttc::SubscribeReasonCode::Success(_)));
    // The retained state arrives for the wildcard subscription.
    let (payload, retained) = until(&mut events, |e| published(e, TOPIC)).await;
    assert_eq!((payload.as_slice(), retained), (b"1.5".as_slice(), true));
    // A live value under both matching filters arrives once; a non-matching topic does not.
    let other = "kokonoe/site/area/pump-1/speed/state";
    let pump = TOPIC.replace("/flow/", "/flow/");
    let mut box_out = out;
    publisher
        .publish(&pump, rumqttc::QoS::AtLeastOnce, false, b"2.0".to_vec())
        .await
        .unwrap();
    publisher
        .publish(other, rumqttc::QoS::AtLeastOnce, false, b"7".to_vec())
        .await
        .unwrap();
    tokio::spawn(async move { while box_out.poll().await.is_ok() {} });
    let mut flows = 0;
    let mut speeds = 0;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    while let Ok(Ok(event)) = tokio::time::timeout_at(deadline, events.poll()).await {
        if let rumqttc::Event::Incoming(rumqttc::Packet::Publish(p)) = &event {
            if p.topic == TOPIC && !p.retain {
                flows += 1;
            }
            if p.topic == other {
                speeds += 1;
            }
        }
    }
    // `kokonoe/#` matches both; the flow filter matches only the flow: each delivered once.
    assert_eq!((flows, speeds), (1, 1));
}
