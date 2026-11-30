//! Kyubi's broker over real sockets (audit N02, ADR 0018 first slice): the lease through it,
//! every refusal as a client sees it (code and reason string), hostile and flooding clients
//! that leave the broker serving the others, a restart that gives no lease too early, a
//! third-party broker refused as a witness, and TLS.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::time::{Duration, Instant, UNIX_EPOCH};

use kyubi_broker::settings::{LeaseName, Limits, Settings, Tls, User};
use kyubi_broker::witness::{BrokerLease, Settings as WitnessSettings};
use kyubi_broker::{Broker, codec};
use kyubi_lease_contract::{Answer, Witness, WitnessError};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const LIMITS: Limits = Limits {
    max_packet_bytes: 8 * 1024,
    connections: 16,
    max_topic_bytes: 128,
    max_filters: 4,
    max_properties: 16,
    subscriptions: 8,
    outbox: 32,
    inflight: 8,
    packets_per_second: 50,
    connect_ms: 2_000,
    keep_alive_s: 30,
    longest_lease_ms: 3_000,
    client_id_bytes: 256,
    retained_topics: 64,
    retained_bytes: 65_536,
};

fn user(name: &str) -> User {
    User {
        name: name.into(),
        password: format!("example:{name}-password"),
        publish: vec!["example/out".into()],
        subscribe: vec!["example/in".into()],
        leases: vec!["example-writer".into()],
    }
}

fn settings(dir: &std::path::Path) -> Settings {
    Settings {
        listen: "127.0.0.1:0".into(),
        state_dir: dir.to_owned(),
        tls: None,
        plaintext_fixture: true,
        limits: LIMITS,
        users: vec![user("box-a"), user("box-b")],
        leases: vec![LeaseName {
            name: "example-writer".into(),
        }],
    }
}

fn resolve(reference: &str) -> Result<String, String> {
    reference
        .strip_prefix("example:")
        .map(str::to_owned)
        .ok_or_else(|| format!("no secret for {reference}"))
}

fn witness(broker: &Broker, me: &str, password: &str) -> BrokerLease {
    BrokerLease::new(WitnessSettings {
        host: "127.0.0.1".into(),
        port: broker.address().port(),
        lease: "example-writer".into(),
        user: me.into(),
        password: password.into(),
        ca_pem: None,
        call: Duration::from_secs(3),
        max_packet_bytes: 8 * 1024,
        plaintext_fixture: true,
    })
    .unwrap()
}

const TTL: Duration = Duration::from_millis(1_500);

#[tokio::test(flavor = "multi_thread")]
async fn the_lease_goes_one_tenure_at_a_time_and_a_box_asks_only_for_itself() {
    let dir = tempfile::tempdir().unwrap();
    let broker = Broker::start(settings(dir.path()), &resolve).await.unwrap();
    let a = witness(&broker, "box-a", "box-a-password");
    let b = witness(&broker, "box-b", "box-b-password");
    assert_eq!(a.read().await.unwrap(), None);
    assert!(
        matches!(a.acquire("box-a", TTL, 0).await.unwrap(), Answer::Granted(l) if l.generation == 1)
    );
    assert!(
        matches!(b.acquire("box-b", TTL, 0).await.unwrap(), Answer::Held(l) if l.holder == "box-a")
    );
    assert!(matches!(
        a.renew("box-a", 1, TTL).await.unwrap(),
        Answer::Granted(_)
    ));
    // box-a stops renewing: box-b gets the next tenure once it ran out at the broker.
    tokio::time::sleep(TTL + Duration::from_millis(100)).await;
    assert!(
        matches!(b.acquire("box-b", TTL, 0).await.unwrap(), Answer::Granted(l) if l.generation == 2)
    );
    assert!(
        matches!(a.renew("box-a", 1, TTL).await.unwrap(), Answer::Held(l) if l.holder == "box-b")
    );
    // A lease longer than the broker gives is refused, with why.
    let refused = b
        .renew("box-b", 2, Duration::from_secs(60))
        .await
        .unwrap_err();
    assert!(
        matches!(&refused, WitnessError::Refused(w) if w.contains("outside what this broker gives")),
        "{refused:?}"
    );
    // A wrong password: refused at CONNECT.
    let wrong = witness(&broker, "box-a", "not-the-password");
    assert!(wrong.read().await.is_err());
    broker.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_restarted_broker_gives_no_lease_until_the_longest_could_have_run_out() {
    let dir = tempfile::tempdir().unwrap();
    let broker = Broker::start(settings(dir.path()), &resolve).await.unwrap();
    let a = witness(&broker, "box-a", "box-a-password");
    assert!(
        matches!(a.acquire("box-a", TTL, 0).await.unwrap(), Answer::Granted(l) if l.generation == 1)
    );
    broker.stop().await;
    // The kept generation survives; for longest_lease_ms nothing is given, then 2.
    let broker = Broker::start(settings(dir.path()), &resolve).await.unwrap();
    let started = Instant::now();
    let b = witness(&broker, "box-b", "box-b-password");
    assert!(
        matches!(b.acquire("box-b", TTL, 0).await.unwrap(), Answer::Held(l) if l.generation == 1)
    );
    let granted = loop {
        if let Answer::Granted(l) = b.acquire("box-b", TTL, 0).await.unwrap() {
            break l;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    assert!(started.elapsed() >= Duration::from_millis(LIMITS.longest_lease_ms - 200));
    assert_eq!(granted.generation, 2);
    // A damaged kept generation: the broker does not start (it cannot know what it gave).
    broker.stop().await;
    std::fs::write(
        dir.path().join("leases/example-writer.generation"),
        "damaged",
    )
    .unwrap();
    let refused = Broker::start(settings(dir.path()), &resolve)
        .await
        .err()
        .unwrap();
    assert!(refused.contains("damaged"), "{refused}");
}

/// A raw MQTT 5 client, for what a library client would never send.
struct Raw(tokio::net::TcpStream);

impl Raw {
    async fn to(broker: &Broker) -> Self {
        Self(
            tokio::net::TcpStream::connect(broker.address())
                .await
                .unwrap(),
        )
    }
    async fn send(&mut self, bytes: &[u8]) {
        let _ = self.0.write_all(bytes).await;
    }
    /// The next packet's type byte and body, or `None` when the broker closed.
    async fn next(&mut self) -> Option<(u8, Vec<u8>)> {
        let mut head = [0u8; 1];
        tokio::time::timeout(Duration::from_secs(5), self.0.read_exact(&mut head))
            .await
            .ok()?
            .ok()?;
        let mut len = 0usize;
        for i in 0..4 {
            let mut b = [0u8; 1];
            self.0.read_exact(&mut b).await.ok()?;
            len |= usize::from(b[0] & 0x7F) << (7 * i);
            if b[0] & 0x80 == 0 {
                break;
            }
        }
        let mut body = vec![0u8; len];
        self.0.read_exact(&mut body).await.ok()?;
        Some((head[0], body))
    }
    async fn connect(broker: &Broker, user: &str, password: &str) -> Self {
        let mut raw = Self::to(broker).await;
        raw.send(&connect_bytes(user, password)).await;
        let (kind, body) = raw.next().await.unwrap();
        assert_eq!((kind, body[1]), (0x20, 0), "CONNACK refused: {body:?}");
        raw
    }
}

fn binary(out: &mut Vec<u8>, b: &[u8]) {
    out.extend_from_slice(&u16::try_from(b.len()).unwrap().to_be_bytes());
    out.extend_from_slice(b);
}

fn packet(first: u8, body: &[u8]) -> Vec<u8> {
    let mut out = vec![first];
    let mut len = body.len();
    loop {
        let mut b = (len % 128) as u8;
        len /= 128;
        if len > 0 {
            b |= 0x80;
        }
        out.push(b);
        if len == 0 {
            break;
        }
    }
    out.extend_from_slice(body);
    out
}

fn connect_bytes(user: &str, password: &str) -> Vec<u8> {
    let mut b = Vec::new();
    binary(&mut b, b"MQTT");
    b.extend([5, 0xC2]);
    b.extend_from_slice(&30u16.to_be_bytes());
    b.push(0);
    binary(&mut b, format!("{user}-raw").as_bytes());
    binary(&mut b, user.as_bytes());
    binary(&mut b, password.as_bytes());
    packet(0x10, &b)
}

/// The reason string of an answer's properties, if any (after `skip` bytes).
fn reason_string(body: &[u8], skip: usize) -> String {
    let rest = &body[skip..];
    let Some(&len) = rest.first() else {
        return String::new();
    };
    let props = &rest[1..1 + usize::from(len)];
    if props.first() == Some(&0x1F) {
        let n = usize::from(u16::from_be_bytes([props[1], props[2]]));
        return String::from_utf8_lossy(&props[3..3 + n]).into_owned();
    }
    String::new()
}

#[tokio::test(flavor = "multi_thread")]
async fn what_this_broker_does_not_take_is_refused_with_a_reason_the_client_sees() {
    let dir = tempfile::tempdir().unwrap();
    let broker = Broker::start(settings(dir.path()), &resolve).await.unwrap();
    let mut raw = Raw::connect(&broker, "box-a", "box-a-password").await;
    // A wildcard within its rights is granted (hole 40); shared and unauthorized subscriptions
    // are refused: one SUBACK, a code each, why.
    let mut sub = 3u16.to_be_bytes().to_vec();
    sub.push(0);
    for filter in ["example/in/#", "$share/g/example/in", "example/secret/#"] {
        binary(&mut sub, filter.as_bytes());
        sub.push(1);
    }
    raw.send(&packet(0x82, &sub)).await;
    let (kind, body) = raw.next().await.unwrap();
    assert_eq!(kind, 0x90);
    let codes = &body[body.len() - 3..];
    assert_eq!(
        codes,
        [
            1,
            codec::Reason::SharedSubscriptionsNotSupported.code(),
            codec::Reason::NotAuthorized.code()
        ]
    );
    assert!(!reason_string(&body, 2).is_empty());
    // A retained message to a topic the user may not publish to: PUBACK 0x87, said why.
    let mut publish = Vec::new();
    binary(&mut publish, b"example/elsewhere/value");
    publish.extend_from_slice(&5u16.to_be_bytes());
    publish.push(0);
    publish.extend_from_slice(b"42");
    raw.send(&packet(0x33, &publish)).await;
    let (kind, body) = raw.next().await.unwrap();
    assert_eq!((kind, body[2]), (0x40, codec::Reason::NotAuthorized.code()));
    assert!(reason_string(&body, 3).contains("may not publish to"));
    // QoS 2: DISCONNECT 0x9B, said why, then closed.
    raw.send(&packet(0x34, &publish)).await;
    let (kind, body) = raw.next().await.unwrap();
    assert_eq!(
        (kind, body[0]),
        (0xE0, codec::Reason::QosNotSupported.code())
    );
    assert_eq!(
        reason_string(&body, 1),
        "QoS 2 is not supported by this broker"
    );
    assert!(raw.next().await.is_none());
    // A will at QoS 2: refused at CONNECT, said why.
    let mut raw = Raw::to(&broker).await;
    let mut b = Vec::new();
    binary(&mut b, b"MQTT");
    b.extend([5, 0xD6]);
    b.extend_from_slice(&30u16.to_be_bytes());
    b.push(0);
    binary(&mut b, b"box-a-will");
    b.push(0);
    binary(&mut b, b"example/out/will");
    binary(&mut b, b"gone");
    binary(&mut b, b"box-a");
    binary(&mut b, b"box-a-password");
    raw.send(&packet(0x10, &b)).await;
    let (kind, body) = raw.next().await.unwrap();
    assert_eq!(
        (kind, body[1]),
        (0x20, codec::Reason::QosNotSupported.code())
    );
    assert_eq!(
        reason_string(&body, 2),
        "a will at QoS 2 is not supported by this broker"
    );
    // A protocol level that is neither 3.1.1 nor 5: refused, said so.
    let mut raw = Raw::to(&broker).await;
    let mut old = connect_bytes("box-a", "box-a-password");
    old[8] = 3;
    raw.send(&old).await;
    let (kind, body) = raw.next().await.unwrap();
    assert_eq!(
        (kind, body[1]),
        (0x20, codec::Reason::UnsupportedProtocolVersion.code())
    );
    // A box asking the lease for the other box: disconnected, said why.
    let mut raw = Raw::connect(&broker, "box-a", "box-a-password").await;
    let mut req = Vec::new();
    binary(&mut req, b"$kyubi/lease/example-writer/request");
    req.extend_from_slice(&6u16.to_be_bytes());
    let mut props = vec![0x08];
    binary(&mut props, b"$kyubi/lease/example-writer/answer/box-b");
    req.push(u8::try_from(props.len()).unwrap());
    req.extend(props);
    req.extend_from_slice(br#"{"op":"acquire","holder":"box-b","ttl_ms":1000}"#);
    raw.send(&packet(0x32, &req)).await;
    let (kind, body) = raw.next().await.unwrap();
    assert_eq!((kind, body[0]), (0xE0, codec::Reason::NotAuthorized.code()));
    assert!(reason_string(&body, 1).contains("its own answer topic"));
    broker.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn hostile_and_flooding_clients_go_and_the_broker_serves_the_others() {
    let dir = tempfile::tempdir().unwrap();
    let broker = Broker::start(settings(dir.path()), &resolve).await.unwrap();
    // An oversized declared length: refused before its body is read.
    let mut raw = Raw::to(&broker).await;
    raw.send(&[0x10, 0xFF, 0xFF, 0xFF, 0x7F]).await;
    let (kind, body) = raw.next().await.unwrap();
    assert_eq!(
        (kind, body[1]),
        (0x20, codec::Reason::PacketTooLarge.code())
    );
    // Garbage, a truncated CONNECT then silence, and a connection that never speaks: closed.
    let mut garbage = Raw::to(&broker).await;
    garbage.send(&[0xFF; 64]).await;
    let mut truncated = Raw::to(&broker).await;
    truncated
        .send(&connect_bytes("box-a", "box-a-password")[..9])
        .await;
    let mut silent = Raw::to(&broker).await;
    let started = Instant::now();
    for c in [&mut garbage, &mut truncated, &mut silent] {
        while c.next().await.is_some() {}
    }
    assert!(started.elapsed() < Duration::from_millis(LIMITS.connect_ms + 2_000));
    // A flood of PINGREQ: disconnected for its rate, said so.
    let mut flood = Raw::connect(&broker, "box-b", "box-b-password").await;
    for _ in 0..200 {
        flood.send(&[0xC0, 0]).await;
    }
    let mut said = None;
    while let Some((kind, body)) = flood.next().await {
        if kind == 0xE0 {
            said = Some(body[0]);
        }
    }
    assert_eq!(said, Some(codec::Reason::MessageRateTooHigh.code()));
    // More connections than allowed: the extra ones are closed, the lease still answers.
    let mut held = Vec::new();
    for _ in 0..LIMITS.connections + 4 {
        held.push(
            tokio::net::TcpStream::connect(broker.address())
                .await
                .unwrap(),
        );
    }
    drop(held);
    tokio::time::sleep(Duration::from_millis(200)).await;
    let a = witness(&broker, "box-a", "box-a-password");
    assert!(matches!(
        a.acquire("box-a", TTL, 0).await.unwrap(),
        Answer::Granted(_)
    ));
    broker.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_third_party_broker_is_refused_as_a_witness() {
    // The repository's MQTT test broker speaks MQTT 3.1.1 and keeps no lease.
    let other = native_mqtt_in::broker::Broker::start(
        "127.0.0.1:0".parse().unwrap(),
        native_mqtt_in::broker::Options::new(8 * 1024, 16),
    )
    .await
    .unwrap();
    let w = BrokerLease::new(WitnessSettings {
        host: "127.0.0.1".into(),
        port: other.address().port(),
        lease: "example-writer".into(),
        user: "box-a".into(),
        password: "box-a-password".into(),
        ca_pem: None,
        call: Duration::from_secs(2),
        max_packet_bytes: 8 * 1024,
        plaintext_fixture: true,
    })
    .unwrap();
    assert!(w.acquire("box-a", TTL, 0).await.is_err());
    other.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_lease_over_tls() {
    use kyubi_security::issue::{Identity, KeyUsages, Request};
    let issue = |subject: &str, ca: bool, issuer: Option<&Identity>| {
        Identity::issue(
            &Request {
                subject,
                not_before: UNIX_EPOCH + Duration::from_secs(1_577_836_800),
                not_after: UNIX_EPOCH + Duration::from_secs(1_893_456_000),
                serial: 0,
                ca,
                key_usage: if ca {
                    KeyUsages::KeyCertSign.into()
                } else {
                    KeyUsages::DigitalSignature.into()
                },
                extended: if ca { &[] } else { &["1.3.6.1.5.5.7.3.1"] },
                dns: if ca { &[] } else { &["localhost"] },
                ips: &[],
                uris: &[],
            },
            2048,
            issuer,
        )
        .unwrap()
    };
    let ca = issue("CN=Example CA", true, None);
    let server = issue("CN=localhost", false, Some(&ca));
    let dir = tempfile::tempdir().unwrap();
    let certificate = dir.path().join("broker.pem");
    std::fs::write(&certificate, server.certificate_pem().unwrap()).unwrap();
    let key = server.private_key_pem().unwrap().to_string();
    let mut s = settings(dir.path());
    s.plaintext_fixture = false;
    s.tls = Some(Tls {
        certificate,
        private_key: "example:key".into(),
    });
    let resolve_tls = move |r: &str| {
        if r == "example:key" {
            Ok(key.clone())
        } else {
            resolve(r)
        }
    };
    let broker = Broker::start(s, &resolve_tls).await.unwrap();
    let w = BrokerLease::new(WitnessSettings {
        host: "localhost".into(),
        port: broker.address().port(),
        lease: "example-writer".into(),
        user: "box-a".into(),
        password: "box-a-password".into(),
        ca_pem: Some(ca.certificate_pem().unwrap().into_bytes()),
        call: Duration::from_secs(5),
        max_packet_bytes: 8 * 1024,
        plaintext_fixture: false,
    })
    .unwrap();
    assert!(
        matches!(w.acquire("box-a", TTL, 0).await.unwrap(), Answer::Granted(l) if l.generation == 1)
    );
    // Plain TCP to a TLS broker: no lease.
    let plain = witness(&broker, "box-a", "box-a-password");
    assert!(plain.read().await.is_err());
    broker.stop().await;
    // No TLS outside a fixture: the broker does not start.
    let mut s = settings(dir.path());
    s.plaintext_fixture = false;
    assert!(Broker::start(s, &resolve).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn sixteen_boxes_racing_through_the_broker_get_one_tenure() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = settings(dir.path());
    s.users = (0..16).map(|i| user(&format!("box-{i}"))).collect();
    s.limits.connections = 64;
    let broker = Broker::start(s, &resolve).await.unwrap();
    for round in 0..3 {
        let witnesses: Vec<_> = (0..16)
            .map(|i| witness(&broker, &format!("box-{i}"), &format!("box-{i}-password")))
            .collect();
        let mut tasks = tokio::task::JoinSet::new();
        for (i, w) in witnesses.into_iter().enumerate() {
            tasks.spawn(async move { w.acquire(&format!("box-{i}"), TTL, 0).await.unwrap() });
        }
        let mut granted = Vec::new();
        while let Some(answer) = tasks.join_next().await {
            if let Answer::Granted(l) = answer.unwrap() {
                granted.push(l);
            }
        }
        assert_eq!(granted.len(), 1, "round {round}: {granted:?}");
        assert_eq!(granted[0].generation, round + 1);
        tokio::time::sleep(TTL + Duration::from_millis(100)).await;
    }
    broker.stop().await;
}
