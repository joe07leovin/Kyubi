//! Package-level events against the loopback broker: exact bytes and own time, encoding
//! fallback, tombstones, offset jumps and retention as overflow loss, compressed batches as
//! encode-failure loss, a lost connection reported once, discovery and refusals; the
//! stored read position (replay after a restart, saved only at the next read, retention
//! below it as a gap) and the record payload with key, headers and offset.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use kyubi_core::{
    GapCause,
    adapter_source::{SourceFailure, SourceOperation, SourcePurpose, SourceResult, WireEvent},
    connection_setup::SetupDraft,
    operations::LinkState,
};
use kyubi_source_process::server::{Backend, RequestContext};
use native_kafka_in::{Native, channel, simulator::Simulator, wire};
use std::{num::NonZeroUsize, time::Duration};
use tokio::net::TcpListener;

fn ctx() -> RequestContext {
    RequestContext {
        request_id: 1,
        reply_bytes: NonZeroUsize::new(262_144).unwrap(),
    }
}
fn draft(brokers: &str) -> SetupDraft {
    with(brokers, "earliest", "record")
}
fn with(brokers: &str, start: &str, payload: &str) -> SetupDraft {
    SetupDraft {
        adapter: "native-kafka-in".into(),
        values: [
            ("brokers".to_owned(), brokers.to_owned()),
            ("client_id".to_owned(), "events-test".to_owned()),
            ("security_protocol".to_owned(), "plaintext".to_owned()),
            ("start".to_owned(), start.to_owned()),
            ("payload".to_owned(), payload.to_owned()),
        ]
        .into(),
    }
}
async fn broker(
    topics: &[&str],
) -> (
    Simulator,
    String,
    tokio::task::JoinHandle<Result<(), String>>,
) {
    let topics: Vec<String> = topics.iter().map(|t| (*t).to_owned()).collect();
    let simulator = Simulator::new(&topics, 100);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = listener.local_addr().unwrap().to_string();
    let serving = simulator.clone();
    let server = tokio::spawn(async move { serving.serve(listener, 1 << 20).await });
    (simulator, endpoint, server)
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
    open_with(native, draft(endpoint), channels).await
}
async fn open_with(
    native: &mut Native,
    settings: SetupDraft,
    channels: &[(&str, &str)],
) -> SourceResult {
    open_resume(native, settings, channels, None).await
}
async fn open_resume(
    native: &mut Native,
    settings: SetupDraft,
    channels: &[(&str, &str)],
    resume: Option<String>,
) -> SourceResult {
    native
        .handle(
            SourceOperation::Open {
                resume,
                connection: "kafka-in".into(),
                purpose: SourcePurpose::Collect,
                settings,
                channels: channels
                    .iter()
                    .map(|(t, e)| channel(t, e).unwrap())
                    .collect(),
            },
            ctx(),
        )
        .await
}
/// Read until `want` events arrived (or a bounded number of pulls passed).
async fn events(native: &mut Native, want: usize) -> (Vec<WireEvent>, LinkState) {
    let mut out = Vec::new();
    let mut link = LinkState::Connecting;
    for _ in 0..40 {
        match receive_sealed(native, 100).await {
            SourceResult::Events {
                events, link: l, ..
            } => {
                out.extend(events);
                link = l;
            }
            other => panic!("unexpected read result {other:?}"),
        }
        if out.len() >= want {
            break;
        }
    }
    (out, link)
}
fn reading(event: &WireEvent) -> (&str, &str, &[u8], Option<u32>) {
    match event {
        WireEvent::Reading { selected, sample } => {
            assert!(sample.source_time_ms.is_some(), "record time is kept");
            (
                selected.address.as_str(),
                sample.channel.encoding.as_str(),
                sample.payload.as_slice(),
                sample.status,
            )
        }
        other => panic!("expected a reading, got {other:?}"),
    }
}
fn gap(event: &WireEvent) -> (&str, Option<GapCause>) {
    match event {
        WireEvent::Gap { channel, cause, .. } => {
            (channel.address.as_str(), GapCause::from_code(*cause))
        }
        other => panic!("expected a gap, got {other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn records_are_kept_exactly_and_losses_are_reported() {
    let (sim, endpoint, server) = broker(&["a", "b"]).await;
    sim.append("a", Some(b"before-open"));
    let data = tempfile::tempdir().unwrap();
    let mut native = Native::new(data.path().to_owned());
    assert!(matches!(
        open_with(
            &mut native,
            with(&endpoint, "latest", "value"),
            &[("a", "utf8"), ("b", "json")]
        )
        .await,
        SourceResult::Opened {
            link: LinkState::Up
        }
    ));

    // `start = latest` without a stored position starts at the live end; value mode
    // keeps the bytes exactly; a value that does not fit the declared encoding is
    // carried as bytes; a tombstone is an empty value, status 1.
    sim.append("a", Some(b"hello"));
    sim.append("a", Some(&[0xff, 0x00]));
    sim.append("a", None);
    sim.append("b", Some(br#"{"x":1}"#));
    sim.append("b", Some(b"not json"));
    let (got, link) = events(&mut native, 5).await;
    assert_eq!(link, LinkState::Up);
    let mut seen: Vec<_> = got.iter().map(reading).collect();
    seen.sort_by_key(|r| r.0);
    assert_eq!(
        seen,
        vec![
            ("a", "utf8", &b"hello"[..], None),
            ("a", "bytes", &[0xff, 0x00][..], None),
            ("a", "utf8", &b""[..], Some(1)),
            ("b", "json", &br#"{"x":1}"#[..], None),
            ("b", "bytes", &b"not json"[..], None),
        ]
    );

    // Offsets that vanished (compaction-like hole) are an overflow gap for that topic.
    sim.skip("a", 5);
    sim.append("a", Some(b"after-hole"));
    let (got, _) = events(&mut native, 2).await;
    assert_eq!(gap(&got[1]), ("a", Some(GapCause::Overflow)));
    assert_eq!(reading(&got[0]).2, b"after-hole");

    // Records deleted by retention before they were read: OFFSET_OUT_OF_RANGE, an
    // overflow gap, and reading continues from the oldest retained record.
    sim.append("b", Some(b"1"));
    let end = sim.append("b", Some(b"2")).unwrap() + 1;
    sim.delete_before("b", end);
    sim.append("b", Some(b"3"));
    let (got, _) = events(&mut native, 2).await;
    assert_eq!(gap(&got[0]), ("b", Some(GapCause::Overflow)));
    assert_eq!(reading(&got[1]), ("b", "json", &b"3"[..], None));

    // A compressed batch cannot be decoded: an encode-failure gap, never silence;
    // a transaction marker is skipped without loss.
    sim.append_batch("a", 2, &[Some(b"x"), Some(b"y")]);
    sim.append_batch("a", wire::CONTROL, &[Some(b"marker")]);
    sim.append("a", Some(b"plain"));
    let (got, _) = events(&mut native, 2).await;
    assert_eq!(got.len(), 2, "{got:?}");
    assert_eq!(reading(&got[0]).2, b"plain");
    assert_eq!(gap(&got[1]), ("a", Some(GapCause::EncodeFailure)));

    // A lost connection is reported once; reconnecting resumes at the expected offset,
    // so a record published during the outage is still kept.
    sim.disconnect_all();
    let (got, link) = events(&mut native, 1).await;
    assert!(
        matches!(got[..], [WireEvent::Loss { cause }] if cause == GapCause::Disconnected.code()),
        "{got:?}"
    );
    assert_eq!(link, LinkState::Down);
    sim.append("a", Some(b"during-outage"));
    let (got, link) = events(&mut native, 1).await;
    assert_eq!(link, LinkState::Up);
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(reading(&got[0]).2, b"during-outage");

    // Stop intake: nothing to acknowledge remotely; drain finishes.
    assert!(matches!(
        native.handle(SourceOperation::StopIntake {}, ctx()).await,
        SourceResult::IntakeStopped {}
    ));
    assert!(matches!(
        native
            .handle(SourceOperation::Read { limit: 10 }, ctx())
            .await,
        SourceResult::Events { finished: true, .. }
    ));
    server.abort();
}

#[tokio::test(flavor = "multi_thread")]
async fn missing_topic_and_unsupported_settings_are_refused() {
    let (sim, endpoint, server) = broker(&["a"]).await;
    // Without a data directory no position can be kept: collection is refused.
    assert!(matches!(
        open(&mut Native::default(), &endpoint, &[("a", "json")]).await,
        SourceResult::Failed {
            reason: SourceFailure::Configuration
        }
    ));
    let data = tempfile::tempdir().unwrap();
    let mut native = Native::new(data.path().to_owned());
    // The record payload is a JSON object: other declared encodings are refused.
    assert!(matches!(
        open(&mut native, &endpoint, &[("a", "utf8")]).await,
        SourceResult::Failed {
            reason: SourceFailure::Configuration
        }
    ));
    assert!(matches!(
        open(&mut native, &endpoint, &[("missing", "json")]).await,
        SourceResult::Failed {
            reason: SourceFailure::Configuration
        }
    ));
    assert!(
        sim.append("missing", Some(b"x")).is_none(),
        "topic was not created"
    );
    // Undeclared encodings and TLS are refused before any connection.
    assert!(matches!(
        open_with(
            &mut native,
            with(&endpoint, "earliest", "value"),
            &[("a", "u64be")]
        )
        .await,
        SourceResult::Failed { .. }
    ));
    let mut tls = draft(&endpoint);
    tls.values.insert("security_protocol".into(), "ssl".into());
    assert!(matches!(
        native
            .handle(SourceOperation::Validate { settings: tls }, ctx())
            .await,
        SourceResult::Failed {
            reason: SourceFailure::Configuration
        }
    ));
    assert!(matches!(
        native
            .handle(
                SourceOperation::Validate {
                    settings: draft(&endpoint)
                },
                ctx()
            )
            .await,
        SourceResult::Validated { .. }
    ));
    server.abort();
    // Nothing listening: unreachable, not a configuration error.
    let closed = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = closed.local_addr().unwrap().to_string();
    drop(closed);
    assert!(matches!(
        open(&mut native, &address, &[("a", "json")]).await,
        SourceResult::Failed {
            reason: SourceFailure::Unreachable
        }
    ));
}

#[tokio::test(flavor = "multi_thread")]
async fn discovery_lists_topics_in_pages() {
    let (_sim, endpoint, server) = broker(&["beta", "alpha"]).await;
    let mut native = Native::default();
    assert!(matches!(
        native
            .handle(
                SourceOperation::Open {
                    resume: None,
                    connection: "kafka-in".into(),
                    purpose: SourcePurpose::Browse,
                    settings: draft(&endpoint),
                    channels: vec![],
                },
                ctx()
            )
            .await,
        SourceResult::Opened { .. }
    ));
    let SourceResult::Browsed { channels, next, .. } = native
        .handle(
            SourceOperation::Browse {
                cursor: None,
                limit: 1,
            },
            ctx(),
        )
        .await
    else {
        panic!("first page");
    };
    assert_eq!(channels[0].address, "alpha");
    let SourceResult::Browsed {
        channels,
        complete,
        next: last,
        ..
    } = native
        .handle(
            SourceOperation::Browse {
                cursor: next,
                limit: 5,
            },
            ctx(),
        )
        .await
    else {
        panic!("second page");
    };
    assert_eq!(channels[0].address, "beta");
    assert!(complete && last.is_none());
    tokio::time::sleep(Duration::from_millis(1)).await;
    server.abort();
}

/// One read; panics on anything but events.
async fn read_once(native: &mut Native) -> Vec<WireEvent> {
    match receive_sealed(native, 100).await {
        SourceResult::Events { events, .. } => events,
        other => panic!("unexpected read result {other:?}"),
    }
}
async fn close(native: &mut Native) {
    assert!(matches!(
        native.handle(SourceOperation::Close {}, ctx()).await,
        SourceResult::Closed {}
    ));
}
/// The record object of a reading, parsed, with its exact bytes.
fn record(event: &WireEvent) -> (serde_json::Value, Vec<u8>) {
    let (_, encoding, payload, _) = reading(event);
    assert_eq!(encoding, "json");
    (serde_json::from_slice(payload).unwrap(), payload.to_vec())
}
fn offsets(events: &[WireEvent]) -> Vec<i64> {
    events
        .iter()
        .map(|e| record(e).0["offset"].as_i64().unwrap())
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn record_payload_keeps_key_headers_and_offset_exactly() {
    let (sim, endpoint, server) = broker(&["a"]).await;
    sim.append_record(
        "a",
        Some(b"pump-7"),
        Some(b"\x00\x01on"),
        &[(b"unit", Some(b"bar")), (b"trace", None)],
    );
    sim.append_record("a", None, None, &[]);
    let data = tempfile::tempdir().unwrap();
    let mut native = Native::new(data.path().to_owned());
    // Default settings: earliest start, record payload; the record before open is read.
    assert!(matches!(
        open(&mut native, &endpoint, &[("a", "json")]).await,
        SourceResult::Opened { .. }
    ));
    let (got, _) = events(&mut native, 2).await;
    assert_eq!(got.len(), 2, "{got:?}");
    let time = |e: &WireEvent| match e {
        WireEvent::Reading { sample, .. } => sample.source_time_ms.unwrap(),
        _ => unreachable!(),
    };
    let expected = format!(
        r#"{{"topic":"a","partition":0,"offset":0,"timestamp_ms":{},"key":"cHVtcC03","value":"AAFvbg==","headers":[["unit","YmFy"],["trace",null]]}}"#,
        time(&got[0])
    );
    assert_eq!(record(&got[0]).1, expected.as_bytes());
    let (tombstone, _) = record(&got[1]);
    assert_eq!(tombstone["offset"], 1);
    assert!(tombstone["key"].is_null() && tombstone["value"].is_null());
    assert!(matches!(&got[1], WireEvent::Reading { sample, .. } if sample.status == Some(1)));
    close(&mut native).await;

    // Nothing was stored (no read after the reply): a new session repeats both records
    // byte for byte, recognisable by topic, partition and offset.
    let mut again = Native::new(data.path().to_owned());
    assert!(matches!(
        open(&mut again, &endpoint, &[("a", "json")]).await,
        SourceResult::Opened { .. }
    ));
    let (repeat, _) = events(&mut again, 2).await;
    assert_eq!(
        repeat.iter().map(|e| record(e).1).collect::<Vec<_>>(),
        got.iter().map(|e| record(e).1).collect::<Vec<_>>()
    );
    server.abort();
}

#[tokio::test(flavor = "multi_thread")]
async fn restart_replays_only_unsealed_offsets_from_wal_resume() {
    let (sim, endpoint, server) = broker(&["a"]).await;
    let data = tempfile::tempdir().unwrap();
    let mut native = Native::new(data.path().into());
    open(&mut native, &endpoint, &[("a", "json")]).await;
    sim.append("a", Some(b"r0"));
    sim.append("a", Some(b"r1"));
    let (first, token) = receive(&mut native, 100).await;
    let SourceResult::Events { events: first, .. } = first else {
        panic!()
    };
    assert_eq!(offsets(&first), [0, 1]);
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
    let token = token.unwrap();
    seal(&mut native, token.clone()).await;
    sim.append("a", Some(b"r2"));
    let (unsealed, _) = receive(&mut native, 100).await;
    let SourceResult::Events {
        events: unsealed, ..
    } = unsealed
    else {
        panic!()
    };
    close(&mut native).await;
    sim.append("a", Some(b"r3"));
    sim.append("a", Some(b"r4"));
    let mut native = Native::new(data.path().into());
    open_resume(
        &mut native,
        with(&endpoint, "latest", "record"),
        &[("a", "json")],
        Some(token),
    )
    .await;
    let (batch, token) = receive(&mut native, 100).await;
    let SourceResult::Events {
        events: replayed, ..
    } = batch
    else {
        panic!()
    };
    assert_eq!(offsets(&replayed), [2, 3, 4]);
    assert_eq!(record(&replayed[0]).1, record(&unsealed[0]).1);
    let token = token.unwrap();
    seal(&mut native, token.clone()).await;
    close(&mut native).await;
    sim.append("a", Some(b"r5"));
    let mut native = Native::new(data.path().into());
    open_resume(&mut native, draft(&endpoint), &[("a", "json")], Some(token)).await;
    assert_eq!(offsets(&events(&mut native, 1).await.0), [5]);
    server.abort();
}

#[tokio::test(flavor = "multi_thread")]
async fn records_deleted_below_the_stored_position_are_a_gap() {
    let (sim, endpoint, server) = broker(&["a"]).await;
    let data = tempfile::tempdir().unwrap();
    let mut native = Native::new(data.path().to_owned());
    assert!(matches!(
        open(&mut native, &endpoint, &[("a", "json")]).await,
        SourceResult::Opened { .. }
    ));
    sim.append("a", Some(b"r0"));
    let (batch, token) = receive(&mut native, 100).await;
    let SourceResult::Events { events: got, .. } = batch else {
        panic!()
    };
    assert_eq!(offsets(&got), [0]);
    let token = token.unwrap();
    seal(&mut native, token.clone()).await;
    assert!(read_once(&mut native).await.is_empty()); // stores offset 1
    close(&mut native).await;

    // While stopped, retention deletes r1 and r2 before they were read.
    sim.append("a", Some(b"r1"));
    sim.append("a", Some(b"r2"));
    let kept = sim.append("a", Some(b"r3")).unwrap();
    sim.delete_before("a", kept);
    let mut restarted = Native::new(data.path().to_owned());
    assert!(matches!(
        open_resume(
            &mut restarted,
            draft(&endpoint),
            &[("a", "json")],
            Some(token)
        )
        .await,
        SourceResult::Opened { .. }
    ));
    let (got, _) = events(&mut restarted, 2).await;
    assert_eq!(gap(&got[0]), ("a", Some(GapCause::Overflow)));
    assert_eq!(offsets(&got[1..]), [3]);
    server.abort();
}
