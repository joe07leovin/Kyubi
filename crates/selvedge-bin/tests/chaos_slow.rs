//! Chaos: a slow server (ADR 0013, M2b step 6).
//!
//! `opc-plc`'s `StepUp`, sampled on every change, → the OPC UA source →
//! `WalWriter`, through the recording proxy. Each cycle the proxy holds
//! everything the server sends for a random 0.5 to 25 s (a constant
//! latency, on open and new connections alike) for a while, then lets it
//! through at once again. What must hold:
//!
//! - **slower than usual but under `dead_session_ms`**: the session is
//!   kept; no new session, no flapping;
//! - **over `dead_session_ms`**: the session is dropped once, with
//!   `Disconnected` gaps, and a new one is made when the delay ends;
//! - **no reconnect storm**: connection attempts per cycle stay bounded,
//!   and the time between them does not shrink;
//! - the sawtooth oracle is clean, and every violation is judged against
//!   the wire (values the proxy actually handed to the client).
//!
//! Per cycle it prints the delay, how long it was held, the outcome (kept
//! or dropped), sessions created, connection attempts with the intervals
//! between them, and the values missed.
//!
//! Not in the per-commit gate (ADR 0013, "Chaos"): about 15 minutes for
//! 15 cycles. Run it with
//!
//! ```text
//! cargo test -p selvedge-bin --test chaos_slow -- --ignored --nocapture
//! ```
//!
//! `CHAOS_SEED` replays a run; `CHAOS_CYCLES` sets the number of cycles,
//! 15 by default. Needs Docker.

// Test-only file: a failed fixture or Docker step should fail the test.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "../../selvedge-connectors/tests/support/mod.rs"]
mod support;

mod common;

use std::sync::Arc;
use std::time::Duration;

use common::chaos::{against_wire, context, covered_by_gap, readings, seeded, value};
use common::{Pipeline, replay_all};
use rand::Rng;
use selvedge_connectors::opcua::{OpcUaDevice, OpcUaSource};
use selvedge_connectors::{Clock as _, SystemClock};
use selvedge_core::testing::RecordingAlarms;
use selvedge_core::testing::sawtooth::Sawtooth;
use selvedge_core::{
    ChannelId, EdgeId, GapCause, LogId, LogReplay as _, PayloadEncoding, Record, RunId,
    TimestampMs, verify,
};
use selvedge_wal::{LogMode, Sealing, WalConfig, WalWriter};
use support::proxy::{RecordingProxy, Request};
use tokio::time::Instant;

const STEP_UP: &str = "nsu=http://microsoft.com/Opc/OpcPlc/;s=StepUp";

/// The response delay, in milliseconds.
const DELAY_MS: (u64, u64) = (500, 25_000);

/// How long a delay is held, in milliseconds: long enough for a delay
/// over the dead-session bound to be noticed.
const HELD_MS: (u64, u64) = (20_000, 40_000);

/// Time without delay between cycles, in milliseconds.
const CALM_MS: (u64, u64) = (3_000, 8_000);

/// The reconnect backoff: 200 ms doubling to 2 s, with up to 50 % jitter.
const BACKOFF: (Duration, Duration) = (Duration::from_millis(200), Duration::from_secs(2));

/// Bytes read just before the delay ends still wait out their delay;
/// then a connect attempt, the backoff and a session, subscription and
/// publish.
const RECOVERY_MARGIN: Duration = Duration::from_secs(20);

/// A delay this far under the dead-session bound must keep the session.
const KEEP_MARGIN: Duration = Duration::from_secs(1);

/// One cycle, as run and as the proxy saw it.
struct Cycle {
    delay: Duration,
    held: Duration,
    from: TimestampMs,
    recovered: TimestampMs,
    recovery: Duration,
}

fn edge() -> EdgeId {
    EdgeId::new("edge-test").unwrap()
}

fn now() -> TimestampMs {
    SystemClock::new().wall()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "chaos, about 15 minutes: run with --ignored (ADR 0013)"]
async fn a_slow_server_keeps_its_session_until_the_bound_then_drops_it_once() {
    support::trace::init();
    let (seed, cycles, mut rng) = seeded(15);
    let per_cycle = Duration::from_millis(HELD_MS.1 + CALM_MS.1) + Duration::from_secs(60);
    let _limit = support::limit::time_limit_of(per_cycle * u32::try_from(cycles).unwrap());
    let Some(plc) = support::opc_plc::shared() else {
        return;
    };

    let proxy = RecordingProxy::start(plc.addr()).await.unwrap();
    // Every change of StepUp (100 ms), published every 500 ms. Every other
    // setting is the default: a dead session within 15 s, connect attempts
    // and creating a subscription bounded by 10 s.
    let device = OpcUaDevice::builder("plc", proxy.url())
        .publishing_interval(Duration::from_millis(500))
        .reconnect(BACKOFF.0, BACKOFF.1)
        // The server queue sized to the dead-session bound by default: every
        // change, so the cap, 200 values (20 s of StepUp).
        .channel_every(STEP_UP, PayloadEncoding::U32Be, Duration::ZERO)
        .build()
        .unwrap();
    let dead_after = device.timeouts.dead_session;
    let connect = device.timeouts.connect;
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
    let late_values = source.late_values_discarded();
    let pipeline = Pipeline::start(source, wal).await;
    pipeline
        .until(Duration::from_secs(20), "StepUp values", |records| {
            readings(records, step_up).count() >= 10
        })
        .await;

    let run_began = now();
    let mut run = Vec::new();
    // `CHAOS_SCRIPT=calm_ms:delay_ms:held_ms;...` replays given cycles
    // instead of drawing them, to look at one sequence closely.
    let script: Option<Vec<[u64; 3]>> = std::env::var("CHAOS_SCRIPT").ok().map(|s| {
        s.split(';')
            .map(|c| {
                let v: Vec<u64> = c.split(':').map(|x| x.trim().parse().unwrap()).collect();
                [v[0], v[1], v[2]]
            })
            .collect()
    });
    let cycles = script.as_ref().map_or(cycles, |s| s.len() as u64);
    for i in 0..cycles {
        let [calm, delay, held] = match &script {
            Some(s) => s[usize::try_from(i).unwrap()],
            None => [
                rng.gen_range(CALM_MS.0..=CALM_MS.1),
                rng.gen_range(DELAY_MS.0..=DELAY_MS.1),
                rng.gen_range(HELD_MS.0..=HELD_MS.1),
            ],
        };
        tokio::time::sleep(Duration::from_millis(calm)).await;
        let delay = Duration::from_millis(delay);
        let held = Duration::from_millis(held);
        let from = now();
        proxy.set_response_delay(delay);
        tokio::time::sleep(held).await;
        proxy.set_response_delay(Duration::ZERO);
        let until = now();
        let ended = Instant::now();
        // Recovered: a value the server sampled after the delay ended is
        // in the log (values that arrive late but are older do not count).
        pipeline
            .until(
                delay + RECOVERY_MARGIN + Duration::from_secs(30),
                "StepUp values sampled after the delay",
                |records| readings(records, step_up).any(|r| r.t_origin.is_some_and(|t| t > until)),
            )
            .await;
        let recovery = ended.elapsed();
        // Let what is still held drain, so that cycles do not overlap.
        tokio::time::sleep(delay.saturating_sub(recovery)).await;
        run.push(Cycle {
            delay,
            held,
            from,
            recovered: now(),
            recovery,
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
    let requests = proxy.requests_timed();
    let writes = proxy.client_writes();

    eprintln!(
        "cycle | delay  | held   | silence | outcome | sessions | connects | intervals (s)        | recovery | values missed"
    );
    let mut failures = Vec::new();
    for (n, cycle) in run.iter().enumerate() {
        let n = n + 1;
        let window = cycle.from.get()..=cycle.recovered.get();
        let at = |name: &str| -> Vec<i64> {
            requests
                .iter()
                .filter(|(t, r)| window.contains(t) && *r == Request::Service(name.to_owned()))
                .map(|(t, _)| *t)
                .collect()
        };
        let sessions = at("CreateSessionRequest").len();
        // A connect attempt opens a connection and says Hello; while the
        // server is slow, its answer is held, so the attempt may time out
        // before it asks for anything. One that gets through opens a
        // second connection for the session within a second: counted once.
        let mut connects: Vec<i64> = Vec::new();
        for (t, r) in &requests {
            if window.contains(t)
                && *r == Request::Hello
                && connects.last().is_none_or(|last| t - last > 1_000)
            {
                connects.push(*t);
            }
        }
        let intervals: Vec<f64> = connects
            .windows(2)
            .map(|w| (w[1] - w[0]) as f64 / 1_000.0)
            .collect();
        let disconnected = gaps(&records, step_up, GapCause::Disconnected, &window);
        let dropped = sessions > 0 || disconnected > 0;
        // The longest the client heard nothing at all in the cycle, from
        // the last write before it.
        let silence = longest_silence(&writes, &window);
        let missed = missed(&records, step_up, cycle.from, cycle.recovered);
        let first_drop = first_gap_after(&records, step_up, GapCause::Disconnected, &window)
            .map_or("-".to_owned(), |t| {
                format!("+{:.1} s", (t - cycle.from.get()) as f64 / 1e3)
            });
        eprintln!(
            "        cycle {n} began at +{:.1} s (run), ended at +{:.1} s (cycle); first Disconnected {first_drop}; Silence {}, Overflow {}",
            (cycle.from.get() - run_began.get()) as f64 / 1e3,
            cycle.held.as_secs_f64(),
            gaps(&records, step_up, GapCause::Silence, &window),
            gaps(&records, step_up, GapCause::Overflow, &window),
        );
        eprintln!(
            "{n:>5} | {:>4.1} s | {:>4.1} s | {:>5.1} s | {:<7} | {sessions:>8} | {:>8} | {:<20} | {:>6.1} s | {missed}",
            cycle.delay.as_secs_f64(),
            cycle.held.as_secs_f64(),
            silence.as_secs_f64(),
            if dropped { "dropped" } else { "kept" },
            connects.len(),
            intervals
                .iter()
                .map(|i| format!("{i:.1}"))
                .collect::<Vec<_>>()
                .join(" "),
            cycle.recovery.as_secs_f64(),
        );

        // Judged by the silence the client met, not the delay set: the
        // server answers only as many publishes as it holds requests for,
        // so the silence can differ from the delay. Within a second of the
        // bound either outcome is right.
        if silence + KEEP_MARGIN < dead_after && dropped {
            failures.push(format!(
                "cycle {n}: silence {silence:?} is under the dead-session bound, yet the session was dropped ({sessions} new, {disconnected} Disconnected gaps)"
            ));
        }
        if silence > dead_after + KEEP_MARGIN {
            if sessions != 1 {
                failures.push(format!(
                    "cycle {n}: silence {silence:?}: {sessions} new sessions, wanted exactly 1"
                ));
            }
            if disconnected == 0 {
                failures.push(format!("cycle {n}: dropped without a Disconnected gap"));
            }
        }
        // No storm: one attempt per connect timeout at most, plus the
        // backoff, plus the one that succeeds.
        let most = usize::try_from(cycle.held.as_secs() / connect.as_secs()).unwrap() + 3;
        if connects.len() > most {
            failures.push(format!(
                "cycle {n}: {} connect attempts in {:?}, more than {most}",
                connects.len(),
                cycle.held
            ));
        }
        // The time between attempts never shrinks by more than the jitter.
        if intervals.windows(2).any(|w| w[1] < w[0] * 0.5) {
            failures.push(format!(
                "cycle {n}: attempts came faster over time: {intervals:?}"
            ));
        }
        if cycle.recovery > cycle.delay + RECOVERY_MARGIN {
            failures.push(format!(
                "cycle {n}: recovered {:?} after the delay ended",
                cycle.recovery
            ));
        }
    }

    let report = Sawtooth::counter().check(step_up, envelopes.iter().map(|e| (e.id(), e.record())));
    eprintln!("{report}");
    eprint!("{}", context(&envelopes, &report));
    let wire: Vec<_> = proxy
        .wire_values()
        .into_iter()
        .filter(|w| w.client_handle == 1)
        .collect();
    eprintln!(
        "wire: {} StepUp values handed to the client; log: {} values",
        wire.len(),
        report.values
    );
    let judged = against_wire(&envelopes, &wire, &report);
    eprintln!("{judged}");
    eprintln!("CHAOS_SEED={seed}");
    judged.assert_none_lost_or_unexplained();
    // Values handed to the client but not in the log: the late answers of
    // a session already dropped as dead. Each must lie inside a jump that
    // a gap covers.
    let logged: Vec<i128> = readings(&records, step_up).map(value).collect();
    let mut abandoned = 0;
    for w in &wire {
        let Some(v) = w.as_u32().map(i128::from) else {
            continue;
        };
        if logged.binary_search(&v).is_ok() {
            continue;
        }
        abandoned += 1;
        let covered = covered_by_gap(&records, step_up, v);
        assert!(
            covered,
            "{v} was handed to the client, is not in the log, and no gap covers it"
        );
    }
    eprintln!("{abandoned} values handed to a dropped session, each inside a covered jump");
    eprintln!(
        "late values the source counted and discarded after dropping a session: {}",
        late_values.load(std::sync::atomic::Ordering::Relaxed)
    );
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    assert!(alarms.alarms().is_empty(), "{:?}", alarms.alarms());
}

/// The longest pause between writes to the client in `window`, counted
/// from the last write before it.
fn longest_silence(writes: &[i64], window: &std::ops::RangeInclusive<i64>) -> Duration {
    let start = writes
        .iter()
        .rev()
        .find(|t| *t < window.start())
        .copied()
        .unwrap_or(*window.start());
    let mut last = start;
    let mut longest = 0;
    for t in writes.iter().filter(|t| window.contains(t)) {
        longest = longest.max(t - last);
        last = *t;
    }
    longest = longest.max(window.end() - last);
    Duration::from_millis(u64::try_from(longest).unwrap_or_default())
}

/// When the channel's first gap of `cause` in `window` was detected.
fn first_gap_after(
    records: &[Record],
    channel: ChannelId,
    cause: GapCause,
    window: &std::ops::RangeInclusive<i64>,
) -> Option<i64> {
    records.iter().find_map(|r| match r {
        Record::DataGap(g)
            if g.channel == channel
                && g.cause == cause
                && window.contains(&g.detected_at.get()) =>
        {
            Some(g.detected_at.get())
        }
        _ => None,
    })
}

/// The channel's gaps of `cause` detected in `window`.
fn gaps(
    records: &[Record],
    channel: ChannelId,
    cause: GapCause,
    window: &std::ops::RangeInclusive<i64>,
) -> usize {
    records
        .iter()
        .filter(|r| {
            matches!(r, Record::DataGap(g) if g.channel == channel
                && g.cause == cause
                && window.contains(&g.detected_at.get()))
        })
        .count()
}

/// Values missing between the last reading before `from` and the first
/// after `until`, counted along the readings in between.
fn missed(records: &[Record], channel: ChannelId, from: TimestampMs, until: TimestampMs) -> i128 {
    let values: Vec<i128> = readings(records, channel)
        .filter(|r| r.t_wall <= until)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .take_while(|r| r.t_wall > from)
        .map(value)
        .collect();
    let before = readings(records, channel)
        .filter(|r| r.t_wall <= from)
        .last()
        .map(value);
    let mut all: Vec<i128> = before.into_iter().collect();
    all.extend(values.into_iter().rev());
    all.windows(2).map(|w| (w[1] - w[0] - 1).max(0)).sum()
}
