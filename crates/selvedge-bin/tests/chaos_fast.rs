//! Chaos: a fast signal (ADR 0013, M2b step 8).
//!
//! `opc-plc` with four fast nodes (`FastUInt1` to `FastUInt4`), each a
//! counter rising by one every 10 ms: 400 values a second, sampled on every
//! change, published every 500 ms (about 200 values per publish), through
//! the recording proxy into the log, each event sealed and synced before
//! the next. Two phases, each its own session and log:
//!
//! - **A, default sizing:** server queues sized to the dead-session bound
//!   (200 each), the delivery queue from the server's revised rates. Every
//!   value should be stored.
//! - **B, a server queue too small:** `queue_size = 10` against about 50
//!   values per node per publish. The server must discard, and say so: each
//!   loss an `Overflow` gap.
//!
//! In both: per node, the sawtooth oracle over the replayed log, every
//! violation judged against the wire. Never a silent loss: every missing
//! value inside a gap, or never sent by the server. Prints throughput and
//! what each queue did.
//!
//! Not in the per-commit gate: about 3 minutes. Run it with
//!
//! ```text
//! cargo test -p selvedge-bin --test chaos_fast -- --ignored --nocapture
//! ```
//!
//! Needs Docker.

// Test-only file: a failed fixture or Docker step should fail the test.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "../../selvedge-connectors/tests/support/mod.rs"]
mod support;

mod common;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use common::chaos::{against_wire, closed_after_last, context, covered_by_gap, readings, value};
use common::{Pipeline, replay_all};
use selvedge_connectors::SystemClock;
use selvedge_connectors::opcua::{OpcUaDevice, OpcUaSource};
use selvedge_core::testing::RecordingAlarms;
use selvedge_core::testing::sawtooth::Sawtooth;
use selvedge_core::{EdgeId, LogId, LogReplay as _, PayloadEncoding, Record, RunId, verify};
use selvedge_wal::{LogMode, Sealing, WalConfig, WalWriter};
use support::proxy::RecordingProxy;
use tokio::time::Instant;

const PLC: &str = "http://microsoft.com/Opc/OpcPlc/";

/// Fast nodes, and how often they change.
const NODES: u32 = 4;
const RATE_MS: u32 = 10;

/// How long each phase reads.
const PHASE: Duration = Duration::from_secs(60);

fn edge() -> EdgeId {
    EdgeId::new("edge-test").unwrap()
}

/// What one phase found, per node and in all.
struct Phase {
    name: &'static str,
    stored: usize,
    seconds: f64,
    overflow_gaps: usize,
    other_gaps: usize,
    covered_missing: usize,
    server_skips: usize,
    /// Values handed to the client that our full delivery queue dropped.
    delivery_dropped: usize,
    /// Values that reached the client after the last reading, at shutdown.
    after_last: usize,
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "chaos, about 3 minutes: run with --ignored (ADR 0013)"]
async fn a_fast_signal_is_stored_or_its_losses_are_overflow_gaps() {
    support::trace::init();
    let _limit = support::limit::time_limit_of(Duration::from_secs(600));
    let fast_nodes = format!("--fn={NODES}");
    let very_fast = format!("--vfr={RATE_MS}");
    let Some(plc) = support::opc_plc::private_with(&[], &[&fast_nodes, &very_fast]) else {
        return;
    };
    let a = phase(&plc, "A, default sizing", None).await;
    let b = phase(&plc, "B, queue_size 10", Some(10)).await;

    eprintln!(
        "phase              | stored | values/s | Overflow gaps | values in covered jumps | dropped by our queue | after the last reading | other gaps | server skips"
    );
    for p in [&a, &b] {
        eprintln!(
            "{:<18} | {:>6} | {:>8.0} | {:>13} | {:>23} | {:>20} | {:>22} | {:>10} | {:>12}",
            p.name,
            p.stored,
            p.stored as f64 / p.seconds,
            p.overflow_gaps,
            p.covered_missing,
            p.delivery_dropped,
            p.after_last,
            p.other_gaps,
            p.server_skips
        );
    }
    assert_eq!(
        a.other_gaps + b.other_gaps,
        0,
        "only Overflow gaps, and the closing Downtime gaps, expected"
    );
    assert!(b.overflow_gaps > 0, "a 10-value queue must overflow");
}

/// Reads the fast nodes for [`PHASE`] with `queue_size` (default sizing if
/// `None`), then checks the replayed log node by node.
async fn phase(
    plc: &support::opc_plc::OpcPlc,
    name: &'static str,
    queue_size: Option<u32>,
) -> Phase {
    let proxy = RecordingProxy::start(plc.addr()).await.unwrap();
    let mut builder =
        OpcUaDevice::builder("plc", proxy.url()).publishing_interval(Duration::from_millis(500));
    for n in 1..=NODES {
        let node = format!("nsu={PLC};s=FastUInt{n}");
        builder = match queue_size {
            Some(q) => builder.channel_sampled(node, PayloadEncoding::U32Be, Duration::ZERO, q),
            None => builder.channel_every(node, PayloadEncoding::U32Be, Duration::ZERO),
        };
    }
    let device = builder.build().unwrap();
    let ids: Vec<_> = device
        .channels
        .iter()
        .map(|c| c.source_channel(&device.id).id())
        .collect();
    eprintln!(
        "{name}: server queue {} per node, delivery queue {}",
        device.channels[0].queue_size,
        device.initial_delivery_queue_size()
    );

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
            ids.iter().all(|id| readings(records, *id).count() >= 10)
        })
        .await;
    let started = Instant::now();
    let sealed_before = pipeline.stored().len();
    tokio::time::sleep(PHASE).await;
    let seconds = started.elapsed().as_secs_f64();
    let sealed_per_s = (pipeline.stored().len() - sealed_before) as f64 / seconds;
    let stopping = Instant::now();
    let (wal, _) = pipeline.shutdown().await;
    let drain_s = stopping.elapsed().as_secs_f64();
    eprintln!(
        "{name}: log sealed {sealed_per_s:.0} records/s (batched, one sync per batch); the backlog took {drain_s:.1} s to seal after stopping"
    );
    let head = wal.head();
    wal.close().await.unwrap();

    let reopened = WalWriter::<Sealing>::open(config()).await.unwrap();
    let envelopes = replay_all(&reopened).await;
    reopened.close().await.unwrap();
    assert_eq!(verify(&log, &envelopes).unwrap(), head);
    let records: Vec<Record> = envelopes.iter().map(|e| e.record().clone()).collect();

    let mut gaps: BTreeMap<String, usize> = BTreeMap::new();
    for r in &records {
        if let Record::DataGap(g) = r {
            *gaps.entry(format!("{:?}", g.cause)).or_default() += 1;
        }
    }
    let wire_all = proxy.wire_values();
    let mut stored = 0;
    let mut covered_missing = 0;
    let mut server_skips = 0;
    let mut delivery_dropped = 0;
    let mut after_last = 0;
    for (handle, id) in (1u32..).zip(&ids) {
        let report = Sawtooth::counter().check(*id, envelopes.iter().map(|e| (e.id(), e.record())));
        let wire: Vec<_> = wire_all
            .iter()
            .filter(|w| w.client_handle == handle)
            .cloned()
            .collect();
        let judged = against_wire(&envelopes, &wire, &report);
        eprintln!("{name}, FastUInt{handle}: {report}{judged}");
        eprint!("{}", context(&envelopes, &report));
        judged.assert_none_lost_or_unexplained();
        stored += report.values;
        covered_missing += report.missing;
        server_skips += judged.server_skips.len();
        // What was handed to the client but is not in the log was dropped
        // by our own full delivery queue: each such value inside a gap.
        let logged: std::collections::HashSet<i128> = readings(&records, *id).map(value).collect();
        let last = logged.iter().max().copied().unwrap_or_default();
        let mut dropped_by_us = 0;
        for w in &wire {
            let Some(v) = w.as_u32().map(i128::from) else {
                continue;
            };
            if v > last {
                // After the channel's last reading: under its closing gap.
                assert!(
                    closed_after_last(&records, *id),
                    "FastUInt{handle}: {v} after the last reading, and no closing gap"
                );
                after_last += 1;
            } else if !logged.contains(&v) {
                dropped_by_us += 1;
                assert!(
                    covered_by_gap(&records, *id, v),
                    "FastUInt{handle}: {v} handed to the client, not in the log, no gap covers it"
                );
            }
        }
        delivery_dropped += dropped_by_us;
        assert!(
            report.values + dropped_by_us + after_last_node(&wire, last) >= wire.len(),
            "FastUInt{handle}: wire and log differ"
        );
    }
    eprintln!(
        "{name}: gaps {gaps:?}; {} multi-chunk responses not read",
        proxy.multi_chunk_responses()
    );
    assert_eq!(proxy.multi_chunk_responses(), 0, "every response read");
    assert!(alarms.alarms().is_empty(), "{:?}", alarms.alarms());
    Phase {
        name,
        stored,
        seconds,
        overflow_gaps: gaps.get("Overflow").copied().unwrap_or(0),
        other_gaps: gaps
            .iter()
            // Overflow, and the closing Downtime gap per node at shutdown.
            .filter(|(k, _)| k.as_str() != "Overflow" && k.as_str() != "Downtime")
            .map(|(_, v)| v)
            .sum(),
        covered_missing,
        server_skips,
        delivery_dropped,
        after_last,
    }
}

/// Values of one channel on the wire after its last logged value.
fn after_last_node(wire: &[support::proxy::WireValue], last: i128) -> usize {
    wire.iter()
        .filter(|w| w.as_u32().is_some_and(|v| i128::from(v) > last))
        .count()
}
