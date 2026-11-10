//! Soak (`#[ignore]`): `kyubi run` with Kokonoe on (both faces) for
//! `KOKONOE_SOAK_SECS` seconds (default 600) while a chaos loop restarts,
//! pauses and (optionally) kills the broker and stops and restarts
//! `opc-plc` at random. Never run in the gate.
//!
//! ```text
//! KOKONOE_SOAK_SECS=3600 caffeinate -s cargo test -p kyubi-bin --test kokonoe_run_soak -- --ignored --nocapture
//! ```
//!
//! `KOKONOE_SOAK_SEED` replays a run (printed at the start). `KOKONOE_SOAK_KILL=1`
//! adds SIGKILL to the broker chaos; a killed broker drops its persistent
//! subscriber's queue, so then the missing seqs are printed, not asserted.
//!
//! Every 30 s it prints the JSON and Sparkplug positions, the log head, the
//! lag in records and the time since each position last advanced. After the
//! chaos it waits up to `KOKONOE_SOAK_CATCHUP_SECS` (default 600) for both
//! positions to reach the head, then stops `run` with SIGTERM. Every check
//! below is evaluated and the test fails once, listing every failure:
//!
//! - both faces' positions reach the head within the catch-up time (else:
//!   "stuck" if a position did not advance in the last 60 s, "slow" if not),
//!   and both persisted positions are at the head after `run` stops;
//! - every `seq` the log published reached a QoS 1 persistent subscriber at
//!   least once (duplicates are counted and printed);
//! - no append took 1 s or more (`worst_append_ms` of the process's own
//!   timing of its `append` calls);
//! - the JSON face's view and gap table are bounded: the view holds at most
//!   one entry per point, the gap table at most the gaps the log has not
//!   closed with a `Full` or `NotRecoverable` recovery. Sizes are printed.

// Test-only file: a failed fixture or Docker step should fail the test.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "../../kyubi-connectors/tests/support/mod.rs"]
mod support;

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::kokonoe::{
    A, B, Broker, Collector, Edge, FAST, KokonoeCfg, Point, RANDOM, STEP_UP, ensure_container_up,
    payload_seq,
};
use common::process::kyubi;
use kyubi_connectors::opcua::{OpcUaDevice, ReadOnlySession};
use kyubi_core::{EdgeId, SeqId};
use rand::rngs::StdRng;
use rand::{Rng as _, SeedableRng as _};
use rumqttc::{AsyncClient, Event, Incoming, MqttOptions};

const JSON_TREES: [&str; 2] = ["kokonoe/#", "kokonoe-meta/#"];

/// A third point, on the fast node.
const C: Point = Point {
    address: FAST,
    equipment: "p-102",
    class: "pump",
    signal: "flow",
    property: "flow",
};

fn env<T: std::str::FromStr>(name: &str, default: T) -> T {
    std::env::var(name)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

const FACES: [&str; 2] = ["json", "sparkplug"];
/// How often progress is printed.
const REPORT_EVERY: Duration = Duration::from_secs(30);
/// No advance for this long (while behind) counts as stuck.
const STUCK_AFTER: Duration = Duration::from_secs(60);

/// One face's position and when it last moved.
#[derive(Clone, Copy)]
struct Progress {
    position: u64,
    advanced: Instant,
}

/// Samples both faces' positions and the log head.
struct Monitor<'a> {
    edge: &'a Edge,
    faces: [Progress; 2],
    head: u64,
    reported: Instant,
}

impl<'a> Monitor<'a> {
    fn new(edge: &'a Edge) -> Self {
        let now = Instant::now();
        let p = Progress {
            position: 0,
            advanced: now,
        };
        Self {
            edge,
            faces: [p; 2],
            head: 0,
            reported: now,
        }
    }

    /// Reads the head, then the positions (so a position at or past the
    /// head read means caught up).
    fn sample(&mut self) {
        let head = tokio::task::block_in_place(|| self.edge.head_fast());
        self.head = head;
        for (i, face) in FACES.iter().enumerate() {
            let pos = self.edge.position(face).map_or(0, SeqId::get);
            if pos > self.faces[i].position {
                self.faces[i] = Progress {
                    position: pos,
                    advanced: Instant::now(),
                };
            }
        }
    }

    fn caught_up(&self) -> bool {
        self.faces.iter().all(|f| f.position >= self.head)
    }

    fn line(&self, tag: &str) -> String {
        let mut out = format!("{tag}: head {}", self.head);
        for (face, p) in FACES.iter().zip(&self.faces) {
            out.push_str(&format!(
                "; {face} {} lag {} idle {}s",
                p.position,
                self.head.saturating_sub(p.position),
                p.advanced.elapsed().as_secs()
            ));
        }
        out
    }

    /// Samples and prints if a report is due.
    fn tick(&mut self, tag: &str) {
        if self.reported.elapsed() >= REPORT_EVERY {
            self.sample();
            println!("{}", self.line(tag));
            self.reported = Instant::now();
        }
    }

    /// Sleeps `d`, reporting on the way.
    async fn sleep(&mut self, d: Duration) {
        let end = Instant::now() + d;
        while Instant::now() < end {
            self.tick("progress");
            let left = end.saturating_duration_since(Instant::now());
            tokio::time::sleep(left.min(Duration::from_secs(1))).await;
        }
    }

    /// Why each face behind the head is behind: stuck or slow.
    fn verdicts(&self) -> Vec<String> {
        FACES
            .iter()
            .zip(&self.faces)
            .filter(|(_, p)| p.position < self.head)
            .map(|(face, p)| {
                let idle = p.advanced.elapsed();
                let kind = if idle >= STUCK_AFTER { "stuck" } else { "slow" };
                format!(
                    "{face} position {} did not reach head {} (lag {}) in the catch-up time: \
                     {kind}, last advance {}s ago",
                    p.position,
                    self.head,
                    self.head - p.position,
                    idle.as_secs()
                )
            })
            .collect()
    }
}

/// The number after `name=` in a log line (tracing may colour the `=`).
fn field(text: &str, name: &str) -> Option<u64> {
    let rest = &text[text.rfind(name)? + name.len()..];
    let digits: String = rest
        .chars()
        .take(24)
        .skip_while(|c| !c.is_ascii_digit())
        .take_while(char::is_ascii_digit)
        .collect();
    digits.parse().ok()
}

/// Gaps in the log without a `Full` or `NotRecoverable` recovery, by `read --gaps`.
fn open_gaps(edge: &Edge) -> usize {
    let shown = kyubi(&[
        "read",
        "--gaps",
        "--last",
        "1000000000",
        "--config",
        &edge.config(),
    ]);
    let mut gaps = BTreeSet::new();
    let mut closed = BTreeSet::new();
    for line in shown.lines() {
        if line.contains("GAP:") {
            gaps.insert(line.split_whitespace().next().unwrap_or("").to_owned());
        }
        for marker in ["NOT RECOVERABLE: gap record ", "RECOVERED: gap record "] {
            if let Some(rest) = line.split(marker).nth(1) {
                let (id, outcome) = rest.split_once(": ").unwrap_or((rest, ""));
                if marker.starts_with("NOT") || outcome.starts_with("Full") {
                    closed.insert(id.to_owned());
                }
            }
        }
    }
    gaps.difference(&closed).count()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "soak: needs Docker (Mosquitto, opc-plc); length from KOKONOE_SOAK_SECS"]
async fn kokonoe_run_soak() {
    let secs: u64 = env("KOKONOE_SOAK_SECS", 600);
    let seed: u64 = env("KOKONOE_SOAK_SEED", rand::random());
    let kill = env("KOKONOE_SOAK_KILL", 0_u8) == 1;
    let catchup: u64 = env("KOKONOE_SOAK_CATCHUP_SECS", 600);
    println!(
        "KOKONOE_SOAK_SECS={secs} KOKONOE_SOAK_SEED={seed} kill={kill} KOKONOE_SOAK_CATCHUP_SECS={catchup}"
    );
    let _limit = support::limit::time_limit_of(Duration::from_secs(secs + catchup + 1_200));
    let Some(plc) = support::opc_plc::private() else {
        return;
    };
    let broker = Broker::start();
    let edge = Edge::new(plc.addr(), broker.port());
    edge.write_config(
        &[(STEP_UP, "u32be"), (RANDOM, "i32be"), (FAST, "u32be")],
        &KokonoeCfg::default(),
    );
    edge.import(&[A, B, C]);

    let seen: Arc<Mutex<BTreeMap<u64, u64>>> = Arc::default();
    let into = seen.clone();
    let subscriber = Collector::start_with(
        broker.port(),
        "kokonoe-run-soak",
        &JSON_TREES,
        true,
        false,
        move |m| {
            if let Some(seq) = payload_seq(&m.topic, &m.payload) {
                *into.lock().unwrap().entry(seq).or_insert(0) += 1;
            }
        },
    );
    let mut run = edge.run();
    let mut monitor = Monitor::new(&edge);

    let mut rng = StdRng::seed_from_u64(seed);
    let mut events: BTreeMap<&str, u32> = BTreeMap::new();
    let end = Instant::now() + Duration::from_secs(secs);
    while Instant::now() < end {
        monitor
            .sleep(Duration::from_secs(rng.gen_range(5..=20)))
            .await;
        if Instant::now() >= end {
            break;
        }
        let pause = Duration::from_secs(rng.gen_range(2..=8));
        let action = rng.gen_range(0..if kill { 5 } else { 4 });
        let name = [
            "broker-restart",
            "broker-pause",
            "plc-stop",
            "plc-restart",
            "broker-kill",
        ][action];
        println!(
            "chaos: {name} ({pause:?}), {:?} left",
            end - Instant::now().min(end)
        );
        *events.entry(name).or_default() += 1;
        match action {
            0 => {
                tokio::task::block_in_place(|| broker.stop());
                monitor.sleep(pause).await;
                tokio::task::block_in_place(|| broker.start_again());
            }
            1 => {
                tokio::task::block_in_place(|| broker.pause());
                monitor.sleep(pause).await;
                tokio::task::block_in_place(|| broker.unpause());
            }
            2 => {
                tokio::task::block_in_place(|| plc.stop());
                monitor.sleep(pause).await;
                tokio::task::block_in_place(|| plc.start());
            }
            3 => tokio::task::block_in_place(|| plc.restart()),
            _ => {
                tokio::task::block_in_place(|| broker.kill());
                monitor.sleep(pause).await;
                tokio::task::block_in_place(|| broker.start_again());
            }
        }
    }
    println!("chaos over: {events:?}; catching up (up to {catchup} s)");
    let mut failures: Vec<String> = Vec::new();

    // Restore both fixtures, then require protocol-level responses rather
    // than mistaking caught-up positions or an open TCP port for health.
    for (name, result) in [
        (
            "simulator",
            tokio::task::block_in_place(|| ensure_container_up(plc.id())),
        ),
        ("broker", tokio::task::block_in_place(|| broker.ensure_up())),
    ] {
        if let Err(e) = result {
            failures.push(format!("{name} restore failed: {e}"));
        }
    }
    let healthy = fixtures_healthy(plc.addr(), broker.port()).await;
    if !healthy {
        failures
            .push("fixtures did not both answer OPC UA / MQTT health probes within 30 s".into());
    }

    // Catch-up: both positions reach the head while `run` still runs.
    let started = Instant::now();
    let deadline = started + Duration::from_secs(catchup);
    loop {
        monitor.sample();
        if monitor.caught_up() {
            println!(
                "{} after {}s",
                monitor.line("caught up"),
                started.elapsed().as_secs()
            );
            break;
        }
        if Instant::now() >= deadline {
            println!("{}", monitor.line("catch-up timed out"));
            failures.extend(monitor.verdicts());
            break;
        }
        monitor.tick("catch-up");
        tokio::time::sleep(Duration::from_secs(5)).await;
    }

    // ADR 0013: 5 s session close + 3t+1 s Kokonoe + 5 s local drain.
    let stop_bound = Duration::from_secs(5 + 5 + 1)
        + Duration::from_millis(KokonoeCfg::default().shutdown_ms * 3);
    let (code, took, forced) = run.terminate_bounded(stop_bound);
    if forced || took > stop_bound {
        failures.push(format!(
            "run exceeded documented stop bound {stop_bound:?}: {took:?}, forced={forced}"
        ));
    }
    println!("run stopped in {took:?}");
    let stderr = run.stderr();
    if code != Some(0) {
        failures.push(format!("run exited with {code:?}"));
    }
    if stderr.contains("panicked") {
        failures.push("a task panicked".to_owned());
    }

    // Persisted positions at the head after the clean stop, on both faces.
    let head = edge.head();
    for face in FACES {
        let pos = edge.position(face).map_or(0, SeqId::get);
        println!(
            "final: {face} position {pos}, head {head}, lag {}",
            head.saturating_sub(pos)
        );
        if pos != head {
            failures.push(format!(
                "{face} position {pos} is not the head {head} after run stopped"
            ));
        }
    }

    // Every published seq arrived at least once.
    let expected = edge.published_seqs();
    let deadline = Instant::now() + Duration::from_secs(120);
    let missing = |seen: &BTreeMap<u64, u64>| -> Vec<u64> {
        expected
            .iter()
            .filter(|s| !seen.contains_key(s))
            .copied()
            .collect()
    };
    while !missing(&seen.lock().unwrap()).is_empty() && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
    let seen = seen.lock().unwrap().clone();
    let gone = missing(&seen);
    let duplicates: u64 = seen.values().map(|c| c - 1).sum();
    println!(
        "head {head}; published {} seqs; subscriber saw {} distinct, {duplicates} duplicates, {} missing",
        expected.len(),
        seen.len(),
        gone.len()
    );
    subscriber.stop();

    // No append of 1 s or more; memory of the view and the gap table bounded.
    let worst = field(&stderr, "worst_append_ms");
    let view = field(&stderr, "view_entries");
    let table = field(&stderr, "gap_entries");
    let open = open_gaps(&edge);
    println!(
        "worst append {worst:?} ms; view {view:?} entries (3 points); gap table {table:?} \
         entries ({open} gaps open in the log of {head} records)"
    );
    match worst {
        None => failures.push("no worst_append_ms in the log".to_owned()),
        Some(w) if w >= 1_000 => failures.push(format!("an append took {w} ms")),
        Some(_) => {}
    }
    match view {
        None => failures.push("no view_entries in the log".to_owned()),
        Some(v) if v > 3 => failures.push(format!("the view holds {v} entries for 3 points")),
        Some(_) => {}
    }
    match table {
        None => failures.push("no gap_entries in the log".to_owned()),
        Some(t) if usize::try_from(t).unwrap() > open => failures.push(format!(
            "the gap table holds {t} entries, the log has {open} open gaps"
        )),
        Some(_) => {}
    }
    if !kill && !gone.is_empty() {
        failures.push(format!(
            "{} seqs missing, first {:?}",
            gone.len(),
            &gone[..gone.len().min(20)]
        ));
    }
    assert!(
        failures.is_empty(),
        "{} failure(s):\n- {}\nstderr tail:\n{}",
        failures.len(),
        failures.join("\n- "),
        tail(&stderr)
    );
}

/// The last lines of a log, for a failure message.
fn tail(text: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    lines[lines.len().saturating_sub(40)..].join("\n")
}

/// OPC UA GetEndpoints and MQTT CONNACK must both respond in the same
/// health attempt before shutdown. No fixture failure skips later checks.
async fn fixtures_healthy(plc: std::net::SocketAddr, broker: u16) -> bool {
    let device = OpcUaDevice::builder("soak-health", format!("opc.tcp://{plc}"))
        .timeouts(
            Duration::from_secs(1),
            Duration::from_secs(1),
            Duration::from_secs(1),
        )
        .build()
        .unwrap();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
    loop {
        let probe = async {
            let edge = EdgeId::new("soak-health").unwrap();
            let opcua = ReadOnlySession::connect(&device, &edge);
            let mqtt = async {
                let options = MqttOptions::new("kyubi-soak-health", "127.0.0.1", broker);
                let (_client, mut events) = AsyncClient::new(options, 1);
                matches!(
                    events.poll().await,
                    Ok(Event::Incoming(Incoming::ConnAck(_)))
                )
            };
            let (ua, mq) = tokio::join!(opcua, mqtt);
            ua.is_ok() && mq
        };
        let attempt_end = (tokio::time::Instant::now() + Duration::from_secs(2)).min(deadline);
        if tokio::time::timeout_at(attempt_end, probe)
            .await
            .unwrap_or(false)
        {
            return true;
        }
        if tokio::time::Instant::now() >= deadline {
            return false;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}
