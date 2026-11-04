//! The sawtooth integrity oracle end to end (ADR 0013, M2b step 2):
//! `opc-plc`'s `StepUp` → the OPC UA source → `WalWriter` → replay →
//! [`Sawtooth::check`].
//!
//! `StepUp` rises by one every server cycle (`opc-plc --ct`, 100 ms by
//! default). It is sampled on every change (sampling interval 0), with a
//! server queue that holds many publishes' worth, so every value the server
//! produces is delivered and the replayed log must count up by exactly one.
//!
//! Sampling at the server's own rate is not enough: measured, 100 ms lost
//! 1 to 4 values in 200 and 50 ms about 1 in 800, never with an overflow
//! (the server's sampler skips a change now and then). The oracle caught
//! each one.
//!
//! Then the oracle is shown to catch what it is for: faults injected into
//! that real replayed log (a value dropped, duplicated, reordered, a run of
//! values lost without a gap) are each found, at the right record.
//!
//! Needs Docker, see `support/opc_plc.rs` in the connector crate.

// Test-only file: a failed fixture or Docker step should fail the test.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "../../selvedge-connectors/tests/support/mod.rs"]
mod support;

mod common;

use std::sync::Arc;
use std::time::Duration;

use common::chaos::{against_wire, value};
use common::{Pipeline, replay_all};
use selvedge_connectors::SystemClock;
use selvedge_connectors::opcua::{OpcUaDevice, OpcUaSource};
use selvedge_core::testing::RecordingAlarms;
use selvedge_core::testing::sawtooth::{Sawtooth, SawtoothReport, ViolationKind};
use selvedge_core::{
    ChannelId, DataGap, EdgeId, GapCause, LogId, LogReplay as _, PayloadEncoding, Record, RunId,
    SeqId, TimestampMs, verify,
};
use selvedge_wal::{LogMode, Sealing, WalConfig, WalWriter};
use support::proxy::RecordingProxy;

const STEP_UP: &str = "nsu=http://microsoft.com/Opc/OpcPlc/;s=StepUp";

/// Every change: OPC UA's sampling interval 0.
const EVERY_CHANGE: Duration = Duration::ZERO;

/// Publishes every 500 ms: 5 values each at `StepUp`'s 100 ms.
const PUBLISHING: Duration = Duration::from_millis(500);

/// The server keeps 10 publishes' worth per item, so a slow publish never
/// makes it discard a value.
const QUEUE: u32 = 50;

/// Values to collect: about 20 s of `StepUp`.
const VALUES: usize = 200;

fn edge() -> EdgeId {
    EdgeId::new("edge-test").unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn every_step_up_value_is_in_the_log_once_in_order_and_faults_are_found() {
    let _limit = support::limit::time_limit();
    let Some(plc) = support::opc_plc::shared() else {
        return;
    };
    // Through the proxy, which reads every value the server sends: the
    // witness for a value `opc-plc` skips now and then (ADR 0008, finding
    // 21).
    let proxy = RecordingProxy::start(plc.addr()).await.unwrap();
    let device = OpcUaDevice::builder("plc", proxy.url())
        .publishing_interval(PUBLISHING)
        .channel_sampled(STEP_UP, PayloadEncoding::U32Be, EVERY_CHANGE, QUEUE)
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
        .until(Duration::from_secs(60), "StepUp values", |records| {
            values(records, step_up) >= VALUES
        })
        .await;
    let (wal, _) = pipeline.shutdown().await;
    let head = wal.head();
    wal.close().await.unwrap();

    // Opened again: the chain verifies, and the oracle passes.
    let reopened = WalWriter::<Sealing>::open(config()).await.unwrap();
    let envelopes = replay_all(&reopened).await;
    reopened.close().await.unwrap();
    assert_eq!(verify(&log, &envelopes).unwrap(), head);
    let replayed: Vec<Record> = envelopes.iter().map(|e| e.record().clone()).collect();
    let report = check(step_up, &replayed);
    eprintln!("clean run: {report}");
    // Clean, except for values the server itself never sent.
    let wire: Vec<_> = proxy
        .wire_values()
        .into_iter()
        .filter(|w| w.client_handle == 1)
        .collect();
    let judged = against_wire(&envelopes, &wire, &report);
    eprintln!("{judged}");
    judged.assert_none_lost_or_unexplained();
    assert!(report.values >= VALUES, "{report}");
    // One gap: the closing Downtime gap at shutdown, after the last value.
    assert_eq!(report.gaps, 1, "{report}");
    assert!(
        matches!(replayed.last(), Some(Record::DataGap(g)) if g.cause == GapCause::Downtime),
        "the log does not end with a Downtime gap"
    );
    assert!(alarms.alarms().is_empty(), "{:?}", alarms.alarms());

    // Faults injected into the real log, each found at its record. The
    // log is numbered again after each change, as a log would be. They go
    // where the values run on by one for a while, clear of any skip the
    // server made.
    let at = reading_positions(&replayed, step_up);
    let k = (50..at.len() - 12)
        .find(|&i| {
            (i - 1..i + 12)
                .all(|j| value_at(&replayed, at[j + 1]) == value_at(&replayed, at[j]) + 1)
        })
        .expect("a run of 13 values in a row");
    let (a, b) = (at[k], at[k + 1]);

    // A value dropped: the next is a jump of two, with no gap.
    let mut dropped = replayed.clone();
    dropped.remove(a);
    let report = check(step_up, &dropped);
    assert_only(&report, a, |k| {
        matches!(k, ViolationKind::UncoveredJump { missing: 1, .. })
    });

    // A value stored twice.
    let mut duplicated = replayed.clone();
    duplicated.insert(b, replayed[a].clone());
    let report = check(step_up, &duplicated);
    assert_only(&report, b, |k| matches!(k, ViolationKind::Duplicate { .. }));

    // Two values swapped: a jump of two, then a decrease, then a jump.
    let mut reordered = replayed.clone();
    reordered.swap(a, b);
    let report = check(step_up, &reordered);
    let kinds: Vec<(u64, &ViolationKind)> = report
        .violations
        .iter()
        .map(|v| (v.at.get(), &v.kind))
        .collect();
    assert!(
        matches!(
            kinds[..],
            [
                (_, ViolationKind::UncoveredJump { .. }),
                (x, ViolationKind::Decrease { .. }),
                (_, ViolationKind::UncoveredJump { .. }),
            ] if x == record_number(b)
        ),
        "{report}"
    );

    // Ten values lost: an uncovered jump. With a gap from the last value
    // before them, it is covered, and the log passes again.
    let mut lost = replayed.clone();
    lost.drain(at[k]..at[k + 10]);
    let report = check(step_up, &lost);
    assert_only(&report, at[k], |kind| {
        matches!(kind, ViolationKind::UncoveredJump { missing: 10, .. })
    });
    let last_seen = t_wall(&lost[at[k - 1]]);
    lost.insert(
        at[k],
        Record::DataGap(DataGap {
            channel: step_up,
            cause: GapCause::Disconnected,
            last_seen,
            detected_at: last_seen,
        }),
    );
    let report = check(step_up, &lost);
    report.assert_clean();
    assert_eq!((report.covered_jumps, report.missing), (1, 10), "{report}");

    // And a gap where nothing is missing is found too.
    let mut spurious = replayed.clone();
    let last_seen = t_wall(&replayed[a]);
    spurious.insert(
        b,
        Record::DataGap(DataGap {
            channel: step_up,
            cause: GapCause::Silence,
            last_seen,
            detected_at: last_seen,
        }),
    );
    let report = check(step_up, &spurious);
    assert_only(&report, b, |k| {
        matches!(k, ViolationKind::GapWithoutMissingValues { .. })
    });
}

/// The oracle over `records`, numbered from 1 in order.
fn check(channel: ChannelId, records: &[Record]) -> SawtoothReport {
    Sawtooth::counter().check(
        channel,
        records
            .iter()
            .enumerate()
            .map(|(i, r)| (SeqId::new(i as u64 + 1).unwrap(), r)),
    )
}

/// The record number of the record at `index`.
fn record_number(index: usize) -> u64 {
    index as u64 + 1
}

/// Exactly one violation, at the record at `index`, of the kind wanted.
#[track_caller]
fn assert_only(report: &SawtoothReport, index: usize, kind: impl Fn(&ViolationKind) -> bool) {
    assert!(
        matches!(&report.violations[..], [v] if v.at.get() == record_number(index) && kind(&v.kind)),
        "wanted one violation at record {}:\n{report}",
        record_number(index)
    );
}

/// Where `channel`'s readings are among `records`.
fn reading_positions(records: &[Record], channel: ChannelId) -> Vec<usize> {
    records
        .iter()
        .enumerate()
        .filter_map(|(i, r)| match r {
            Record::RawPayload(reading) if reading.channel.id() == channel => Some(i),
            _ => None,
        })
        .collect()
}

/// The value of the reading at `index`.
fn value_at(records: &[Record], index: usize) -> i128 {
    match &records[index] {
        Record::RawPayload(reading) => value(reading),
        other => panic!("not a reading: {other:?}"),
    }
}

fn t_wall(record: &Record) -> TimestampMs {
    match record {
        Record::RawPayload(reading) => reading.t_wall,
        other => panic!("not a reading: {other:?}"),
    }
}

fn values(records: &[Record], channel: ChannelId) -> usize {
    reading_positions(records, channel).len()
}
