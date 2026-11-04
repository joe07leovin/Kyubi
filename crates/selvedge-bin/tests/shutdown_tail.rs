//! Shutdown leaves no silent tail (ADR 0013, "Shutdown tail").
//!
//! A fast signal (`opc-plc`'s `FastUInt1`, a counter rising every 10 ms,
//! sampled on every change) → the OPC UA source → `WalWriter`, through the
//! recording proxy. Shut down mid-stream: everything received until the
//! session is closed is sealed, and each channel's log ends with a closing
//! gap from its last value. Every value the server handed to the client is
//! then in the log, inside a gap-covered jump, or after the last reading
//! under the closing gap; the sawtooth oracle and the wire agree.
//!
//! Needs Docker (a container of its own, for the fast node's rate).

// Test-only file: a failed fixture or Docker step should fail the test.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "../../selvedge-connectors/tests/support/mod.rs"]
mod support;

mod common;

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use common::chaos::{against_wire, closed_after_last, context, covered_by_gap, readings, value};
use common::{Pipeline, replay_all};
use selvedge_connectors::SystemClock;
use selvedge_connectors::opcua::{OpcUaDevice, OpcUaSource};
use selvedge_core::testing::RecordingAlarms;
use selvedge_core::testing::sawtooth::Sawtooth;
use selvedge_core::{
    EdgeId, GapCause, LogId, LogReplay as _, PayloadEncoding, Record, RunId, verify,
};
use selvedge_wal::{LogMode, Sealing, WalConfig, WalWriter};
use support::proxy::RecordingProxy;

const FAST: &str = "nsu=http://microsoft.com/Opc/OpcPlc/;s=FastUInt1";

fn edge() -> EdgeId {
    EdgeId::new("edge-test").unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn shutdown_mid_stream_seals_everything_received_and_closes_with_a_gap() {
    let _limit = support::limit::time_limit();
    let Some(plc) = support::opc_plc::private_with(&[], &["--fn=1", "--vfr=10"]) else {
        return;
    };
    let proxy = RecordingProxy::start(plc.addr()).await.unwrap();
    let device = OpcUaDevice::builder("plc", proxy.url())
        .publishing_interval(Duration::from_millis(500))
        .channel_every(FAST, PayloadEncoding::U32Be, Duration::ZERO)
        .build()
        .unwrap();
    let fast = device.channels[0].source_channel(&device.id).id();

    let dir = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let alarms = RecordingAlarms::new();
    let log = LogId::raw(edge());
    let config = || {
        WalConfig::builder(
            dir.path(),
            log.clone(),
            LogMode::Sealing,
            Arc::new(alarms.clone()),
        )
        .build()
        .unwrap()
    };
    let wal = WalWriter::<Sealing>::open(config()).await.unwrap();
    let source = OpcUaSource::new(
        device,
        edge(),
        RunId::new(1),
        Arc::new(SystemClock::new()),
        Arc::new(alarms.clone()),
    );
    let pipeline = Pipeline::start(source, wal).await;
    pipeline
        .until(Duration::from_secs(20), "fast values", |records| {
            readings(records, fast).count() >= 500
        })
        .await;
    // Mid-stream: values are arriving every 10 ms.
    let (wal, _) = pipeline.shutdown().await;
    let head = wal.head();
    wal.close().await.unwrap();

    let reopened = WalWriter::<Sealing>::open(config()).await.unwrap();
    let envelopes = replay_all(&reopened).await;
    reopened.close().await.unwrap();
    assert_eq!(verify(&log, &envelopes).unwrap(), head);
    let records: Vec<Record> = envelopes.iter().map(|e| e.record().clone()).collect();

    // The log ends with the closing gap, from the last value.
    assert!(closed_after_last(&records, fast), "no closing gap");
    let Some(Record::DataGap(closing)) = records.last() else {
        panic!("the log does not end with a gap");
    };
    assert_eq!(closing.cause, GapCause::Downtime);
    let last = readings(&records, fast).last().unwrap();
    assert_eq!(closing.last_seen, last.t_wall);

    // The oracle and the wire.
    let report = Sawtooth::counter().check(fast, envelopes.iter().map(|e| (e.id(), e.record())));
    let wire: Vec<_> = proxy
        .wire_values()
        .into_iter()
        .filter(|w| w.client_handle == 1)
        .collect();
    let judged = against_wire(&envelopes, &wire, &report);
    eprintln!("{report}{judged}");
    eprint!("{}", context(&envelopes, &report));
    judged.assert_none_lost_or_unexplained();

    // Every value handed to the client: in the log, in a covered jump, or
    // after the last reading, under the closing gap.
    let logged: HashSet<i128> = readings(&records, fast).map(value).collect();
    let last_value = value(last);
    let mut after_last = 0;
    for v in wire.iter().filter_map(|w| w.as_u32().map(i128::from)) {
        if v > last_value {
            after_last += 1;
        } else if !logged.contains(&v) {
            assert!(covered_by_gap(&records, fast, v), "{v}: lost silently");
        }
    }
    eprintln!(
        "{} values stored; {after_last} reached the client after the last one, under the closing gap",
        report.values
    );
    assert!(alarms.alarms().is_empty(), "{:?}", alarms.alarms());
}

/// No Docker: a real TCP peer accepts but never speaks OPC UA. The source
/// emits outage evidence, stops during a retry, and its sealed tail verifies.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn shutdown_with_a_black_hole_peer_seals_and_verifies_the_tail() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let device = OpcUaDevice::builder(
        "plc",
        format!("opc.tcp://{}", listener.local_addr().unwrap()),
    )
    .timeouts(
        Duration::from_millis(200),
        Duration::from_secs(30),
        Duration::from_secs(30),
    )
    .session_close_timeout(Duration::from_millis(100))
    .channel_every(FAST, PayloadEncoding::U32Be, Duration::ZERO)
    .build()
    .unwrap();
    let peer = tokio::spawn(async move {
        let mut sockets = Vec::new();
        loop {
            sockets.push(listener.accept().await.unwrap().0);
        }
    });
    let dir = tempfile::tempdir().unwrap();
    let alarms = RecordingAlarms::new();
    let log = LogId::raw(edge());
    let config = || {
        WalConfig::builder(
            dir.path(),
            log.clone(),
            LogMode::Sealing,
            Arc::new(alarms.clone()),
        )
        .build()
        .unwrap()
    };
    let wal = WalWriter::<Sealing>::open(config()).await.unwrap();
    let source = OpcUaSource::new(
        device,
        edge(),
        RunId::new(1),
        Arc::new(SystemClock::new()),
        Arc::new(alarms.clone()),
    );
    let pipeline = Pipeline::start(source, wal).await;
    pipeline
        .until(Duration::from_secs(3), "outage evidence", |r| !r.is_empty())
        .await;
    let began = tokio::time::Instant::now();
    let (wal, received) = pipeline.shutdown().await;
    let head = wal.head();
    wal.close().await.unwrap();
    assert!(began.elapsed() < Duration::from_secs(2));
    let reopened = WalWriter::<Sealing>::open(config()).await.unwrap();
    let sealed = replay_all(&reopened).await;
    assert_eq!(verify(&log, &sealed).unwrap(), head);
    assert_eq!(
        sealed
            .iter()
            .map(|e| e.record().clone())
            .collect::<Vec<_>>(),
        received
    );
    assert!(!sealed.is_empty());
    reopened.close().await.unwrap();
    peer.abort();
}
