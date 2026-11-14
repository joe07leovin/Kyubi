//! Package-level behaviour against the loopback JetStream simulator: exact bytes and
//! stored time, encoding fallback, the read position stored only on the next read,
//! replay after a restart (repeats allowed, nothing skipped), retention as overflow,
//! a lost connection reported once and resumed, a stream in another JetStream domain
//! (behind a leaf node), and refusals.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use kyubi_core::{
    GapCause,
    adapter_source::{SourceFailure, SourceOperation, SourcePurpose, SourceResult, WireEvent},
    connection_setup::SetupDraft,
    operations::LinkState,
};
use kyubi_nats_common::domain::Domain;
use kyubi_source_process::server::{Backend, RequestContext};
use native_nats_in::{Native, channel, simulator::Simulator};
use std::{num::NonZeroUsize, path::Path, time::Duration};
use tokio::{net::TcpListener, task::JoinSet};

const A: &str = "plant.a";
const B: &str = "plant.b";

fn ctx() -> RequestContext {
    RequestContext {
        request_id: 1,
        reply_bytes: NonZeroUsize::new(262_144).unwrap(),
    }
}
fn draft(endpoint: &str, stream: &str) -> SetupDraft {
    let mut settings = native_nats_in::declaration()
        .unwrap()
        .initial_draft()
        .unwrap();
    settings.values.insert("endpoint".into(), endpoint.into());
    settings.values.insert("stream".into(), stream.into());
    settings
}
async fn server(retained: usize) -> (Simulator, String) {
    let policy = native_nats_in::policy().unwrap();
    let simulator = Simulator::new("plant", &["plant.>".to_owned()], retained);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = listener.local_addr().unwrap().to_string();
    let serving = simulator.clone();
    tokio::spawn(async move {
        serving
            .serve(listener, &policy, policy.fixture_version.clone())
            .await
    });
    (simulator, endpoint)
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
async fn open(native: &mut Native, endpoint: &str, stream: &str) -> SourceResult {
    open_with(native, draft(endpoint, stream)).await
}
async fn open_with(native: &mut Native, settings: SetupDraft) -> SourceResult {
    open_resume(native, settings, None).await
}
async fn open_resume(
    native: &mut Native,
    settings: SetupDraft,
    resume: Option<String>,
) -> SourceResult {
    native
        .handle(
            SourceOperation::Open {
                resume,
                connection: "nats-in".into(),
                purpose: SourcePurpose::Collect,
                settings,
                channels: vec![channel(A, "utf8").unwrap(), channel(B, "json").unwrap()],
            },
            ctx(),
        )
        .await
}
async fn read(native: &mut Native) -> (Vec<WireEvent>, LinkState) {
    match receive_sealed(native, 100).await {
        SourceResult::Events { events, link, .. } => (events, link),
        other => panic!("unexpected read result {other:?}"),
    }
}
/// Read until `want` events arrived (bounded).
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
fn payloads(events: &[WireEvent]) -> Vec<(String, Vec<u8>)> {
    events
        .iter()
        .filter_map(|event| match event {
            WireEvent::Reading { selected, sample } => {
                Some((selected.address.clone(), sample.payload.clone()))
            }
            _ => None,
        })
        .collect()
}
fn stored(directory: &Path) -> Option<String> {
    kyubi_source_position::Positions::new(directory, 64)
        .load("native-nats-in/stream/plant")
        .unwrap()
}
async fn close(native: &mut Native) {
    assert!(matches!(
        native.handle(SourceOperation::Close {}, ctx()).await,
        SourceResult::Closed {}
    ));
}

#[tokio::test(flavor = "multi_thread")]
async fn messages_are_kept_exactly_with_their_stored_time() {
    let (sim, endpoint) = server(1000).await;
    let data = tempfile::tempdir().unwrap();
    sim.append(A, b"21.5");
    sim.append("plant.other", b"not selected");
    sim.append(B, b"{not json");
    sim.append(A, &[0xff, 0xfe]);
    sim.append(B, br#"{"v":1}"#);
    let mut native = Native::new(data.path().into());
    assert!(matches!(
        open(&mut native, &endpoint, "plant").await,
        SourceResult::Opened {
            link: LinkState::Up
        }
    ));
    assert_eq!(
        native.peer_versions()[0].version.as_deref(),
        Some(native_nats_in::policy().unwrap().fixture_version.as_str())
    );
    let got = events(&mut native, 4).await;
    assert_eq!(got.len(), 4, "{got:?}");
    let mut observed = Vec::new();
    for event in &got {
        let WireEvent::Reading { selected, sample } = event else {
            panic!("reading expected, got {event:?}");
        };
        assert_eq!(sample.channel.address, selected.address);
        assert!(
            sample.source_time_ms.is_some_and(|t| t > 0),
            "stored time kept"
        );
        observed.push((
            selected.address.as_str(),
            sample.channel.encoding.as_str(),
            sample.payload.as_slice(),
        ));
    }
    assert_eq!(
        observed,
        vec![
            (A, "utf8", b"21.5".as_slice()),
            (B, "bytes", b"{not json".as_slice()),
            (A, "bytes", [0xff, 0xfe].as_slice()),
            (B, "json", br#"{"v":1}"#.as_slice()),
        ]
    );
    close(&mut native).await;
    assert_eq!(sim.acknowledgements(), 0, "nothing is acknowledged");
    assert_eq!(
        consumers_after_close(&sim).await,
        0,
        "the session's consumer is removed on close"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn position_moves_only_on_a_sealed_receipt_and_wal_resume() {
    let (sim, endpoint) = server(1000).await;
    let data = tempfile::tempdir().unwrap();
    for value in ["1", "2", "3"] {
        sim.append(A, value.as_bytes());
    }
    let mut native = Native::new(data.path().into());
    open(&mut native, &endpoint, "plant").await;
    let (first, token) = receive(&mut native, 100).await;
    let SourceResult::Events { events: first, .. } = first else {
        panic!()
    };
    let first = payloads(&first);
    assert_eq!(first.len(), 3);
    assert_eq!(stored(data.path()), None);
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
    assert_eq!(stored(data.path()), None);
    close(&mut native).await;
    let mut native = Native::new(data.path().into());
    open(&mut native, &endpoint, "plant").await;
    let (replayed, replayed_token) = receive(&mut native, 100).await;
    let SourceResult::Events {
        events: replayed, ..
    } = replayed
    else {
        panic!()
    };
    assert_eq!(payloads(&replayed), first);
    assert_eq!(token, replayed_token);
    let token = token.unwrap();
    seal(&mut native, token.clone()).await;
    assert_eq!(stored(data.path()).as_deref(), Some("3"));
    sim.append(A, b"4");
    sim.append(B, b"5");
    let (unsealed, _) = receive(&mut native, 100).await;
    close(&mut native).await;
    let mut native = Native::new(data.path().into());
    open_resume(&mut native, draft(&endpoint, "plant"), Some(token)).await;
    let (replayed, token) = receive(&mut native, 100).await;
    assert_eq!(
        serde_json::to_value(unsealed).unwrap(),
        serde_json::to_value(replayed).unwrap()
    );
    seal(&mut native, token.unwrap()).await;
    assert_eq!(stored(data.path()).as_deref(), Some("5"));
    close(&mut native).await;
    assert_eq!(sim.acknowledgements(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn messages_removed_before_they_were_read_are_overflow() {
    let (sim, endpoint) = server(4).await;
    let data = tempfile::tempdir().unwrap();
    sim.append(A, b"1");
    let mut native = Native::new(data.path().into());
    open(&mut native, &endpoint, "plant").await;
    assert_eq!(payloads(&events(&mut native, 1).await).len(), 1);
    read(&mut native).await; // stores sequence 1
    close(&mut native).await;
    // Ten more while nobody reads; the stream keeps only the last four.
    for value in 2..=11 {
        sim.append(
            if value % 2 == 0 { A } else { B },
            value.to_string().as_bytes(),
        );
    }
    assert_eq!(sim.bounds(), (8, 11));
    let mut native = Native::new(data.path().into());
    open_resume(&mut native, draft(&endpoint, "plant"), Some("1".into())).await;
    let got = events(&mut native, 6).await;
    let gaps: Vec<_> = got
        .iter()
        .filter_map(|event| match event {
            WireEvent::Gap { channel, cause, .. } => {
                Some((channel.address.clone(), GapCause::from_code(*cause)))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        gaps,
        vec![
            (A.to_owned(), Some(GapCause::Overflow)),
            (B.to_owned(), Some(GapCause::Overflow)),
        ]
    );
    let values: Vec<Vec<u8>> = payloads(&got).into_iter().map(|(_, v)| v).collect();
    assert_eq!(
        values,
        [b"8".to_vec(), b"9".to_vec(), b"10".to_vec(), b"11".to_vec()]
    );
    close(&mut native).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lost_connection_is_reported_once_and_reading_resumes_without_skipping() {
    let (sim, upstream) = server(1000).await;
    let data = tempfile::tempdir().unwrap();
    // A relay the test can cut, so the package's connection really breaks.
    let relay = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = relay.local_addr().unwrap().to_string();
    let (cut, mut cuts) = tokio::sync::mpsc::unbounded_channel::<()>();
    tokio::spawn(async move {
        let mut links = JoinSet::new();
        loop {
            tokio::select! {
                accepted = relay.accept() => {
                    let (mut client, _) = accepted.unwrap();
                    let upstream = upstream.clone();
                    links.spawn(async move {
                        let mut server = tokio::net::TcpStream::connect(upstream).await.unwrap();
                        let _ = tokio::io::copy_bidirectional(&mut client, &mut server).await;
                    });
                }
                Some(()) = cuts.recv() => links.abort_all(),
            }
        }
    });
    sim.append(A, b"1");
    let mut native = Native::new(data.path().into());
    open(&mut native, &endpoint, "plant").await;
    assert_eq!(payloads(&events(&mut native, 1).await).len(), 1);
    cut.send(()).unwrap();
    tokio::time::sleep(Duration::from_millis(50)).await;
    sim.append(A, b"2");
    sim.append(B, b"3");
    let got = events(&mut native, 3).await;
    assert!(
        matches!(got.first(), Some(WireEvent::Loss { cause }) if GapCause::from_code(*cause) == Some(GapCause::Disconnected)),
        "{got:?}"
    );
    assert_eq!(
        got.iter()
            .filter(|e| matches!(e, WireEvent::Loss { .. }))
            .count(),
        1
    );
    assert_eq!(
        payloads(&got),
        vec![(A.to_owned(), b"2".to_vec()), (B.to_owned(), b"3".to_vec())]
    );
    close(&mut native).await;
    assert_eq!(sim.acknowledgements(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn settings_channels_and_missing_streams_are_refused() {
    let (_sim, endpoint) = server(10).await;
    let data = tempfile::tempdir().unwrap();
    let mut native = Native::new(data.path().into());
    assert!(matches!(
        open(&mut native, &endpoint, "missing").await,
        SourceResult::Failed {
            reason: SourceFailure::Configuration
        }
    ));
    for (endpoint, stream) in [("user:pass@h:4222", "plant"), (endpoint.as_str(), "a.b")] {
        assert!(matches!(
            native
                .handle(
                    SourceOperation::Validate {
                        settings: draft(endpoint, stream)
                    },
                    ctx()
                )
                .await,
            SourceResult::Failed {
                reason: SourceFailure::Configuration
            }
        ));
    }
    for (subject, encoding) in [("plant.*", "bytes"), ("plant.>", "bytes"), (A, "f64be")] {
        let opened = native
            .handle(
                SourceOperation::Open {
                    resume: None,
                    connection: "nats-in".into(),
                    purpose: SourcePurpose::Collect,
                    settings: draft(&endpoint, "plant"),
                    channels: vec![channel(subject, encoding).unwrap()],
                },
                ctx(),
            )
            .await;
        assert!(
            matches!(
                opened,
                SourceResult::Failed {
                    reason: SourceFailure::Configuration
                }
            ),
            "{subject} {encoding}"
        );
    }
    // Token authentication needs its reference; credentials without it are refused.
    let mut token = draft(&endpoint, "plant");
    token.values.insert("authentication".into(), "token".into());
    assert!(matches!(
        native
            .handle(SourceOperation::Validate { settings: token }, ctx())
            .await,
        SourceResult::Failed {
            reason: SourceFailure::Configuration
        }
    ));
}

#[tokio::test(flavor = "multi_thread")]
async fn consumer_replicas_storage_and_client_name_are_setup_data() {
    let defaults = draft("127.0.0.1:4222", "plant");
    let value = |name: &str| defaults.values.get(name).map(String::as_str);
    assert_eq!(value("client_name"), Some("kyubi-consume-in"));
    assert_eq!(value("consumer_replicas"), Some("1"));
    assert_eq!(value("consumer_storage"), Some("memory"));
    let data = tempfile::tempdir().unwrap();
    let mut native = Native::new(data.path().into());
    for (name, bad) in [
        ("client_name", ""),
        ("consumer_replicas", "6"),
        ("consumer_storage", "disk"),
    ] {
        let mut settings = draft("127.0.0.1:4222", "plant");
        settings.values.insert(name.into(), bad.into());
        assert!(
            matches!(
                native
                    .handle(SourceOperation::Validate { settings }, ctx())
                    .await,
                SourceResult::Failed {
                    reason: SourceFailure::Configuration
                }
            ),
            "{name}={bad}"
        );
    }
    // The defaults reach the consumer the server is asked to create, and so do changes.
    for (replicas, storage, memory) in [("1", "memory", true), ("3", "file", false)] {
        let (sim, endpoint) = server(10).await;
        sim.append(A, b"1");
        let mut settings = draft(&endpoint, "plant");
        settings
            .values
            .insert("consumer_replicas".into(), replicas.into());
        settings
            .values
            .insert("consumer_storage".into(), storage.into());
        settings
            .values
            .insert("client_name".into(), "plant-7 reader".into());
        let data = tempfile::tempdir().unwrap();
        let mut native = Native::new(data.path().into());
        assert!(matches!(
            open_with(&mut native, settings).await,
            SourceResult::Opened { .. }
        ));
        assert_eq!(payloads(&events(&mut native, 1).await).len(), 1);
        let config = sim.last_consumer().unwrap();
        assert_eq!(config["num_replicas"], replicas.parse::<u64>().unwrap());
        assert_eq!(config["mem_storage"], memory);
        close(&mut native).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn fixture_publisher_creates_its_stream_and_keeps_appending() {
    use tokio::io::{AsyncBufReadExt, BufReader};
    let policy = native_nats_in::policy().unwrap();
    let (sim, endpoint) = server(1000).await;
    let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_native-nats-in"))
        .args(["--publish", &endpoint, "5"])
        .stdout(std::process::Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    assert_eq!(lines.next_line().await.unwrap().as_deref(), Some("READY"));
    let data = tempfile::tempdir().unwrap();
    let mut native = Native::new(data.path().into());
    native
        .handle(
            SourceOperation::Open {
                resume: None,
                connection: "nats-in".into(),
                purpose: SourcePurpose::Collect,
                settings: draft(&endpoint, &policy.simulator_stream),
                channels: policy
                    .simulator_subjects
                    .iter()
                    .map(|s| channel(s, "utf8").unwrap())
                    .collect(),
            },
            ctx(),
        )
        .await;
    let got = payloads(&events(&mut native, 6).await);
    assert!(got.len() >= 6, "{got:?}");
    assert_eq!(
        got[0],
        (policy.simulator_subjects[0].clone(), b"1".to_vec())
    );
    assert_eq!(
        got[1],
        (policy.simulator_subjects[1].clone(), b"1".to_vec())
    );
    close(&mut native).await;
    assert_eq!(sim.acknowledgements(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn discovery_lists_the_stream_subjects() {
    let (sim, endpoint) = server(100).await;
    sim.append(A, b"1");
    sim.append(A, b"2");
    sim.append(B, b"3");
    let data = tempfile::tempdir().unwrap();
    let mut native = Native::new(data.path().into());
    native
        .handle(
            SourceOperation::Open {
                resume: None,
                connection: "nats-in".into(),
                purpose: SourcePurpose::Browse,
                settings: draft(&endpoint, "plant"),
                channels: vec![],
            },
            ctx(),
        )
        .await;
    let SourceResult::Browsed {
        channels, complete, ..
    } = native
        .handle(
            SourceOperation::Browse {
                cursor: None,
                limit: 10,
            },
            ctx(),
        )
        .await
    else {
        panic!("browse expected");
    };
    assert!(complete);
    let subjects: Vec<_> = channels.iter().map(|c| c.address.as_str()).collect();
    assert_eq!(subjects, vec![A, B]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stream_in_another_domain_is_read_through_its_prefix_only() {
    let policy = native_nats_in::policy().unwrap();
    let sim = Simulator::new_in(
        "plant",
        &["plant.>".to_owned()],
        1000,
        Domain::parse("hub").unwrap(),
    );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = listener.local_addr().unwrap().to_string();
    let serving = sim.clone();
    tokio::spawn(async move {
        serving
            .serve(listener, &policy, policy.fixture_version.clone())
            .await
    });
    let data = tempfile::tempdir().unwrap();
    sim.append(A, b"1");
    sim.append(B, b"2");
    let in_domain = |domain: &str| {
        let mut settings = draft(&endpoint, "plant");
        settings.values.insert("domain".into(), domain.into());
        settings
    };
    // An invalid domain name is refused before anything is sent.
    assert!(matches!(
        native_from(&data)
            .handle(
                SourceOperation::Validate {
                    settings: in_domain("a.b")
                },
                ctx()
            )
            .await,
        SourceResult::Failed {
            reason: SourceFailure::Configuration
        }
    ));
    // Without the domain the leaf's own JetStream answers nothing for this stream.
    for domain in ["", "leaf"] {
        let mut native = native_from(&data);
        assert!(
            matches!(
                open_with(&mut native, in_domain(domain)).await,
                SourceResult::Failed {
                    reason: SourceFailure::Unreachable
                }
            ),
            "{domain}"
        );
    }
    let mut native = native_from(&data);
    assert!(matches!(
        open_with(&mut native, in_domain("hub")).await,
        SourceResult::Opened {
            link: LinkState::Up
        }
    ));
    let first = payloads(&events(&mut native, 2).await);
    assert_eq!(
        first,
        vec![(A.to_owned(), b"1".to_vec()), (B.to_owned(), b"2".to_vec())]
    );
    sim.append(A, b"3");
    // The earlier batch was explicitly sealed; leave sequence 3 unconfirmed.
    let (last, _) = receive(&mut native, 100).await;
    let SourceResult::Events { events: last, .. } = last else {
        panic!()
    };
    assert_eq!(payloads(&last), vec![(A.to_owned(), b"3".to_vec())]);
    let positions = kyubi_source_position::Positions::new(data.path(), 64);
    assert_eq!(
        positions
            .load("native-nats-in/domain/hub/stream/plant")
            .unwrap()
            .as_deref(),
        Some("2")
    );
    assert_eq!(
        stored(data.path()),
        None,
        "the local stream's position is separate"
    );
    close(&mut native).await;
    // A restart replays after the stored position: "3" repeats, nothing is skipped.
    let mut native = native_from(&data);
    open_resume(&mut native, in_domain("hub"), Some("2".into())).await;
    assert_eq!(
        payloads(&events(&mut native, 1).await),
        vec![(A.to_owned(), b"3".to_vec())]
    );
    close(&mut native).await;
    assert_eq!(sim.acknowledgements(), 0, "nothing is acknowledged");
    assert_eq!(consumers_after_close(&sim).await, 0);
}

/// The close sends a consumer delete; give the simulator a moment to process it
/// (the package bounds its own wait for the reply, so a busy test host can see
/// the reply arrive after close returned).
async fn consumers_after_close(sim: &Simulator) -> usize {
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(2);
    loop {
        let count = sim.consumers();
        if count == 0 || tokio::time::Instant::now() >= deadline {
            return count;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
}

fn native_from(data: &tempfile::TempDir) -> Native {
    Native::new(data.path().into())
}
