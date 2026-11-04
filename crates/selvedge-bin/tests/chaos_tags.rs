//! Chaos: thousands of tags (ADR 0013, M2b step 9).
//!
//! One `opc-plc` device with 5000 counters at two rates: 2500 fast nodes
//! changing every second, 2500 slow ones every 10 s, all sampled on every
//! change, published every second, through the recording proxy into the
//! log (sealed in batches, as M4 will). Measured: browse time and size,
//! time until every channel has a value (session, subscription, monitored
//! items, first publish), sealing rate, the process's memory. Checked: the
//! chain; on a subset of 50 fast and 50 slow nodes, the sawtooth oracle
//! with every violation judged against the wire; no silent loss.
//!
//! Not in the per-commit gate: about 3 minutes. Run it with
//!
//! ```text
//! cargo test -p selvedge-bin --test chaos_tags -- --ignored --nocapture
//! ```
//!
//! Needs Docker.

// Test-only file: a failed fixture or Docker step should fail the test.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "../../selvedge-connectors/tests/support/mod.rs"]
mod support;

mod common;

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use common::chaos::{against_wire, context};
use common::{Pipeline, replay_all};
use selvedge_connectors::SystemClock;
use selvedge_connectors::opcua::{OpcUaDevice, OpcUaSource};
use selvedge_core::testing::RecordingAlarms;
use selvedge_core::testing::sawtooth::Sawtooth;
use selvedge_core::{
    ChannelId, EdgeId, LogId, LogReplay as _, PayloadEncoding, Record, RunId, Source as _, verify,
};
use selvedge_wal::{LogMode, Sealing, WalConfig, WalWriter};
use support::proxy::RecordingProxy;
use tokio::time::Instant;

const PLC: &str = "http://microsoft.com/Opc/OpcPlc/";

/// Nodes of each kind, and how often they change, in seconds.
const FAST: u32 = 2500;
const FAST_RATE_S: u32 = 1;
const SLOW: u32 = 2500;
const SLOW_RATE_S: u32 = 10;

/// Nodes of each kind the oracle checks.
const SUBSET: u32 = 50;

/// How long to read once every channel has a value.
const RUN: Duration = Duration::from_secs(60);

fn edge() -> EdgeId {
    EdgeId::new("edge-test").unwrap()
}

/// This process's resident memory, in MiB.
fn rss_mib() -> f64 {
    let out = std::process::Command::new("ps")
        .args(["-o", "rss=", "-p", &std::process::id().to_string()])
        .output()
        .unwrap();
    let kib: f64 = String::from_utf8_lossy(&out.stdout)
        .trim()
        .parse()
        .unwrap_or(0.0);
    kib / 1024.0
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "chaos, about 3 minutes: run with --ignored (ADR 0013)"]
async fn five_thousand_tags_on_one_device_are_stored_without_silent_loss() {
    support::trace::init();
    let _limit = support::limit::time_limit_of(Duration::from_secs(900));
    let args = [
        format!("--fn={FAST}"),
        format!("--fr={FAST_RATE_S}"),
        format!("--sn={SLOW}"),
        format!("--sr={SLOW_RATE_S}"),
    ];
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let Some(plc) = support::opc_plc::private_with(&[], &args) else {
        return;
    };
    let rss_start = rss_mib();
    let proxy = RecordingProxy::start(plc.addr()).await.unwrap();
    let mut builder = OpcUaDevice::builder("plc", proxy.url())
        .publishing_interval(Duration::from_secs(1))
        .browse_limits(10, 50_000);
    let mut names = Vec::new();
    for n in 1..=FAST {
        names.push(format!("FastUInt{n}"));
    }
    for n in 1..=SLOW {
        names.push(format!("SlowUInt{n}"));
    }
    for name in &names {
        builder = builder.channel_every(
            format!("nsu={PLC};s={name}"),
            PayloadEncoding::U32Be,
            Duration::ZERO,
        );
    }
    let device = builder.build().unwrap();
    let ids: Vec<ChannelId> = device
        .channels
        .iter()
        .map(|c| c.source_channel(&device.id).id())
        .collect();
    eprintln!(
        "{} channels; server queue {} each; delivery queue {} to start",
        ids.len(),
        device.channels[0].queue_size,
        device.initial_delivery_queue_size()
    );

    let alarms = RecordingAlarms::new();
    // Browsing the whole device, with its own short session.
    let mut browser = OpcUaSource::new(
        device.clone(),
        edge(),
        RunId::new(1),
        Arc::new(SystemClock::new()),
        Arc::new(alarms.clone()),
    );
    let browsing = Instant::now();
    let found = browser.browse().await.unwrap();
    let browse_time = browsing.elapsed();
    eprintln!("browse: {} variables in {browse_time:?}", found.len());

    let dir = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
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
    let starting = Instant::now();
    let pipeline = Pipeline::start(source, wal).await;
    pipeline
        .until(
            Duration::from_secs(300),
            "a value from every channel",
            |records| {
                let seen: HashSet<ChannelId> = records
                    .iter()
                    .filter_map(|r| match r {
                        Record::RawPayload(reading) => Some(reading.channel.id()),
                        _ => None,
                    })
                    .collect();
                ids.iter().all(|id| seen.contains(id))
            },
        )
        .await;
    let first_values = starting.elapsed();
    let rss_subscribed = rss_mib();
    eprintln!(
        "a value from every channel {first_values:?} after starting; memory {rss_subscribed:.0} MiB"
    );

    let sealed_before = pipeline.stored().len();
    let reading_from = Instant::now();
    let mut rss_peak = rss_subscribed;
    while reading_from.elapsed() < RUN {
        tokio::time::sleep(Duration::from_secs(5)).await;
        rss_peak = rss_peak.max(rss_mib());
    }
    let sealed_per_s =
        (pipeline.stored().len() - sealed_before) as f64 / reading_from.elapsed().as_secs_f64();
    let stopping = Instant::now();
    let (wal, _) = pipeline.shutdown().await;
    let stop_time = stopping.elapsed();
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

    // The subset: the first 50 of each kind. Client handles follow the
    // channel order, from 1.
    let wire_all = proxy.wire_values();
    let subset: Vec<usize> = (0..SUBSET as usize)
        .chain(FAST as usize..(FAST + SUBSET) as usize)
        .collect();
    let mut checked_values = 0;
    let mut violations = 0;
    let mut server_skips = 0;
    for &i in &subset {
        let id = ids[i];
        let handle = u32::try_from(i).unwrap() + 1;
        let report = Sawtooth::counter().check(id, envelopes.iter().map(|e| (e.id(), e.record())));
        let wire: Vec<_> = wire_all
            .iter()
            .filter(|w| w.client_handle == handle)
            .cloned()
            .collect();
        let judged = against_wire(&envelopes, &wire, &report);
        if !report.is_clean() {
            eprintln!("{}: {report}{judged}", names[i]);
            eprint!("{}", context(&envelopes, &report));
        }
        judged.assert_none_lost_or_unexplained();
        checked_values += report.values;
        violations += report.violations.len();
        server_skips += judged.server_skips.len();
    }
    // Readings per channel, in one pass (a channel's id is a hash).
    let mut counts: std::collections::HashMap<ChannelId, usize> = std::collections::HashMap::new();
    for r in &records {
        if let Record::RawPayload(reading) = r {
            *counts.entry(reading.channel.id()).or_default() += 1;
        }
    }
    let per_kind = |from: usize, to: usize| -> usize {
        ids[from..to]
            .iter()
            .map(|id| counts.get(id).copied().unwrap_or(0))
            .sum()
    };
    let silent: Vec<&str> = ids
        .iter()
        .zip(&names)
        .filter(|(id, _)| !counts.contains_key(id))
        .map(|(_, name)| name.as_str())
        .collect();

    eprintln!("--- {} tags on one device ---", ids.len());
    eprintln!(
        "browse                 | {} variables in {browse_time:.1?}",
        found.len()
    );
    eprintln!("a value from every one | {first_values:.1?} after starting");
    eprintln!("sealed                 | {sealed_per_s:.0} records/s (batched)");
    eprintln!(
        "stored                 | {} readings: {} fast, {} slow",
        per_kind(0, ids.len()),
        per_kind(0, FAST as usize),
        per_kind(FAST as usize, ids.len())
    );
    eprintln!(
        "memory                 | {rss_start:.0} MiB at start, {rss_subscribed:.0} subscribed, {rss_peak:.0} peak"
    );
    eprintln!("stopping               | {stop_time:.1?}");
    eprintln!("gaps                   | {gaps:?}");
    eprintln!(
        "oracle (subset of {})  | {checked_values} values, {violations} violations, {server_skips} server skips; {} multi-chunk responses not read",
        subset.len(),
        proxy.multi_chunk_responses()
    );
    assert!(
        silent.is_empty(),
        "channels with no value at all: {silent:?}"
    );
    assert!(alarms.alarms().is_empty(), "{:?}", alarms.alarms());
}
