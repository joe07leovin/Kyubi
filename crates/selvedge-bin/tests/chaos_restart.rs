//! Chaos: server restarts only, with the wire as witness (ADR 0013).
//!
//! `opc-plc`'s `StepUp`, sampled on every change, → the OPC UA source →
//! `WalWriter`, through the recording proxy, which also reads every value
//! in the server's `PublishResponse`s (security `None`). The server is
//! stopped and started again at random, at least 50 times. After the run
//! the sawtooth oracle (resets allowed after a gap) checks the replayed
//! log, and every violation is compared with the wire:
//!
//! - a missing value the server never sent is the server's skip;
//! - a missing value that was on the wire but is not in the log is a
//!   Selvedge bug.
//!
//! Not in the per-commit gate: about 12 minutes for 50 restarts. Run it
//! with
//!
//! ```text
//! cargo test -p selvedge-bin --test chaos_restart -- --ignored --nocapture
//! ```
//!
//! `CHAOS_SEED` replays a run; `CHAOS_CYCLES` sets the number of restarts,
//! 50 by default. Needs Docker.

// Test-only file: a failed fixture or Docker step should fail the test.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "../../selvedge-connectors/tests/support/mod.rs"]
mod support;

mod common;

use std::sync::Arc;
use std::time::Duration;

use common::chaos::{against_wire, context, outage, readings, seeded};
use common::{Pipeline, replay_all};
use rand::Rng;
use selvedge_connectors::opcua::{OpcUaDevice, OpcUaSource};
use selvedge_connectors::{Clock as _, SystemClock};
use selvedge_core::testing::RecordingAlarms;
use selvedge_core::testing::sawtooth::{Resets, Sawtooth};
use selvedge_core::{
    EdgeId, GapCause, LogId, LogReplay as _, PayloadEncoding, Record, RunId, TimestampMs, verify,
};
use selvedge_wal::{LogMode, Sealing, WalConfig, WalWriter};
use support::proxy::{RecordingProxy, WireValue};
use tokio::time::Instant;

const STEP_UP: &str = "nsu=http://microsoft.com/Opc/OpcPlc/;s=StepUp";

/// How long the server stays stopped, in milliseconds.
const STOPPED_MS: (u64, u64) = (1_000, 5_000);

/// Time with the server up between restarts, in milliseconds.
const CALM_MS: (u64, u64) = (2_000, 6_000);

/// The reconnect backoff: 200 ms doubling to 2 s, with up to 50 % jitter.
const BACKOFF: (Duration, Duration) = (Duration::from_millis(200), Duration::from_secs(2));

/// The longest wait for a reading after the server is back: the longest
/// backoff with its jitter, plus a session, a subscription and a publish.
const RECOVERY_BOUND: Duration = Duration::from_secs(8);

/// `StepUp` is the only monitored item: client handle 1.
const STEP_UP_HANDLE: u32 = 1;

fn edge() -> EdgeId {
    EdgeId::new("edge-test").unwrap()
}

fn now() -> TimestampMs {
    SystemClock::new().wall()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "chaos, about 12 minutes: run with --ignored (ADR 0013)"]
async fn restarts_lose_no_value_that_was_on_the_wire() {
    support::trace::init();
    let (seed, cycles, mut rng) = seeded(50);
    let per_cycle = Duration::from_millis(STOPPED_MS.1 + CALM_MS.1) + Duration::from_secs(40);
    let _limit = support::limit::time_limit_of(per_cycle * u32::try_from(cycles).unwrap());
    let Some(plc) = support::opc_plc::private() else {
        return;
    };

    let proxy = RecordingProxy::start(plc.addr()).await.unwrap();
    let device = OpcUaDevice::builder("plc", proxy.url())
        .publishing_interval(Duration::from_millis(500))
        .reconnect(BACKOFF.0, BACKOFF.1)
        .channel_sampled(STEP_UP, PayloadEncoding::U32Be, Duration::ZERO, 50)
        .build()
        .unwrap();
    let step_up = device.channels[0].source_channel(&device.id).id();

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
        .until(Duration::from_secs(20), "StepUp values", |records| {
            readings(records, step_up).count() >= 10
        })
        .await;

    let plc = Arc::new(plc);
    let mut run = Vec::new();
    for _ in 0..cycles {
        tokio::time::sleep(Duration::from_millis(rng.gen_range(CALM_MS.0..=CALM_MS.1))).await;
        let held = Duration::from_millis(rng.gen_range(STOPPED_MS.0..=STOPPED_MS.1));
        let began_at = now();
        let p = plc.clone();
        tokio::task::spawn_blocking(move || p.stop()).await.unwrap();
        tokio::time::sleep(held).await;
        let p = plc.clone();
        tokio::task::spawn_blocking(move || p.start())
            .await
            .unwrap();
        let back_at = now();
        let back = Instant::now();
        pipeline
            .until(
                RECOVERY_BOUND + Duration::from_secs(30),
                "StepUp values after the restart",
                |records| readings(records, step_up).any(|r| r.t_wall > back_at),
            )
            .await;
        run.push((held, began_at, back.elapsed()));
    }
    let (wal, _) = pipeline.shutdown().await;
    let head = wal.head();
    wal.close().await.unwrap();

    let reopened = WalWriter::<Sealing>::open(config()).await.unwrap();
    let envelopes = replay_all(&reopened).await;
    reopened.close().await.unwrap();
    assert_eq!(verify(&log, &envelopes).unwrap(), head);
    let records: Vec<Record> = envelopes.iter().map(|e| e.record().clone()).collect();

    eprintln!("cycle | stopped | detect | recovery | values missed");
    let mut slow = Vec::new();
    for (n, (held, began_at, recovery)) in run.iter().enumerate() {
        let outage = outage(&records, step_up, *began_at, &[GapCause::Disconnected]);
        eprintln!(
            "{:>5} | {:>5.1} s | {:>4.1} s | {:>6.1} s | {}",
            n + 1,
            held.as_secs_f64(),
            outage.detect.as_secs_f64(),
            recovery.as_secs_f64(),
            outage.missed_text(),
        );
        if *recovery > RECOVERY_BOUND {
            slow.push(n + 1);
        }
    }

    let sawtooth = Sawtooth {
        resets: Resets::AfterGap,
        ..Sawtooth::counter()
    };
    let report = sawtooth.check(step_up, envelopes.iter().map(|e| (e.id(), e.record())));
    let wire: Vec<WireValue> = proxy
        .wire_values()
        .into_iter()
        .filter(|w| w.client_handle == STEP_UP_HANDLE)
        .collect();
    eprintln!("{report}");
    eprintln!(
        "wire: {} StepUp values in PublishResponses ({} multi-chunk responses not read); log: {} values",
        wire.len(),
        proxy.multi_chunk_responses(),
        report.values
    );
    eprint!("{}", context(&envelopes, &report));
    let judged = against_wire(&envelopes, &wire, &report);
    eprintln!("{judged}");
    eprintln!("CHAOS_SEED={seed}");
    judged.assert_none_lost_or_unexplained();
    assert!(slow.is_empty(), "cycles over {RECOVERY_BOUND:?}: {slow:?}");
    assert!(alarms.alarms().is_empty(), "{:?}", alarms.alarms());
}
