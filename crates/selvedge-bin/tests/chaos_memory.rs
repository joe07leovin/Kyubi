//! The delivery queue's memory cap (ADR 0013, "Delivery queue memory").
//!
//! One `opc-plc` device with 5000 counters (2500 changing every second,
//! 2500 every 10 s), sampled on every change, through the recording proxy
//! into the log. With every channel flowing, the consumer stalls for a
//! minute: the source's delivery queue fills, about 165 000 values arrive
//! meanwhile. With a cap of 8 MiB the queue must stay under it, dropping
//! what does not fit as Overflow gaps; then the consumer resumes. Checked:
//! memory growth while stalled within the cap and some slack; Overflow
//! gaps recorded; the chain; on 50 fast and 50 slow nodes, the sawtooth
//! oracle with every violation judged against the wire, every missing
//! value inside a gap.
//!
//! Not in the per-commit gate: about 3 minutes. Run it with
//!
//! ```text
//! cargo test -p selvedge-bin --test chaos_memory -- --ignored --nocapture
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
    ChannelId, EdgeId, LogId, LogReplay as _, PayloadEncoding, Record, RunId, verify,
};
use selvedge_wal::{LogMode, Sealing, WalConfig, WalWriter};
use support::proxy::RecordingProxy;
use tokio::time::Instant;

const PLC: &str = "http://microsoft.com/Opc/OpcPlc/";
const FAST: u32 = 2500;
const SLOW: u32 = 2500;
const SUBSET: u32 = 50;

/// The cap under test, in MiB.
const CAP_MIB: u64 = 8;

/// Growth allowed above the cap while stalled: the proxy's and the test's
/// own records of what went by, and the allocator's slack.
const SLACK_MIB: f64 = 64.0;

/// How long the consumer stalls.
const STALL: Duration = Duration::from_secs(60);

fn edge() -> EdgeId {
    EdgeId::new("edge-test").unwrap()
}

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
async fn a_stalled_consumer_never_grows_the_queue_past_its_cap() {
    support::trace::init();
    let _limit = support::limit::time_limit_of(Duration::from_secs(900));
    let args = [
        format!("--fn={FAST}"),
        "--fr=1".to_owned(),
        format!("--sn={SLOW}"),
        "--sr=10".to_owned(),
    ];
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let Some(plc) = support::opc_plc::private_with(&[], &args) else {
        return;
    };
    let proxy = RecordingProxy::start(plc.addr()).await.unwrap();
    let mut builder = OpcUaDevice::builder("plc", proxy.url())
        .publishing_interval(Duration::from_secs(1))
        .delivery_queue_max_mib(CAP_MIB);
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
        .until(
            Duration::from_secs(120),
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
    tokio::time::sleep(Duration::from_secs(5)).await;

    // The consumer stalls.
    let rss_before = rss_mib();
    pipeline.pause();
    let stalled = Instant::now();
    let mut rss_peak = rss_before;
    while stalled.elapsed() < STALL {
        tokio::time::sleep(Duration::from_secs(2)).await;
        rss_peak = rss_peak.max(rss_mib());
    }
    pipeline.resume();
    tokio::time::sleep(Duration::from_secs(10)).await;
    let (wal, _) = pipeline.shutdown().await;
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
    let subset: Vec<usize> = (0..SUBSET as usize)
        .chain(FAST as usize..(FAST + SUBSET) as usize)
        .collect();
    let (mut values, mut covered, mut missing, mut violations) = (0, 0, 0, 0);
    for &i in &subset {
        let handle = u32::try_from(i).unwrap() + 1;
        let report =
            Sawtooth::counter().check(ids[i], envelopes.iter().map(|e| (e.id(), e.record())));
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
        values += report.values;
        covered += report.covered_jumps;
        missing += report.missing;
        violations += report.violations.len();
    }

    let growth = rss_peak - rss_before;
    eprintln!("--- 5000 tags, consumer stalled {STALL:?}, cap {CAP_MIB} MiB ---");
    eprintln!(
        "memory     | {rss_before:.0} MiB before the stall, {rss_peak:.0} MiB peak during it: +{growth:.0} MiB"
    );
    eprintln!("gaps       | {gaps:?}");
    eprintln!(
        "oracle     | {} nodes: {values} values, {covered} covered jumps ({missing} values missing), {violations} violations",
        subset.len()
    );
    assert!(
        growth <= CAP_MIB as f64 + SLACK_MIB,
        "memory grew {growth:.0} MiB while stalled, cap {CAP_MIB} MiB"
    );
    assert!(
        gaps.get("Overflow").copied().unwrap_or(0) > 0,
        "no Overflow gap: {gaps:?}"
    );
    assert!(covered > 0, "the stall should leave covered jumps");
    assert!(alarms.alarms().is_empty(), "{:?}", alarms.alarms());
}
