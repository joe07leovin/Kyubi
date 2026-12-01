//! Property tests for the backfill planner (ADR 0015).
//!
//! Failing cases are saved to `backfill_props.proptest-regressions` next to
//! this file and replayed on every run; that file is committed.

// Test-only file: strategies build fixtures from values that are valid by construction.

use std::time::Duration;

use kyubi_core::TimeSpan;
use kyubi_core::testing::strategies::{data_gap, record_ref};
use kyubi_core::{DataGap, GapCause, Record, TimestampMs};
use kyubi_history::pending_gaps;
use kyubi_history_contract::{
    BackfillConfig, BackfillPlan, GapRecovery, HistorySupport, NotRecoverableReason,
    RecoveryOutcome, backfill_span, plan_backfill, split_span,
};
use proptest::prelude::*;

fn config() -> impl Strategy<Value = BackfillConfig> {
    (1..=10_000_000u64, 0..=60_000u64, 1..=3_600_000u64).prop_map(|(age, margin, chunk)| {
        BackfillConfig {
            max_age: Duration::from_millis(age),
            skew_margin: Duration::from_millis(margin),
            chunk_span: Duration::from_millis(chunk),
        }
    })
}

fn support() -> impl Strategy<Value = HistorySupport> {
    prop_oneof![
        Just(HistorySupport::Supported),
        Just(HistorySupport::Unsupported),
        Just(HistorySupport::Unknown)
    ]
}

/// Gap times in a range where margins and ages cannot overflow.
fn near_gap() -> impl Strategy<Value = DataGap> {
    (data_gap(), 0..=1_000_000_000i64, 0..=1_000_000_000i64).prop_map(|(mut g, a, b)| {
        g.last_seen = TimestampMs::new(a);
        g.detected_at = TimestampMs::new(b);
        g
    })
}

proptest! {
    #[test]
    fn chunks_cover_the_span_exactly_without_overlap(
        start in -1_000_000_000i64..1_000_000_000,
        len in 1..=10_000_000i64,
        chunk in 1..=3_600_000u64,
    ) {
        let span = TimeSpan { start: TimestampMs::new(start), end: TimestampMs::new(start + len) };
        let chunk_span = Duration::from_millis(chunk);
        let chunks = split_span(span, chunk_span);
        prop_assert_eq!(chunks.first().unwrap().start, span.start);
        prop_assert_eq!(chunks.last().unwrap().end, span.end);
        for c in &chunks {
            prop_assert!(c.start < c.end);
            prop_assert!(c.end.get() - c.start.get() <= chunk as i64);
        }
        for pair in chunks.windows(2) {
            prop_assert_eq!(pair[0].end, pair[1].start);
        }
    }

    #[test]
    fn a_recover_plan_covers_the_widened_span(
        gap in near_gap(),
        cfg in config(),
        now in 0..=1_000_000_000i64,
    ) {
        let plan = plan_backfill(&gap, HistorySupport::Supported, TimestampMs::new(now), &cfg);
        if let BackfillPlan::Recover(chunks) = plan {
            let span = backfill_span(&gap, &cfg);
            prop_assert_eq!(chunks.first().unwrap().start, span.start);
            prop_assert_eq!(chunks.last().unwrap().end, span.end);
            prop_assert!(span.start.get() <= gap.last_seen.get());
            prop_assert!(span.end.get() >= gap.detected_at.get());
        }
    }

    #[test]
    fn plan_follows_the_rules(
        gap in near_gap(),
        cfg in config(),
        support in support(),
        now in 0..=1_000_000_000i64,
    ) {
        let now = TimestampMs::new(now);
        let horizon = now.get() - cfg.max_age.as_millis() as i64;
        let plan = plan_backfill(&gap, support, now, &cfg);
        if gap.cause == GapCause::EncodeFailure {
            prop_assert_eq!(plan, BackfillPlan::Close(NotRecoverableReason::Unencodable));
        } else if gap.last_seen.get() < horizon {
            prop_assert_eq!(plan, BackfillPlan::Close(NotRecoverableReason::TooOld));
        } else {
            match support {
                HistorySupport::Unsupported => {
                    prop_assert_eq!(plan, BackfillPlan::Close(NotRecoverableReason::NoHistory));
                }
                HistorySupport::Unknown => prop_assert_eq!(plan, BackfillPlan::Defer),
                HistorySupport::Supported => {
                    prop_assert!(matches!(plan, BackfillPlan::Recover(_)));
                }
            }
        }
    }

    #[test]
    fn pending_is_gaps_minus_closed(
        gaps in proptest::collection::vec(data_gap(), 0..8),
        closed in proptest::collection::vec(any::<bool>(), 8),
        other in record_ref(),
    ) {
        use kyubi_core::testing::sample_log;
        use kyubi_core::{RecordRef, SeqId};
        let mut records = Vec::new();
        let mut expected = Vec::new();
        for (i, gap) in gaps.iter().enumerate() {
            let at = RecordRef { log: sample_log(), seq: SeqId::new(i as u64 + 1).unwrap() };
            records.push((at.clone(), Record::DataGap(gap.clone())));
            if closed[i] {
                let seq = SeqId::new(100 + i as u64).unwrap();
                records.push((
                    RecordRef { log: sample_log(), seq },
                    Record::of(&GapRecovery {
                        gap: at,
                        recovered: None,
                        outcome: RecoveryOutcome::Full,
                        dedupe: None,
                    }).unwrap(),
                ));
            } else {
                expected.push(at);
            }
        }
        // A link to a record that is not in this log's gaps changes nothing.
        records.push((
            RecordRef { log: sample_log(), seq: SeqId::new(1000).unwrap() },
            Record::of(&GapRecovery {
                gap: other,
                recovered: None,
                outcome: RecoveryOutcome::Full,
                dedupe: None,
            }).unwrap(),
        ));
        let pending = pending_gaps(records.iter().map(|(at, r)| (at.clone(), r)));
        let got: Vec<RecordRef> = pending.into_iter().map(|(at, _)| at).collect();
        // `other` is random: it could in principle point at a pending gap; skip that case.
        prop_assume!(!expected.contains(&records.last().map(|(_, r)| match r.open::<GapRecovery>() {
            Some(l) => l.unwrap().gap,
            _ => unreachable!(),
        }).unwrap()));
        prop_assert_eq!(got, expected);
    }
}
