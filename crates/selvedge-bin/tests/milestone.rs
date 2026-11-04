//! The M2 milestone (README §10, ADR 0008): readings from an OPC UA server
//! land in the log, with gaps for every outage.
//!
//! `opc-plc` → the OPC UA connector → `WalWriter`, through the recording
//! proxy, which cuts the network for 3.5 s. Every reading and gap the
//! connector hands over is sealed in the log before the next is taken
//! (store first); after the log is closed and opened again, replay returns
//! exactly those records and the hash chain verifies. The reconnect delay
//! after the cut is measured and bounded.
//!
//! Only `selvedge-bin` may depend on both the connectors and the WAL, so
//! the test lives here. It reuses the connector crate's test support
//! (`opc-plc` in Docker, the proxy); it needs Docker, see
//! `support/opc_plc.rs` there.
//!
//! A variant against Prosys Simulation Server is `#[ignore]`d: run it with
//! `PROSYS_URL` set (ADR 0008, "Testing").

// Test-only file: a failed fixture or Docker step should fail the test.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "../../selvedge-connectors/tests/support/mod.rs"]
mod support;

mod common;

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use common::{Pipeline, replay_all};
use selvedge_connectors::opcua::{OpcUaDevice, OpcUaSource};
use selvedge_connectors::{Clock as _, SystemClock};
use selvedge_core::testing::RecordingAlarms;
use selvedge_core::{
    ChannelId, EdgeId, GapCause, LogId, LogReplay as _, PayloadEncoding, Record, RunId,
    TimestampMs, verify,
};
use selvedge_wal::{LogMode, Sealing, WalConfig, WalWriter};
use support::proxy::RecordingProxy;
use tokio::time::Instant;

const PLC: &str = "http://microsoft.com/Opc/OpcPlc/";

/// Prosys Simulation Server's simulation namespace.
const PROSYS: &str = "http://www.prosysopc.com/OPCUA/SimulationNodes/";

/// How long the network is cut.
const CUT: Duration = Duration::from_millis(3_500);

/// The reconnect backoff the device is configured with: 200 ms doubling to
/// 1 s, with up to 50 % jitter.
const BACKOFF: (Duration, Duration) = (Duration::from_millis(200), Duration::from_secs(1));

/// The longest the connector may take, after the network is back, to hand
/// over a reading from every channel. The next connect attempt comes at
/// most the largest backoff plus its jitter (1.5 s) after the last failed
/// one; reconnecting, reactivating and the next publish take well under a
/// second. Measured on macOS: 0.3 s to 1.5 s (ADR 0008, "As built (M2 step
/// 12)").
const RECONNECT_BOUND: Duration = Duration::from_secs(3);

fn edge() -> EdgeId {
    EdgeId::new("edge-test").unwrap()
}

fn now() -> TimestampMs {
    SystemClock::new().wall()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn readings_and_gaps_from_opc_plc_are_sealed_and_replay_verifies() {
    let _limit = support::limit::time_limit();
    let Some(plc) = support::opc_plc::shared() else {
        return;
    };
    milestone(
        plc.addr(),
        "",
        &[
            (format!("nsu={PLC};s=StepUp"), PayloadEncoding::U32Be),
            (
                format!("nsu={PLC};s=RandomSignedInt32"),
                PayloadEncoding::I32Be,
            ),
        ],
    )
    .await;
}

/// The same milestone against Prosys Simulation Server, which must offer
/// security `None` and its default simulation nodes (Counter, Random).
/// `PROSYS_URL` is its endpoint, for example
/// `opc.tcp://localhost:53530/OPCUA/SimulationServer`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "manual: needs Prosys Simulation Server; set PROSYS_URL"]
async fn readings_and_gaps_from_prosys_are_sealed_and_replay_verifies() {
    let _limit = support::limit::time_limit();
    let Ok(url) = std::env::var("PROSYS_URL") else {
        eprintln!("PROSYS_URL is not set: nothing to run against");
        return;
    };
    let rest = url
        .strip_prefix("opc.tcp://")
        .unwrap_or_else(|| panic!("PROSYS_URL {url:?} is not an opc.tcp:// URL"));
    let (authority, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let upstream = tokio::net::lookup_host(authority)
        .await
        .unwrap()
        .next()
        .unwrap_or_else(|| panic!("{authority} does not resolve"));
    milestone(
        upstream,
        path,
        &[
            (format!("nsu={PROSYS};s=Counter"), PayloadEncoding::I32Be),
            (format!("nsu={PROSYS};s=Random"), PayloadEncoding::F64Be),
        ],
    )
    .await;
}

/// Runs the server at `upstream` (endpoint path `path`) through the proxy
/// into a fresh log, with `channels`; cuts the network once; then replays
/// and verifies the log.
async fn milestone(upstream: SocketAddr, path: &str, channels: &[(String, PayloadEncoding)]) {
    let proxy = RecordingProxy::start(upstream).await.unwrap();
    let mut builder = OpcUaDevice::builder("plc", format!("{}{path}", proxy.url()))
        .publishing_interval(Duration::from_millis(250))
        .reconnect(BACKOFF.0, BACKOFF.1)
        .gap_heartbeat_secs(1)
        .timeouts(
            Duration::from_secs(10),
            Duration::from_secs(10),
            Duration::from_secs(5),
        );
    for (node, encoding) in channels {
        builder = builder.channel(node.as_str(), *encoding);
    }
    let device = builder.build().unwrap();
    let ids: Vec<ChannelId> = device
        .channels
        .iter()
        .map(|c| c.source_channel(&device.id).id())
        .collect();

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
    let connector = OpcUaSource::new(
        device,
        edge(),
        RunId::new(1),
        Arc::new(SystemClock::new()),
        Arc::new(alarms.clone()),
    );
    let pipeline = Pipeline::start(connector, wal).await;

    pipeline
        .until(Duration::from_secs(20), "readings", |records| {
            ids.iter().all(|id| readings(records, *id).len() >= 3)
        })
        .await;

    let cut_at = now();
    proxy.cut();
    tokio::time::sleep(CUT).await;
    proxy.restore();
    let restored_at = now();
    let restored = Instant::now();
    pipeline
        .until(
            Duration::from_secs(30),
            "readings after the cut",
            |records| {
                ids.iter().all(|id| {
                    readings(records, *id)
                        .iter()
                        .any(|t_wall| *t_wall > restored_at)
                })
            },
        )
        .await;
    let reconnect = restored.elapsed();
    eprintln!("reconnect delay after a {CUT:?} cut: {reconnect:?} until every channel read");

    let (wal, stored) = pipeline.shutdown().await;
    let head = wal.head();
    wal.close().await.unwrap();

    // Outages became gaps: for each channel, a Disconnected gap detected
    // during the cut, and readings before and after it.
    for id in &ids {
        let gaps: Vec<_> = stored
            .iter()
            .filter_map(|r| match r {
                Record::DataGap(g)
                    if g.channel == *id
                        && g.cause == GapCause::Disconnected
                        && g.detected_at >= cut_at =>
                {
                    Some(g)
                }
                _ => None,
            })
            .collect();
        assert!(!gaps.is_empty(), "{id:?}: no Disconnected gap in the log");
        assert!(readings(&stored, *id).iter().any(|t| *t < cut_at));
        assert!(readings(&stored, *id).iter().any(|t| *t > restored_at));
    }
    assert!(
        reconnect <= RECONNECT_BOUND,
        "every channel read {reconnect:?} after the network was back; at most \
         {RECONNECT_BOUND:?} expected"
    );
    assert!(alarms.alarms().is_empty(), "{:?}", alarms.alarms());

    // Opened again, the log replays exactly what was stored, in order, and
    // its chain verifies from genesis to the head the writer published.
    let reopened = WalWriter::<Sealing>::open(config()).await.unwrap();
    let envelopes = replay_all(&reopened).await;
    assert_eq!(verify(&log, &envelopes).unwrap(), head);
    assert_eq!(reopened.head(), head);
    let replayed: Vec<Record> = envelopes.iter().map(|e| e.record().clone()).collect();
    assert_eq!(replayed.len(), stored.len());
    assert!(
        replayed == stored,
        "the replayed records differ from the stored ones"
    );
    reopened.close().await.unwrap();
}

/// The receive times of `channel`'s readings among `records`.
fn readings(records: &[Record], channel: ChannelId) -> Vec<TimestampMs> {
    records
        .iter()
        .filter_map(|r| match r {
            Record::RawPayload(reading) if reading.channel.id() == channel => Some(reading.t_wall),
            _ => None,
        })
        .collect()
}
