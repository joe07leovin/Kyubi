//! Package-level events against the loopback broker: exact bytes and own time, encoding
//! fallback, tombstones, offset jumps and retention as overflow loss, compressed batches as
//! encode-failure loss, a lost connection reported once, discovery and refusals.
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
    SetupDraft {
        adapter: "native-kafka-in".into(),
        values: [
            ("brokers".to_owned(), brokers.to_owned()),
            ("client_id".to_owned(), "events-test".to_owned()),
            ("security_protocol".to_owned(), "plaintext".to_owned()),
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
async fn open(native: &mut Native, endpoint: &str, channels: &[(&str, &str)]) -> SourceResult {
    native
        .handle(
            SourceOperation::Open {
                connection: "kafka-in".into(),
                purpose: SourcePurpose::Collect,
                settings: draft(endpoint),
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
        match native
            .handle(SourceOperation::Read { limit: 100 }, ctx())
            .await
        {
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
    let mut native = Native::default();
    assert!(matches!(
        open(&mut native, &endpoint, &[("a", "utf8"), ("b", "json")]).await,
        SourceResult::Opened {
            link: LinkState::Up
        }
    ));

    // Starts at the live end; bytes kept exactly; a value that does not fit the
    // declared encoding is carried as bytes; a tombstone is an empty value, status 1.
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
    let mut native = Native::default();
    assert!(matches!(
        open(&mut native, &endpoint, &[("missing", "bytes")]).await,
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
        open(&mut native, &endpoint, &[("a", "u64be")]).await,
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
        open(&mut native, &address, &[("a", "bytes")]).await,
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
