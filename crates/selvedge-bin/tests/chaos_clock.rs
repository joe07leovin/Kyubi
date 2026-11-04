//! Chaos: clock jumps (ADR 0013, M2b step 10).
//!
//! `opc-plc`'s `StepUp` (sampled on every change) → the OPC UA source →
//! `WalWriter`, through the recording proxy. Both clocks jump, never the
//! development machine's:
//!
//! - **Selvedge's wall clock**, through the `Clock` it is given: +1 h, then
//!   −1 h. Its monotonic clock runs on.
//! - **The server's wall clock**, with libfaketime in its container: +1 h,
//!   then −1 h.
//!
//! What must hold: the log in record-number order whatever the clocks say
//! (the chain verifies, the oracle sees each value once, in order); each
//! reading's `t_wall` exactly what Selvedge's clock said, jumps and all;
//! `t_mono` never going back; each `t_origin` exactly the server's source
//! timestamp from the wire; and no gap at all but the closing one (no
//! false gap from a jump).
//!
//! Not in the per-commit gate: about 2 minutes. Run it with
//!
//! ```text
//! cargo test -p selvedge-bin --test chaos_clock -- --ignored --nocapture
//! ```
//!
//! Needs Docker (builds a local `opc-plc` image with libfaketime). On
//! `opc-plc` the server-clock phases are skipped with a printed note: it
//! stops sampling after a step of its clock. `CHAOS_SERVER=codesys` keeps
//! them.

// Test-only file: a failed fixture or Docker step should fail the test.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "../../selvedge-connectors/tests/support/mod.rs"]
mod support;

mod common;

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::Duration;

use common::chaos::{against_wire, context, readings, value};
use common::{Pipeline, replay_all};
use selvedge_connectors::opcua::{OpcUaDevice, OpcUaSource};
use selvedge_connectors::{Clock, SystemClock};
use selvedge_core::testing::RecordingAlarms;
use selvedge_core::testing::sawtooth::Sawtooth;
use selvedge_core::{
    EdgeId, LogId, LogReplay as _, MonoNs, PayloadEncoding, Record, RunId, TimestampMs, verify,
};
use selvedge_wal::{LogMode, Sealing, WalConfig, WalWriter};
use support::proxy::RecordingProxy;

const STEP_UP: &str = "nsu=http://microsoft.com/Opc/OpcPlc/;s=StepUp";

/// How long each phase lasts.
const PHASE: Duration = Duration::from_secs(10);

/// One hour, in milliseconds.
const HOUR_MS: i64 = 3_600_000;

/// The server's steps. `opc-plc` stops changing its values for good a few
/// seconds after a step of an hour (seen in this test); a minute, the
/// scale of an NTP step, it rides out.
const SERVER_STEP_MS: i64 = 60_000;

/// Readings this close to a phase boundary are not judged: which side of
/// the jump they fell on is a matter of milliseconds.
const BOUNDARY_MS: i64 = 1_500;

/// Selvedge's clock: the system clock moved by an offset that can jump.
struct JumpingClock {
    inner: SystemClock,
    offset_ms: AtomicI64,
}

impl Clock for JumpingClock {
    fn wall(&self) -> TimestampMs {
        TimestampMs::new(self.inner.wall().get() + self.offset_ms.load(Ordering::SeqCst))
    }

    fn mono(&self) -> MonoNs {
        self.inner.mono()
    }
}

/// One phase: Selvedge's and the server's offsets, and when it ran (real
/// time, Unix milliseconds).
struct Phase {
    name: &'static str,
    selvedge_ms: i64,
    server_ms: i64,
    from: i64,
    until: i64,
}

fn real_now() -> i64 {
    SystemClock::new().wall().get()
}

fn edge() -> EdgeId {
    EdgeId::new("edge-test").unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "chaos, about 2 minutes: run with --ignored (ADR 0013)"]
async fn clock_jumps_change_no_order_and_no_gap_and_are_recorded_as_they_are() {
    support::trace::init();
    let _limit = support::limit::time_limit_of(Duration::from_secs(600));
    let faketime = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let rc = faketime.path().join("faketime");
    std::fs::write(&rc, "+0\n").unwrap();
    let options = support::opc_plc::faketime_options(faketime.path());
    let options: Vec<&str> = options.iter().map(String::as_str).collect();
    let Some(plc) =
        support::opc_plc::private_image(support::opc_plc::faketime_image(), &options, &[])
    else {
        return;
    };
    let proxy = RecordingProxy::start(plc.addr()).await.unwrap();
    let device = OpcUaDevice::builder("plc", proxy.url())
        .publishing_interval(Duration::from_millis(500))
        .channel_every(STEP_UP, PayloadEncoding::U32Be, Duration::ZERO)
        .build()
        .unwrap();
    let step_up = device.channels[0].source_channel(&device.id).id();
    let clock = Arc::new(JumpingClock {
        inner: SystemClock::new(),
        offset_ms: AtomicI64::new(0),
    });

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
        clock.clone(),
        Arc::new(alarms.clone()),
    );
    let pipeline = Pipeline::start(source, wal).await;
    pipeline
        .until(Duration::from_secs(20), "StepUp values", |records| {
            readings(records, step_up).count() >= 10
        })
        .await;

    let plan: [(&'static str, i64, i64); 6] = [
        ("both clocks right", 0, 0),
        ("Selvedge +1 h", HOUR_MS, 0),
        ("Selvedge -1 h", -HOUR_MS, 0),
        ("server +60 s", 0, SERVER_STEP_MS),
        ("server -60 s", 0, -SERVER_STEP_MS),
        ("both right again", 0, 0),
    ];
    // `opc-plc` stops changing its values after any step of its own clock
    // (known limit, step 10), so the server-clock phases are skipped on it.
    // `CHAOS_SERVER=codesys` keeps them (step 12).
    let server = std::env::var("CHAOS_SERVER").unwrap_or_else(|_| "opc-plc".to_owned());
    let skip_server_steps = server == "opc-plc";
    if skip_server_steps {
        eprintln!(
            "note: server-clock phases skipped on opc-plc (it stops sampling after a clock step); run them against CODESYS with CHAOS_SERVER=codesys"
        );
    }
    let mut phases = Vec::new();
    for (name, selvedge_ms, server_ms) in plan {
        if skip_server_steps && server_ms != 0 {
            continue;
        }
        let from = real_now();
        clock.offset_ms.store(selvedge_ms, Ordering::SeqCst);
        std::fs::write(&rc, format!("{:+}\n", server_ms / 1000)).unwrap();
        tokio::time::sleep(PHASE).await;
        phases.push(Phase {
            name,
            selvedge_ms,
            server_ms,
            from,
            until: real_now(),
        });
    }
    clock.offset_ms.store(0, Ordering::SeqCst);
    std::fs::write(&rc, "+0\n").unwrap();
    let (wal, _) = pipeline.shutdown().await;
    let head = wal.head();
    wal.close().await.unwrap();

    let reopened = WalWriter::<Sealing>::open(config()).await.unwrap();
    let envelopes = replay_all(&reopened).await;
    reopened.close().await.unwrap();
    assert_eq!(verify(&log, &envelopes).unwrap(), head);
    let records: Vec<Record> = envelopes.iter().map(|e| e.record().clone()).collect();

    // Order and gaps: the oracle, judged against the wire.
    let report = Sawtooth::counter().check(step_up, envelopes.iter().map(|e| (e.id(), e.record())));
    let wire: Vec<_> = proxy
        .wire_values()
        .into_iter()
        .filter(|w| w.client_handle == 1)
        .collect();
    let judged = against_wire(&envelopes, &wire, &report);
    eprintln!("{report}{judged}");
    eprint!("{}", context(&envelopes, &report));
    judged.assert_none_lost_or_unexplained();
    let mut gaps: BTreeMap<String, usize> = BTreeMap::new();
    for r in &records {
        if let Record::DataGap(g) = r {
            *gaps.entry(format!("{:?}", g.cause)).or_default() += 1;
        }
    }

    // Monotonic time never goes back, in log order.
    let monos: Vec<u64> = readings(&records, step_up)
        .map(|r| r.t_mono.get())
        .collect();
    assert!(monos.windows(2).all(|w| w[0] <= w[1]), "t_mono went back");

    // Value by value: when the proxy handed it over (real time), what the
    // server stamped it with, and what Selvedge recorded.
    let by_value: HashMap<u32, (i64, Option<i64>)> = wire
        .iter()
        .filter_map(|w| Some((w.as_u32()?, (w.received_ms, w.source_ms))))
        .collect();
    eprintln!(
        "phase              | readings | Selvedge offset (t_wall − real) | server offset (t_origin − real)"
    );
    let mut failures = Vec::new();
    // After its own clock steps, `opc-plc`'s simulation stops changing values
    // ("Invalid argument provided" every second; its server runs on). So
    // only phases up to the first server step must have readings; later
    // ones are judged on what they have.
    let mut server_stepped = false;
    for p in &phases {
        let required = !server_stepped;
        server_stepped |= p.server_ms != 0;
        let (mut n, mut ours, mut theirs) = (0, Vec::new(), Vec::new());
        for r in readings(&records, step_up) {
            let v = u32::try_from(value(r)).unwrap();
            let Some(&(real, source)) = by_value.get(&v) else {
                continue;
            };
            // The source timestamp is the server's, as is.
            if r.t_origin.map(TimestampMs::get) != source {
                failures.push(format!(
                    "{v}: t_origin {:?}, the server sent {source:?}",
                    r.t_origin
                ));
            }
            if real < p.from + BOUNDARY_MS || real > p.until - BOUNDARY_MS {
                continue;
            }
            n += 1;
            ours.push(r.t_wall.get() - real);
            if let Some(source) = source {
                theirs.push(source - real);
            }
        }
        let median = |v: &mut Vec<i64>| {
            v.sort_unstable();
            v.get(v.len() / 2).copied().unwrap_or_default()
        };
        let (ours, theirs) = (median(&mut ours), median(&mut theirs));
        eprintln!(
            "{:<18} | {n:>8} | {:>+9.1} s (set {:+} s) | {:>+9.1} s (set {:+} s)",
            p.name,
            ours as f64 / 1e3,
            p.selvedge_ms / 1000,
            theirs as f64 / 1e3,
            p.server_ms / 1000
        );
        // t_wall is what Selvedge's clock said; the server's offset shows in
        // t_origin. A second of slack: delivery, publishing interval.
        if (n == 0 && required)
            || (n > 0
                && ((ours - p.selvedge_ms).abs() > 1_000 || (theirs - p.server_ms).abs() > 1_000))
        {
            failures.push(format!(
                "{}: {n} readings, offsets {ours} and {theirs} ms",
                p.name
            ));
        }
    }
    eprintln!("gaps: {gaps:?}");
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    assert_eq!(
        gaps.keys().map(String::as_str).collect::<Vec<_>>(),
        ["Downtime"],
        "a gap other than the closing one"
    );
    assert!(alarms.alarms().is_empty(), "{:?}", alarms.alarms());
}
