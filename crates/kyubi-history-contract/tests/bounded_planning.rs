#![expect(
    clippy::unwrap_used,
    reason = "Fixture construction deliberately panics on invalid test data"
)]
//! Configurable history chunks must be admitted before vector allocation.
use kyubi_core::*;
use kyubi_history_contract::*;
use std::{num::NonZeroUsize, time::Duration};

fn gap(adapter: &str, end: i64) -> DataGap {
    let channel = SourceChannel {
        device: DeviceId::new("planning-fixture").unwrap(),
        adapter: adapter.into(),
        address: ChannelAddress::new("sensor/value").unwrap(),
        encoding: PayloadEncoding::U32Be,
    };
    DataGap {
        channel: channel.id(),
        cause: GapCause::Disconnected,
        last_seen: TimestampMs::new(0),
        detected_at: TimestampMs::new(end),
        lost: None,
    }
}
#[test]
fn bounded_planning_preserves_normal_decisions_for_distinct_source_identities() {
    let config = BackfillConfig {
        max_age: Duration::from_secs(1),
        skew_margin: Duration::ZERO,
        chunk_span: Duration::from_millis(10),
    };
    for protocol in ["fixture-a", "fixture-b"] {
        let gap = gap(protocol, 100);
        let now = TimestampMs::new(100);
        assert_eq!(
            plan_backfill_bounded(
                &gap,
                HistorySupport::Supported,
                now,
                &config,
                NonZeroUsize::new(10).unwrap()
            )
            .unwrap(),
            plan_backfill(&gap, HistorySupport::Supported, now, &config)
        );
        assert!(
            plan_backfill_bounded(
                &gap,
                HistorySupport::Supported,
                now,
                &config,
                NonZeroUsize::new(9).unwrap()
            )
            .is_err()
        );
    }
}
#[test]
fn anomalous_wide_gap_is_refused_before_allocating_and_support_decisions_still_apply() {
    let config = BackfillConfig {
        max_age: Duration::from_secs(1),
        skew_margin: Duration::ZERO,
        chunk_span: Duration::from_millis(1),
    };
    let gap = gap("fixture-a", i64::MAX);
    let limit = NonZeroUsize::new(10).unwrap();
    let now = TimestampMs::new(0);
    let failure =
        plan_backfill_bounded(&gap, HistorySupport::Supported, now, &config, limit).unwrap_err();
    assert_eq!(failure.requested, i64::MAX as u128);
    assert_eq!(
        plan_backfill_bounded(&gap, HistorySupport::Unknown, now, &config, limit).unwrap(),
        BackfillPlan::Defer
    );
    assert_eq!(
        plan_backfill_bounded(&gap, HistorySupport::Unsupported, now, &config, limit).unwrap(),
        BackfillPlan::Close(NotRecoverableReason::NoHistory)
    );
}
