//! Package-level behaviour against the loopback broker: acknowledgement only on
//! the next read, redelivery after a reconnect flagged and never acknowledged
//! with an old tag, exact bytes with the message time, encoding fallback,
//! broker cancel, refusals and login, and shovelled messages: extra and unknown
//! headers, and a repeat delivered as a new message.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use kyubi_core::{
    GapCause,
    adapter_source::{SourceFailure, SourceOperation, SourcePurpose, SourceResult, WireEvent},
    connection_setup::SetupDraft,
    credentials::{CredentialValues, SecretValue},
    operations::LinkState,
};
use kyubi_source_process::server::{Backend, RequestContext};
use native_rabbitmq_in::{
    Native, REDELIVERED, channel,
    simulator::{Message, Simulator, Stats},
};
use std::{num::NonZeroUsize, time::Duration};
use tokio::net::TcpListener;

fn ctx() -> RequestContext {
    RequestContext {
        request_id: 1,
        reply_bytes: NonZeroUsize::new(262_144).unwrap(),
    }
}
fn draft(endpoint: &str, authentication: &str) -> SetupDraft {
    payload_draft(endpoint, authentication, "value")
}
fn payload_draft(endpoint: &str, authentication: &str, payload: &str) -> SetupDraft {
    let mut values: std::collections::BTreeMap<String, String> = [
        ("endpoint".to_owned(), endpoint.to_owned()),
        ("virtual_host".to_owned(), "/".to_owned()),
        ("authentication".to_owned(), authentication.to_owned()),
        ("username".to_owned(), String::new()),
        ("password".to_owned(), String::new()),
        ("payload".to_owned(), payload.to_owned()),
    ]
    .into();
    if authentication == "password" {
        values.insert("username".into(), "env:KYUBI_TEST_RABBITMQ_USER".into());
        values.insert("password".into(), "env:KYUBI_TEST_RABBITMQ_PASSWORD".into());
    }
    SetupDraft {
        adapter: "native-rabbitmq-in".into(),
        values,
    }
}
async fn broker(
    queues: &[&str],
    version: &str,
) -> (
    Simulator,
    String,
    tokio::task::JoinHandle<Result<(), String>>,
) {
    let queues: Vec<String> = queues.iter().map(|q| (*q).to_owned()).collect();
    let simulator = Simulator::new(&queues, 1000);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = listener.local_addr().unwrap().to_string();
    let server = tokio::spawn(simulator.clone().serve(
        listener,
        version.to_owned(),
        131_072,
        Duration::from_millis(5),
    ));
    (simulator, endpoint, server)
}
fn fixture_version() -> String {
    native_rabbitmq_in::policy().unwrap().fixture_version
}
fn message(body: &[u8], timestamp: Option<u64>) -> Message {
    Message {
        body: body.to_vec(),
        id: Some(format!("fixture-{}", {
            static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        })),
        timestamp,
        headers: None,
        redelivered: false,
    }
}
async fn receive(native: &mut Native, limit: usize) -> (SourceResult, Option<String>) {
    let result = native.handle(SourceOperation::Read { limit }, ctx()).await;
    match result {
        SourceResult::Positioned { batch, token } => (*batch, Some(token)),
        other => (other, None),
    }
}
async fn seal(native: &mut Native, token: String) {
    assert!(matches!(
        native
            .handle(SourceOperation::SealedThrough { token }, ctx())
            .await,
        SourceResult::SealedThrough {}
    ));
}
async fn receive_sealed(native: &mut Native, limit: usize) -> SourceResult {
    let (batch, token) = receive(native, limit).await;
    if let Some(token) = token {
        seal(native, token).await;
    }
    batch
}
async fn open(native: &mut Native, endpoint: &str, channels: &[(&str, &str)]) -> SourceResult {
    open_with(native, endpoint, "value", channels).await
}
async fn open_with(
    native: &mut Native,
    endpoint: &str,
    payload: &str,
    channels: &[(&str, &str)],
) -> SourceResult {
    open_resume(native, endpoint, payload, channels, None).await
}
async fn open_resume(
    native: &mut Native,
    endpoint: &str,
    payload: &str,
    channels: &[(&str, &str)],
    resume: Option<String>,
) -> SourceResult {
    native
        .handle(
            SourceOperation::Open {
                resume,
                connection: "rabbitmq-in".into(),
                purpose: SourcePurpose::Collect,
                settings: payload_draft(endpoint, "anonymous", payload),
                channels: channels
                    .iter()
                    .map(|(q, e)| channel(q, e).unwrap())
                    .collect(),
            },
            ctx(),
        )
        .await
}
async fn read(native: &mut Native) -> (Vec<WireEvent>, LinkState, bool, Option<SourceFailure>) {
    match receive_sealed(native, 100).await {
        SourceResult::Events {
            events,
            link,
            finished,
            issue,
        } => (events, link, finished, issue),
        other => panic!("unexpected read result {other:?}"),
    }
}
/// Read until `want` events arrived (or a bounded number of reads passed).
async fn events(native: &mut Native, want: usize) -> Vec<WireEvent> {
    let mut out = Vec::new();
    for _ in 0..40 {
        out.extend(read(native).await.0);
        if out.len() >= want {
            break;
        }
    }
    out
}
fn reading(event: &WireEvent) -> (&str, &str, &[u8], Option<i64>, Option<u32>) {
    match event {
        WireEvent::Reading { selected, sample } => (
            selected.address.as_str(),
            sample.channel.encoding.as_str(),
            sample.payload.as_slice(),
            sample.source_time_ms,
            sample.status,
        ),
        other => panic!("expected a reading, got {other:?}"),
    }
}
/// Wait until the broker's observations satisfy `done`.
async fn settled(simulator: &Simulator, done: impl Fn(&Stats) -> bool) -> Stats {
    for _ in 0..100 {
        let stats = simulator.stats();
        if done(&stats) {
            return stats;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    simulator.stats()
}

#[tokio::test(flavor = "multi_thread")]
async fn deliveries_are_acknowledged_only_on_the_matching_sealed_receipt() {
    let (sim, endpoint, server) = broker(&["a"], &fixture_version()).await;
    for body in [&b"1"[..], b"2", b"3"] {
        sim.publish("a", message(body, Some(1_700_000_000)));
    }
    let mut native = Native::default();
    open(&mut native, &endpoint, &[("a", "utf8")]).await;
    let (first, token) = receive(&mut native, 1).await;
    let SourceResult::Events { events: first, .. } = first else {
        panic!()
    };
    assert_eq!(first.len(), 1);
    settled(&sim, |s| s.delivered == 3).await;
    assert_eq!(sim.stats().acked, 0);
    assert!(matches!(
        native
            .handle(SourceOperation::Read { limit: 1 }, ctx())
            .await,
        SourceResult::Failed { .. }
    ));
    assert!(matches!(
        native
            .handle(
                SourceOperation::SealedThrough {
                    token: "wrong".into()
                },
                ctx()
            )
            .await,
        SourceResult::Failed { .. }
    ));
    assert_eq!(sim.stats().acked, 0);
    let token = token.unwrap();
    seal(&mut native, token.clone()).await;
    assert_eq!(sim.stats().acked, 1);
    assert!(matches!(
        native
            .handle(SourceOperation::SealedThrough { token }, ctx())
            .await,
        SourceResult::Failed { .. }
    ));
    let rest = events(&mut native, 2).await;
    assert_eq!(rest.len(), 2);
    assert_eq!(settled(&sim, |s| s.acked == 3).await.acked, 3);
    assert!(sim.stats().violations.is_empty());
    server.abort();
}

#[tokio::test(flavor = "multi_thread")]
async fn unsealed_deliveries_replay_after_a_connection_loss_and_fresh_session() {
    let (sim, endpoint, server) = broker(&["a"], &fixture_version()).await;
    for body in [&b"r1"[..], b"r2", b"r3"] {
        sim.publish("a", message(body, None));
    }
    let mut native = Native::default();
    open(&mut native, &endpoint, &[("a", "bytes")]).await;
    let (batch, _) = receive(&mut native, 100).await;
    let SourceResult::Events { events: first, .. } = batch else {
        panic!()
    };
    assert_eq!(first.len(), 3);
    assert_eq!(sim.stats().acked, 0);
    sim.disconnect_all();
    native.handle(SourceOperation::Close {}, ctx()).await;
    let mut native = Native::default();
    open(&mut native, &endpoint, &[("a", "bytes")]).await;
    let repeated = events(&mut native, 3).await;
    assert_eq!(repeated.len(), 3);
    for (first, again) in first.iter().zip(&repeated) {
        assert_eq!(reading(first).2, reading(again).2);
        assert_eq!(reading(again).4, Some(REDELIVERED));
    }
    assert_eq!(settled(&sim, |s| s.acked == 3).await.acked, 3);
    assert!(sim.stats().violations.is_empty());
    server.abort();
}

#[tokio::test(flavor = "multi_thread")]
async fn values_keep_their_bytes_and_a_deleted_queue_is_terminal() {
    let (sim, endpoint, server) = broker(&["j", "t"], &fixture_version()).await;
    let mut native = Native::default();
    open(&mut native, &endpoint, &[("j", "json"), ("t", "utf8")]).await;
    sim.publish("j", message(br#"{"v":1}"#, Some(5)));
    sim.publish("j", message(b"{not json", None));
    sim.publish("t", message(&[0xff, 0x00], None));
    let large = vec![b'x'; native_rabbitmq_in::policy().unwrap().max_value_bytes.get() + 1];
    sim.publish("t", message(&large, None));
    let got = events(&mut native, 4).await;
    let mut readings: Vec<_> = got
        .iter()
        .filter(|e| matches!(e, WireEvent::Reading { .. }))
        .map(reading)
        .collect();
    readings.sort_by_key(|r| (r.0, r.1));
    assert_eq!(
        readings,
        vec![
            ("j", "bytes", &b"{not json"[..], None, None),
            ("j", "json", &br#"{"v":1}"#[..], Some(5000), None),
            ("t", "bytes", &[0xff, 0x00][..], None, None),
        ]
    );
    assert!(got.iter().any(|e| matches!(e,
        WireEvent::Gap { channel, cause, .. }
            if channel.address == "t" && *cause == GapCause::EncodeFailure.code())));

    // The broker cancels the consumer of a deleted queue: loss, then a terminal issue.
    sim.delete_queue("j");
    let mut seen = Vec::new();
    let mut end = None;
    for _ in 0..40 {
        let (events, _, finished, issue) = read(&mut native).await;
        seen.extend(events);
        if finished {
            end = Some(issue);
            break;
        }
    }
    assert!(
        seen.iter().any(|e| matches!(e, WireEvent::Loss { .. })),
        "{seen:?}"
    );
    assert_eq!(end, Some(Some(SourceFailure::Configuration)));
    server.abort();
}

#[tokio::test(flavor = "multi_thread")]
async fn missing_queue_and_bad_settings_are_refused() {
    let (sim, endpoint, server) = broker(&["a"], &fixture_version()).await;
    let mut native = Native::default();
    assert!(matches!(
        open(&mut native, &endpoint, &[("missing", "bytes")]).await,
        SourceResult::Failed {
            reason: SourceFailure::Configuration
        }
    ));
    assert!(
        !sim.publish("missing", message(b"x", None)),
        "queue was not created"
    );
    assert!(matches!(
        open(&mut native, &endpoint, &[("a", "u64be")]).await,
        SourceResult::Failed {
            reason: SourceFailure::Configuration
        }
    ));
    let mut bad = draft("user@127.0.0.1:5672", "anonymous");
    assert!(matches!(
        native
            .handle(
                SourceOperation::Validate {
                    settings: bad.clone()
                },
                ctx()
            )
            .await,
        SourceResult::Failed {
            reason: SourceFailure::Configuration
        }
    ));
    bad = draft(&endpoint, "password");
    bad.values.insert("password".into(), String::new());
    assert!(matches!(
        native
            .handle(SourceOperation::Validate { settings: bad }, ctx())
            .await,
        SourceResult::Failed {
            reason: SourceFailure::Configuration
        }
    ));
    assert!(matches!(
        native
            .handle(
                SourceOperation::Validate {
                    settings: draft(&endpoint, "anonymous")
                },
                ctx()
            )
            .await,
        SourceResult::Validated { .. }
    ));
    server.abort();
    let closed = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = closed.local_addr().unwrap().to_string();
    drop(closed);
    assert!(matches!(
        open(&mut native, &address, &[("a", "bytes")]).await,
        SourceResult::Failed {
            reason: SourceFailure::Unreachable
        }
    ));
}

#[tokio::test(flavor = "multi_thread")]
async fn password_login_and_announced_version() {
    let (sim, endpoint, server) = broker(&["a"], &fixture_version()).await;
    let limit = NonZeroUsize::new(4096).unwrap();
    let secrets = CredentialValues::from([
        (
            "username".into(),
            SecretValue::new("fixture-user".into(), limit).unwrap(),
        ),
        (
            "password".into(),
            SecretValue::new("PRIVATE-CREDENTIAL-CANARY".into(), limit).unwrap(),
        ),
    ]);
    let mut native = Native::default();
    native.open_credentials(secrets).unwrap();
    let opened = native
        .handle(
            SourceOperation::Open {
                resume: None,
                connection: "rabbitmq-in".into(),
                purpose: SourcePurpose::Collect,
                settings: draft(&endpoint, "password"),
                channels: vec![channel("a", "utf8").unwrap()],
            },
            ctx(),
        )
        .await;
    assert!(matches!(opened, SourceResult::Opened { .. }), "{opened:?}");
    let peers = native.peer_versions();
    assert_eq!(peers[0].label, "RabbitMQ server");
    assert_eq!(
        peers[0].version.as_deref(),
        Some(fixture_version().as_str())
    );
    sim.publish("a", message(b"7", None));
    assert_eq!(reading(&events(&mut native, 1).await[0]).2, b"7");

    // Anonymous login with credentials, or password login without them, is refused.
    let mut native = Native::default();
    assert!(matches!(
        native
            .handle(
                SourceOperation::Open {
                    resume: None,
                    connection: "rabbitmq-in".into(),
                    purpose: SourcePurpose::Collect,
                    settings: draft(&endpoint, "password"),
                    channels: vec![channel("a", "utf8").unwrap()],
                },
                ctx(),
            )
            .await,
        SourceResult::Failed {
            reason: SourceFailure::Configuration
        }
    ));
    server.abort();
}

/// The headers RabbitMQ's Shovel adds (forward and timestamp headers on) to a
/// message that already carried one of its own, as exact table bytes.
fn shovel_headers(shovelled_at: i64) -> Vec<u8> {
    use native_rabbitmq_in::amqp::{Value, encode_table};
    let text = |s: &str| Value::LongStr(s.as_bytes().to_vec());
    encode_table(&vec![
        (
            "x-shovelled".into(),
            Value::Array(vec![Value::Table(vec![
                ("shovelled-by".into(), text("rabbit@plant")),
                ("shovel-type".into(), text("dynamic")),
                ("shovel-name".into(), text("to-hub")),
                ("shovel-vhost".into(), text("/")),
                ("src-uri".into(), text("amqp://")),
                ("dest-uri".into(), text("amqp://hub")),
            ])]),
        ),
        ("x-shovelled-timestamp".into(), Value::I64(shovelled_at)),
        ("kyubi-log".into(), text("plant-log")),
    ])
    .unwrap()
}
/// A table that ends with a field type outside AMQP 0-9-1 and RabbitMQ's errata.
fn odd_headers() -> Vec<u8> {
    let mut odd = shovel_headers(7);
    odd.extend_from_slice(&[1, b'z', b'Z', 0, 0]);
    odd
}
fn record(payload: &[u8]) -> serde_json::Value {
    serde_json::from_slice(payload).unwrap()
}
fn decoded(field: &serde_json::Value) -> Vec<u8> {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD
        .decode(field.as_str().unwrap())
        .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn shovelled_messages_keep_their_headers_and_a_repeat_is_recognisable() {
    let (sim, endpoint, server) = broker(&["hub"], &fixture_version()).await;
    let mut native = Native::default();
    // Record mode needs json channels: a text channel is refused.
    assert!(matches!(
        open_with(&mut native, &endpoint, "record", &[("hub", "utf8")]).await,
        SourceResult::Failed {
            reason: SourceFailure::Configuration
        }
    ));
    assert!(matches!(
        open_with(&mut native, &endpoint, "record", &[("hub", "json")]).await,
        SourceResult::Opened { .. }
    ));
    let shovelled = |id: &str, body: &[u8], headers: Vec<u8>| Message {
        body: body.to_vec(),
        id: Some(id.into()),
        timestamp: Some(1_700_000_000),
        headers: Some(headers),
        redelivered: false,
    };
    // The shovel's link broke before the hub's confirm reached it: the same message
    // arrives again as a new delivery, not flagged redelivered, with the same headers.
    sim.publish("hub", shovelled("plant-log:1", b"one", shovel_headers(5)));
    sim.publish("hub", shovelled("plant-log:1", b"one", shovel_headers(5)));
    // A later copy stamped in another second differs only in that header.
    sim.publish("hub", shovelled("plant-log:1", b"one", shovel_headers(6)));
    // A header of an unknown type never breaks the delivery.
    sim.publish("hub", shovelled("plant-log:2", b"two", odd_headers()));
    let (batch, _) = receive(&mut native, 100).await;
    let SourceResult::Events { events: got, .. } = batch else {
        panic!()
    };
    assert!(
        got.iter().all(|e| matches!(e, WireEvent::Reading { .. })),
        "no loss, no gap: {got:?}"
    );
    let readings: Vec<_> = got.iter().map(reading).collect();
    assert_eq!(readings.len(), 4, "never skip: {got:?}");
    assert!(
        readings
            .iter()
            .all(|r| (r.0, r.1, r.3, r.4) == ("hub", "json", Some(1_700_000_000_000), None))
    );
    // The repeat is byte-identical to the first copy.
    assert_eq!(readings[0].2, readings[1].2);
    let first = record(readings[0].2);
    assert_eq!(
        std::str::from_utf8(readings[0].2).unwrap(),
        format!(
            r#"{{"queue":"hub","message_id":"plant-log:1","timestamp":1700000000,"headers":"{}","body":"b25l"}}"#,
            first["headers"].as_str().unwrap()
        ),
        "fixed field order"
    );
    assert_eq!(decoded(&first["headers"]), shovel_headers(5));
    assert_eq!(decoded(&first["body"]), b"one");
    // The restamped copy: same queue and message-id, so still recognisable.
    let third = record(readings[2].2);
    assert_ne!(readings[0].2, readings[2].2);
    assert_eq!(
        (&third["queue"], &third["message_id"], &third["body"]),
        (&first["queue"], &first["message_id"], &first["body"])
    );
    let fourth = record(readings[3].2);
    assert_eq!(fourth["message_id"], "plant-log:2");
    assert_eq!(decoded(&fourth["headers"]), odd_headers());

    // Cut before the acknowledgement: the broker's own redelivery carries the same
    // record bytes, flagged with the redelivered status.
    tokio::time::sleep(Duration::from_millis(100)).await;
    let acked = sim.stats().acked as usize;
    assert!(acked < 4, "the last batch is never acknowledged early");
    sim.disconnect_all();
    tokio::time::sleep(Duration::from_millis(50)).await;
    native.handle(SourceOperation::Close {}, ctx()).await;
    let mut native = Native::default();
    open_with(&mut native, &endpoint, "record", &[("hub", "json")]).await;
    let mut again = Vec::new();
    for _ in 0..40 {
        again.extend(read(&mut native).await.0);
        if again
            .iter()
            .filter(|e| matches!(e, WireEvent::Reading { .. }))
            .count()
            >= 4 - acked
        {
            break;
        }
    }
    let repeated: Vec<_> = again
        .iter()
        .filter(|e| matches!(e, WireEvent::Reading { .. }))
        .map(reading)
        .collect();
    assert_eq!(repeated.len(), 4 - acked, "{again:?}");
    for (repeat, original) in repeated.iter().zip(&readings[acked..]) {
        assert_eq!(repeat.2, original.2, "same bytes");
        assert_eq!(repeat.4, Some(REDELIVERED));
    }
    server.abort();
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unknown_header_type_keeps_the_body_in_value_mode() {
    let (sim, endpoint, server) = broker(&["hub"], &fixture_version()).await;
    let mut native = Native::default();
    open(&mut native, &endpoint, &[("hub", "utf8")]).await;
    sim.publish(
        "hub",
        Message {
            headers: Some(odd_headers()),
            ..message(b"42", Some(3))
        },
    );
    sim.publish("hub", message(b"43", None));
    let got = events(&mut native, 2).await;
    let readings: Vec<_> = got.iter().map(reading).collect();
    assert_eq!(
        readings,
        vec![
            ("hub", "utf8", &b"42"[..], Some(3000), None),
            ("hub", "utf8", &b"43"[..], None, None),
        ]
    );
    server.abort();
}

#[tokio::test(flavor = "multi_thread")]
async fn missing_message_identity_is_visible_and_never_acknowledged() {
    let (sim, endpoint, server) = broker(&["a"], &fixture_version()).await;
    let mut value = message(b"no-identity", None);
    value.id = None;
    sim.publish("a", value);
    sim.publish("a", message(b"must-remain-unacknowledged-too", None));
    let mut native = Native::default();
    open(&mut native, &endpoint, &[("a", "bytes")]).await;
    let (batch, token) = receive(&mut native, 100).await;
    assert!(token.is_none());
    assert!(matches!(
        batch,
        SourceResult::Events {
            finished: true,
            issue: Some(SourceFailure::Configuration),
            ..
        }
    ));
    assert_eq!(sim.stats().acked, 0);
    server.abort();
}
