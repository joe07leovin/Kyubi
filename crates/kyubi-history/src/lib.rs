#![deny(
    missing_debug_implementations,
    clippy::allow_attributes_without_reason,
    clippy::missing_errors_doc,
    clippy::missing_panics_doc
)]
//! History on the host: which gaps of a log are still pending, their plans, and the planner
//! settings from the host's planning policy. The record kind and the planning rules a source
//! follows are kyubi-history-contract's.

use std::collections::HashSet;
use std::time::Duration;

use kyubi_core::{ChannelId, DataGap, Record, RecordRef, TimestampMs};
use kyubi_history_contract::{
    BackfillConfig, BackfillPlan, GapRecovery, HistorySupport, plan_backfill,
};

/// The planner input from the host's planning settings, without configuration or adapter I/O.
pub fn config_of(
    planning: &kyubi_adapter_contract::configuration::PlanningPolicy,
) -> BackfillConfig {
    BackfillConfig {
        max_age: Duration::from_millis(planning.max_age_ms.get()),
        skew_margin: Duration::from_millis(planning.skew_margin_ms),
        chunk_span: Duration::from_millis(planning.chunk_span_ms.get()),
    }
}

/// The gaps in `records` that no `GapRecovery` closes, in log order.
///
/// `records` is the raw log, in order, as replayed. A gap with no link
/// record is pending (ADR 0015, "The log is the queue").
pub fn pending_gaps<'a>(
    records: impl IntoIterator<Item = (RecordRef, &'a Record)>,
) -> Vec<(RecordRef, DataGap)> {
    let mut gaps = Vec::new();
    let mut closed = HashSet::new();
    for (at, record) in records {
        match record {
            Record::DataGap(gap) => gaps.push((at, gap.clone())),
            // A link that does not open closes nothing: its gap stays pending and is tried again.
            other => {
                if let Some(Ok(link)) = other.open::<GapRecovery>() {
                    closed.insert(link.gap);
                }
            }
        }
    }
    gaps.retain(|(at, _)| !closed.contains(at));
    gaps
}

/// Plans every pending gap in `records`, in log order.
///
/// `support` answers per channel. Gaps planned `Defer` are returned too so
/// the caller can count them; it keeps them pending.
pub fn plan_pending<'a>(
    records: impl IntoIterator<Item = (RecordRef, &'a Record)>,
    support: impl Fn(&ChannelId) -> HistorySupport,
    now: TimestampMs,
    config: &BackfillConfig,
) -> Vec<(RecordRef, BackfillPlan)> {
    pending_gaps(records)
        .into_iter()
        .map(|(at, gap)| {
            let plan = plan_backfill(&gap, support(&gap.channel), now, config);
            (at, plan)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use kyubi_core::{
        ChannelAddress, DeviceId, EdgeId, GapCause, LogId, PayloadEncoding, SeqId, SourceChannel,
    };
    use kyubi_history_contract::{NotRecoverableReason, RecoveryOutcome};

    fn secs(s: i64) -> TimestampMs {
        TimestampMs::new(s * 1000)
    }

    fn cfg() -> BackfillConfig {
        BackfillConfig {
            max_age: Duration::from_secs(1000),
            skew_margin: Duration::from_secs(5),
            chunk_span: Duration::from_secs(60),
        }
    }

    fn gap(cause: GapCause, from: i64, to: i64) -> DataGap {
        DataGap {
            channel: channel_id(),
            cause,
            last_seen: secs(from),
            detected_at: secs(to),
            lost: None,
        }
    }

    fn channel_id() -> ChannelId {
        SourceChannel {
            device: DeviceId::new("plc1").unwrap(),
            adapter: "fixture-a".into(),
            address: ChannelAddress::new("ns=2;s=A").unwrap(),
            encoding: PayloadEncoding::F32Be,
        }
        .id()
    }

    fn at(seq: u64) -> RecordRef {
        RecordRef {
            log: LogId::raw(EdgeId::new("e1").unwrap()),
            seq: SeqId::new(seq).unwrap(),
        }
    }

    #[test]
    fn closed_gaps_are_not_pending() {
        let g1 = Record::DataGap(gap(GapCause::Silence, 500, 510));
        let g2 = Record::DataGap(gap(GapCause::Silence, 520, 530));
        let link = Record::of(&GapRecovery {
            gap: at(1),
            recovered: None,
            outcome: RecoveryOutcome::Full,
            dedupe: None,
        })
        .unwrap();
        let log = [(at(1), &g1), (at(2), &g2), (at(3), &link)];
        let pending = pending_gaps(log);
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].0, at(2));
    }

    #[test]
    fn plan_pending_applies_support_per_channel() {
        let g = Record::DataGap(gap(GapCause::Silence, 500, 510));
        let plans = plan_pending(
            [(at(1), &g)],
            |_| HistorySupport::Unsupported,
            secs(700),
            &cfg(),
        );
        assert_eq!(
            plans,
            vec![(at(1), BackfillPlan::Close(NotRecoverableReason::NoHistory))]
        );
    }
}
