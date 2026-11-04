//! Chaos: bad quality (ADR 0013, M2b step 7).
//!
//! `opc-plc`'s `StepUp`, sampled on every change, → the OPC UA source →
//! `WalWriter`, through the recording proxy, which rewrites the status of
//! values the server publishes, at random (seeded): Bad, Bad with the value
//! removed, Uncertain, and Good with the overflow bit under each InfoType
//! (01 DataValue, 00, and the reserved 10 and 11). At least 500 values.
//!
//! What must hold, value by value, against what the proxy rewrote:
//!
//! - **every value is stored**: a reading for each value handed to the
//!   client, none dropped, and no gap in its place;
//! - **with its quality**: the class from the status's severity bits and
//!   the full status as the native code;
//! - **a Bad value with no value** is stored as the null Variant in
//!   `OpcUaBinary` (ADR 0008, "Mapping"), quality and code kept;
//! - **the overflow bit** gives an `Overflow` gap right before the reading
//!   when the InfoType is 01 or 00 (ADR 0008, finding 6), and none when it
//!   is reserved;
//! - the sawtooth oracle counts bad-quality values as present: its only
//!   violations are gaps with nothing missing exactly at the injected
//!   overflow bits (the server claimed a loss that did not happen), and
//!   skips the wire proves the server made.
//!
//! Not in the per-commit gate: about 3 minutes. Run it with
//!
//! ```text
//! cargo test -p selvedge-bin --test chaos_quality -- --ignored --nocapture
//! ```
//!
//! `CHAOS_SEED` replays a run. Needs Docker.

// Test-only file: a failed fixture or Docker step should fail the test.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "../../selvedge-connectors/tests/support/mod.rs"]
mod support;

mod common;

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::time::Duration;

use common::chaos::{against_wire, context, readings, seeded};
use common::{Pipeline, replay_all};
use selvedge_connectors::SystemClock;
use selvedge_connectors::opcua::{OpcUaDevice, OpcUaSource};
use selvedge_core::testing::RecordingAlarms;
use selvedge_core::testing::sawtooth::{Sawtooth, SawtoothReport, ViolationKind};
use selvedge_core::{
    EdgeId, GapCause, LogId, LogReplay as _, PayloadEncoding, QualityClass, Record, RunId, verify,
};
use selvedge_wal::{LogMode, Sealing, WalConfig, WalWriter};
use support::proxy::{RecordingProxy, Rewritten};

const STEP_UP: &str = "nsu=http://microsoft.com/Opc/OpcPlc/;s=StepUp";

/// Values to rewrite, at least.
const AFFECTED: usize = 500;

/// The share of values rewritten.
const PROBABILITY: f64 = 0.3;

fn edge() -> EdgeId {
    EdgeId::new("edge-test").unwrap()
}

/// The quality class OPC UA's severity bits give (Part 4, 7.39).
fn class_of(status: u32) -> QualityClass {
    match status >> 30 {
        0 => QualityClass::Good,
        1 => QualityClass::Uncertain,
        _ => QualityClass::Bad,
    }
}

/// Whether the overflow bit counts: InfoType DataValue (01), or 00 as
/// async-opcua's server sends it (ADR 0008, finding 6).
fn overflow_counts(status: u32) -> bool {
    status & 0x80 != 0 && (status >> 10) & 0b11 <= 0b01
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "chaos, about 3 minutes: run with --ignored (ADR 0013)"]
async fn bad_quality_values_are_all_stored_with_their_quality() {
    support::trace::init();
    let (seed, _, _) = seeded(1);
    let _limit = support::limit::time_limit_of(Duration::from_secs(600));
    let Some(plc) = support::opc_plc::shared() else {
        return;
    };
    let proxy = RecordingProxy::start(plc.addr()).await.unwrap();
    let device = OpcUaDevice::builder("plc", proxy.url())
        .publishing_interval(Duration::from_millis(500))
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
    proxy.rewrite_statuses(seed, PROBABILITY);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(480);
    while proxy.rewritten().len() < AFFECTED {
        assert!(
            tokio::time::Instant::now() < deadline,
            "only {} values rewritten",
            proxy.rewritten().len()
        );
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    // Let the last rewritten values through before stopping.
    tokio::time::sleep(Duration::from_secs(2)).await;
    let (wal, _) = pipeline.shutdown().await;
    let head = wal.head();
    wal.close().await.unwrap();

    let reopened = WalWriter::<Sealing>::open(config()).await.unwrap();
    let envelopes = replay_all(&reopened).await;
    reopened.close().await.unwrap();
    assert_eq!(verify(&log, &envelopes).unwrap(), head);
    let records: Vec<Record> = envelopes.iter().map(|e| e.record().clone()).collect();
    let rewritten: Vec<Rewritten> = proxy
        .rewritten()
        .into_iter()
        .filter(|r| r.client_handle == 1)
        .collect();
    let wire: Vec<_> = proxy
        .wire_values()
        .into_iter()
        .filter(|w| w.client_handle == 1)
        .collect();

    // Every value handed to the client is in the log, and no gap but the
    // Overflow gaps the overflow bits ask for.
    let logged = readings(&records, step_up).count();
    let mut failures = Vec::new();
    if logged != wire.len() {
        failures.push(format!(
            "{} values handed to the client, {logged} readings in the log",
            wire.len()
        ));
    }
    let mut gap_causes: BTreeMap<String, usize> = BTreeMap::new();
    for r in &records {
        if let Record::DataGap(g) = r
            && g.channel == step_up
        {
            *gap_causes.entry(format!("{:?}", g.cause)).or_default() += 1;
        }
    }

    // Each rewritten value, found by its source timestamp, as stored.
    let by_origin: HashMap<i64, usize> = records
        .iter()
        .enumerate()
        .filter_map(|(i, r)| match r {
            Record::RawPayload(reading) if reading.channel.id() == step_up => {
                reading.t_origin.map(|t| (t.get(), i))
            }
            _ => None,
        })
        .collect();
    let mut kinds: BTreeMap<(u32, bool), usize> = BTreeMap::new();
    let mut expected_overflow_gaps = 0;
    let mut overflow_gap_at: Vec<usize> = Vec::new();
    for rw in &rewritten {
        *kinds.entry((rw.status, rw.nulled)).or_default() += 1;
        let Some(&at) = rw.source_ms.and_then(|t| by_origin.get(&t)) else {
            failures.push(format!("{rw:?}: not in the log"));
            continue;
        };
        let Record::RawPayload(reading) = &records[at] else {
            unreachable!("indexed as a reading");
        };
        let quality = reading.source_quality.unwrap_or_else(|| {
            panic!("{rw:?}: stored without a quality");
        });
        if quality.class != class_of(rw.status) || quality.native != Some(rw.status) {
            failures.push(format!("{rw:?}: stored with {quality:?}"));
        }
        let (encoding, payload) = (reading.channel.encoding, reading.payload.as_bytes());
        let as_expected = if rw.nulled {
            encoding == PayloadEncoding::OpcUaBinary && payload == [0]
        } else {
            encoding == PayloadEncoding::U32Be
                && rw
                    .original
                    .map(u32::to_be_bytes)
                    .as_ref()
                    .map(<[u8; 4]>::as_slice)
                    == Some(payload)
        };
        if !as_expected {
            failures.push(format!("{rw:?}: stored as {encoding:?} {payload:?}"));
        }
        let gap_before = at > 0
            && matches!(&records[at - 1], Record::DataGap(g)
                if g.channel == step_up && g.cause == GapCause::Overflow);
        if overflow_counts(rw.status) {
            expected_overflow_gaps += 1;
            overflow_gap_at.push(at - 1);
        }
        if gap_before != overflow_counts(rw.status) {
            failures.push(format!(
                "{rw:?}: Overflow gap before it: {gap_before}, wanted {}",
                overflow_counts(rw.status)
            ));
        }
    }
    for cause in gap_causes.keys() {
        // Overflow, and the closing Downtime gap at shutdown.
        if cause != "Overflow" && cause != "Downtime" {
            failures.push(format!("unexpected {cause} gaps: {gap_causes:?}"));
        }
    }

    // The oracle: bad values present; its violations only the injected
    // overflow gaps (nothing was missing) or skips the server made.
    let report = Sawtooth::counter().check(step_up, envelopes.iter().map(|e| (e.id(), e.record())));
    let injected: Vec<u64> = overflow_gap_at
        .iter()
        .map(|&i| envelopes[i].id().get())
        .collect();
    let (expected, rest): (Vec<_>, Vec<_>) = report.violations.iter().cloned().partition(|v| {
        matches!(v.kind, ViolationKind::GapWithoutMissingValues { .. })
            && injected.contains(&v.at.get())
    });
    let rest = SawtoothReport {
        violations: rest,
        ..report.clone()
    };
    let judged = against_wire(&envelopes, &wire, &rest);

    eprintln!("CHAOS_SEED={seed}");
    eprintln!(
        "{} values rewritten of {} handed to the client; {logged} readings stored",
        rewritten.len(),
        wire.len()
    );
    eprintln!("status      | value removed | count");
    for ((status, nulled), n) in &kinds {
        eprintln!(
            "0x{status:08X} | {:<13} | {n}",
            if *nulled { "yes" } else { "no" }
        );
    }
    eprintln!(
        "gaps: {gap_causes:?}; Overflow gaps the overflow bits ask for: {expected_overflow_gaps}"
    );
    eprintln!("{report}");
    eprintln!(
        "oracle: {} gaps with nothing missing, each at an injected overflow bit",
        expected.len()
    );
    eprint!("{}", context(&envelopes, &rest));
    eprintln!("{judged}");
    eprintln!("CHAOS_SEED={seed}");

    assert!(rewritten.len() >= AFFECTED);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    assert_eq!(expected.len(), expected_overflow_gaps, "{report}");
    assert_eq!(
        report.valueless,
        kinds
            .iter()
            .filter(|((_, n), _)| *n)
            .map(|(_, c)| c)
            .sum::<usize>()
    );
    judged.assert_none_lost_or_unexplained();
    assert!(alarms.alarms().is_empty(), "{:?}", alarms.alarms());
}
