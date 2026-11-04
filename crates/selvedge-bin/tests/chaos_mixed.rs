//! Chaos: mixed faults (ADR 0013, M2b steps 4 and 5).
//!
//! `opc-plc`'s `StepUp`, sampled on every change, → the OPC UA source →
//! `WalWriter`, through the recording proxy, against a container of its
//! own. Each cycle picks a fault at random and holds it for a random time:
//!
//! - **silent drop**: the proxy black-holes the network (open connections
//!   never carry anything again; the session must be found dead);
//! - **cut**: the proxy refuses and resets connections;
//! - **restart**: the server is stopped and started again (`docker stop`,
//!   `docker start`): its sessions, subscriptions and `StepUp` start afresh,
//!   so the counter resets after the gap.
//!
//! After the last cycle the log is replayed: the chain verifies, and the
//! sawtooth oracle (resets allowed after a gap) is clean. Each cycle must
//! recover within its bound from the network or server coming back, and no
//! alarm may be raised. Per cycle it prints the fault, its duration, the
//! time to detect it, the recovery time and the values missed.
//!
//! Not in the per-commit gate (ADR 0013, "Chaos"): about 10 minutes for 15
//! cycles. Run it with
//!
//! ```text
//! cargo test -p selvedge-bin --test chaos_mixed -- --ignored --nocapture
//! ```
//!
//! `CHAOS_SEED` replays a run (the seed is printed first and last);
//! `CHAOS_CYCLES` sets the number of cycles, 15 by default. Needs Docker.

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
use support::proxy::RecordingProxy;
use tokio::time::Instant;

const STEP_UP: &str = "nsu=http://microsoft.com/Opc/OpcPlc/;s=StepUp";

/// How long a network fault lasts, in milliseconds.
const NETWORK_MS: (u64, u64) = (2_000, 40_000);

/// How long the server stays stopped, in milliseconds.
const STOPPED_MS: (u64, u64) = (2_000, 20_000);

/// Time with everything up between cycles, in milliseconds.
const CALM_MS: (u64, u64) = (2_000, 10_000);

/// The reconnect backoff: 200 ms doubling to 2 s, with up to 50 % jitter.
const BACKOFF: (Duration, Duration) = (Duration::from_millis(200), Duration::from_secs(2));

/// Slack on top of each bound: a session, a subscription and a publish.
const MARGIN: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fault {
    SilentDrop,
    Cut,
    Restart,
}

impl Fault {
    fn name(self) -> &'static str {
        match self {
            Self::SilentDrop => "silent drop",
            Self::Cut => "cut",
            Self::Restart => "restart",
        }
    }
}

/// One cycle, as run.
struct Cycle {
    fault: Fault,
    held: Duration,
    began_at: TimestampMs,
    recovery: Duration,
    bound: Duration,
}

fn edge() -> EdgeId {
    EdgeId::new("edge-test").unwrap()
}

fn now() -> TimestampMs {
    SystemClock::new().wall()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "chaos, about 10 minutes: run with --ignored (ADR 0013)"]
async fn mixed_faults_at_random_are_gaps_exactly_where_values_are_missing() {
    support::trace::init();
    let (seed, cycles, mut rng) = seeded(15);
    let per_cycle = Duration::from_millis(NETWORK_MS.1 + CALM_MS.1) + Duration::from_secs(60);
    let _limit = support::limit::time_limit_of(per_cycle * u32::try_from(cycles).unwrap());
    let Some(plc) = support::opc_plc::private() else {
        return;
    };

    let proxy = RecordingProxy::start(plc.addr()).await.unwrap();
    // Every change of StepUp (100 ms), published every 500 ms. Every other
    // setting is the default: a dead session within 15 s, connect attempts
    // bounded by 10 s.
    let device = OpcUaDevice::builder("plc", proxy.url())
        .publishing_interval(Duration::from_millis(500))
        .reconnect(BACKOFF.0, BACKOFF.1)
        .channel_sampled(STEP_UP, PayloadEncoding::U32Be, Duration::ZERO, 50)
        .build()
        .unwrap();
    let dead_after = device.timeouts.dead_session;
    // A refused connect fails at once, so after a cut or a restart the next
    // attempt comes within the longest backoff and its jitter.
    let reconnect_bound = BACKOFF.1 * 3 / 2 + MARGIN;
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
        let fault = match rng.gen_range(0..3) {
            0 => Fault::SilentDrop,
            1 => Fault::Cut,
            _ => Fault::Restart,
        };
        let range = if fault == Fault::Restart {
            STOPPED_MS
        } else {
            NETWORK_MS
        };
        let held = Duration::from_millis(rng.gen_range(range.0..=range.1));
        let began_at = now();
        match fault {
            Fault::SilentDrop => proxy.black_hole(),
            Fault::Cut => proxy.cut(),
            Fault::Restart => blocking(&plc, |p| p.stop()).await,
        }
        tokio::time::sleep(held).await;
        match fault {
            Fault::SilentDrop | Fault::Cut => proxy.restore(),
            Fault::Restart => blocking(&plc, |p| p.start()).await,
        }
        let back_at = now();
        let back = Instant::now();
        let bound = match fault {
            Fault::SilentDrop => dead_after + MARGIN,
            Fault::Cut | Fault::Restart => reconnect_bound,
        };
        pipeline
            .until(
                bound + Duration::from_secs(30),
                "StepUp values after the fault",
                |records| readings(records, step_up).any(|r| r.t_wall > back_at),
            )
            .await;
        run.push(Cycle {
            fault,
            held,
            began_at,
            recovery: back.elapsed(),
            bound,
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

    eprintln!("cycle | fault       | held    | detect  | recovery | values missed");
    let mut failures = Vec::new();
    for (n, cycle) in run.iter().enumerate() {
        let outage = outage(&records, step_up, cycle.began_at, &[GapCause::Disconnected]);
        eprintln!(
            "{:>5} | {:<11} | {:>5.1} s | {:>5.1} s | {:>6.1} s | {}",
            n + 1,
            cycle.fault.name(),
            cycle.held.as_secs_f64(),
            outage.detect.as_secs_f64(),
            cycle.recovery.as_secs_f64(),
            outage.missed_text(),
        );
        if cycle.recovery > cycle.bound {
            failures.push(format!(
                "cycle {} ({}): recovered {:?} after it was back, more than {:?}",
                n + 1,
                cycle.fault.name(),
                cycle.recovery,
                cycle.bound
            ));
        }
    }

    let sawtooth = Sawtooth {
        resets: Resets::AfterGap,
        ..Sawtooth::counter()
    };
    let report = sawtooth.check(step_up, envelopes.iter().map(|e| (e.id(), e.record())));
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
    assert!(alarms.alarms().is_empty(), "{:?}", alarms.alarms());
}

/// Runs a blocking Docker step on `plc` off the async workers.
async fn blocking(
    plc: &Arc<support::opc_plc::OpcPlc>,
    step: impl FnOnce(&support::opc_plc::OpcPlc) + Send + 'static,
) {
    let plc = plc.clone();
    tokio::task::spawn_blocking(move || step(&plc))
        .await
        .unwrap();
}
