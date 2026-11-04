//! Chaos: silent drop (ADR 0013, M2b step 3).
//!
//! `opc-plc`'s `StepUp`, sampled on every change, → the OPC UA source →
//! `WalWriter`, through the recording proxy. At random times the proxy
//! black-holes the network for a random 2 to 40 s: open connections stay
//! open and forward nothing, ever again, so each cycle the session must be
//! found dead and replaced. After the last cycle the log is replayed and
//! the sawtooth oracle checks it: every missing value covered by a gap, no
//! gap where nothing is missing, nothing duplicated or out of order.
//!
//! Each cycle must recover within `timeouts.dead_session_ms` + 5 s of the
//! network coming back. Per cycle it prints the dark duration, the time
//! to detect the dead session, the recovery time and the values missed.
//!
//! Not in the per-commit gate (ADR 0013, "Chaos"): about 5 minutes for 10
//! cycles. Run it with
//!
//! ```text
//! cargo test -p selvedge-bin --test chaos_silent_drop -- --ignored --nocapture
//! ```
//!
//! `CHAOS_SEED` replays a run (the seed is printed first); `CHAOS_CYCLES`
//! sets the number of cycles, at least 10 by default. Needs Docker, see
//! `support/opc_plc.rs` in the connector crate.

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
use selvedge_core::testing::sawtooth::Sawtooth;
use selvedge_core::{
    EdgeId, GapCause, LogId, LogReplay as _, PayloadEncoding, Record, RunId, TimestampMs, verify,
};
use selvedge_wal::{LogMode, Sealing, WalConfig, WalWriter};
use support::proxy::RecordingProxy;
use tokio::time::Instant;

const STEP_UP: &str = "nsu=http://microsoft.com/Opc/OpcPlc/;s=StepUp";

/// Black-hole durations, in milliseconds.
const DARK_MS: (u64, u64) = (2_000, 40_000);

/// Time with the network up between cycles, in milliseconds.
const CALM_MS: (u64, u64) = (2_000, 10_000);

/// Recovery may take the dead-session bound plus this, from the network
/// coming back.
const RECOVERY_MARGIN: Duration = Duration::from_secs(5);

/// One black-hole cycle, as run.
struct Cycle {
    dark: Duration,
    dark_at: TimestampMs,
    recovery: Duration,
}

fn edge() -> EdgeId {
    EdgeId::new("edge-test").unwrap()
}

fn now() -> TimestampMs {
    SystemClock::new().wall()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "chaos, about 5 minutes: run with --ignored (ADR 0013)"]
async fn silent_drops_at_random_are_gaps_exactly_where_values_are_missing() {
    let (seed, cycles, mut rng) = seeded(10);
    let per_cycle = Duration::from_millis(DARK_MS.1 + CALM_MS.1) + Duration::from_secs(40);
    let _limit = support::limit::time_limit_of(per_cycle * u32::try_from(cycles).unwrap());
    let Some(plc) = support::opc_plc::shared() else {
        return;
    };

    let proxy = RecordingProxy::start(plc.addr()).await.unwrap();
    // Every change of StepUp (100 ms), published every 500 ms; reconnects
    // back off to at most 2 s, so a 40 s outage does not leave a long wait
    // behind it. Every other setting is the default: a dead session within
    // 15 s, connect attempts bounded by 10 s.
    let device = OpcUaDevice::builder("plc", proxy.url())
        .publishing_interval(Duration::from_millis(500))
        .reconnect(Duration::from_millis(200), Duration::from_secs(2))
        .channel_sampled(STEP_UP, PayloadEncoding::U32Be, Duration::ZERO, 50)
        .build()
        .unwrap();
    let dead_after = device.timeouts.dead_session;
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

    let mut run = Vec::new();
    for _ in 0..cycles {
        tokio::time::sleep(Duration::from_millis(rng.gen_range(CALM_MS.0..=CALM_MS.1))).await;
        let dark = Duration::from_millis(rng.gen_range(DARK_MS.0..=DARK_MS.1));
        let dark_at = now();
        proxy.black_hole();
        tokio::time::sleep(dark).await;
        proxy.restore();
        let restored_at = now();
        let restored = Instant::now();
        pipeline
            .until(
                dead_after + RECOVERY_MARGIN + Duration::from_secs(30),
                "StepUp values after the black hole",
                |records| readings(records, step_up).any(|r| r.t_wall > restored_at),
            )
            .await;
        run.push(Cycle {
            dark,
            dark_at,
            recovery: restored.elapsed(),
        });
    }
    let (wal, _) = pipeline.shutdown().await;
    let head = wal.head();
    wal.close().await.unwrap();

    let reopened = WalWriter::<Sealing>::open(config()).await.unwrap();
    let envelopes = replay_all(&reopened).await;
    reopened.close().await.unwrap();
    assert_eq!(verify(&log, &envelopes).unwrap(), head);
    let records: Vec<Record> = envelopes.iter().map(|e| e.record().clone()).collect();

    // Per cycle: when the dead session was found, and what was lost.
    eprintln!("cycle | dark | detect | recovery | values missed");
    let mut failures = Vec::new();
    for (n, cycle) in run.iter().enumerate() {
        let outage = outage(&records, step_up, cycle.dark_at, &[GapCause::Disconnected]);
        eprintln!(
            "{:>5} | {:>5.1} s | {:>5.1} s | {:>5.1} s | {}",
            n + 1,
            cycle.dark.as_secs_f64(),
            outage.detect.as_secs_f64(),
            cycle.recovery.as_secs_f64(),
            outage.missed_text(),
        );
        if cycle.recovery > dead_after + RECOVERY_MARGIN {
            failures.push(format!(
                "cycle {}: recovered {:?} after the network came back, more than {:?}",
                n + 1,
                cycle.recovery,
                dead_after + RECOVERY_MARGIN
            ));
        }
    }

    let report = Sawtooth::counter().check(step_up, envelopes.iter().map(|e| (e.id(), e.record())));
    eprintln!("{report}");
    eprintln!("CHAOS_SEED={seed}");
    eprint!("{}", context(&envelopes, &report));
    // A violation passes only if the wire proves the server never sent
    // the value (ADR 0008, finding 21).
    let wire: Vec<_> = proxy
        .wire_values()
        .into_iter()
        .filter(|w| w.client_handle == 1)
        .collect();
    let judged = against_wire(&envelopes, &wire, &report);
    eprintln!("{judged}");
    judged.assert_none_lost_or_unexplained();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    // Every cycle lost values, and each loss is a covered jump.
    assert_eq!(report.covered_jumps, run.len(), "{report}");
    assert!(alarms.alarms().is_empty(), "{:?}", alarms.alarms());
}
