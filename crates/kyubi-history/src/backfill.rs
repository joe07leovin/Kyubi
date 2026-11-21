//! Backfill planning: which gaps to recover and in what pieces (ADR 0015).
//!
//! Pure: no I/O, no clock. The adapter reads the log, asks the server which
//! channels have history, passes the time, and runs the plan.

use std::collections::{BTreeMap, HashSet};
use std::num::{NonZeroU64, NonZeroUsize};
use std::time::Duration;

use crate::gap_recovery::{NotRecoverableReason, PartialReason, RecoveryOutcome};
use kyubi_core::ChannelId;
use kyubi_core::DataGap;
use kyubi_core::Record;
use kyubi_core::RecordRef;
use kyubi_core::TimestampMs;
use kyubi_core::{Payload, RawReading};

mod defaults {
    include!(concat!(env!("OUT_DIR"), "/planner_defaults.rs"));
}

/// What is known about history on one channel (ADR 0015, "What is recoverable").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HistorySupport {
    /// `AccessLevel`, `Historizing` and the server capability are all true.
    Supported,
    /// Detection ran and at least one of the three is false.
    Unsupported,
    /// Not detected yet (for example the server is still unreachable).
    Unknown,
}

/// Settings the planner reads (ADR 0015, decision 7).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BackfillConfig {
    /// A gap that starts earlier than this before `now` is `TooOld`.
    pub max_age: Duration,
    /// Each side of the gap's span is widened by this much (source time vs receive time).
    pub skew_margin: Duration,
    /// Longest span one request may cover. Bounds a chunk in time; the
    /// adapter bounds it in values (`backfill.chunk_values`) on top.
    pub chunk_span: Duration,
}

impl Default for BackfillConfig {
    fn default() -> Self {
        Self {
            max_age: Duration::from_millis(defaults::MAX_AGE_MS),
            skew_margin: Duration::from_millis(defaults::SKEW_MARGIN_MS),
            chunk_span: Duration::from_millis(defaults::CHUNK_SPAN_MS),
        }
    }
}

/// A half-open span of source time: `start` included, `end` excluded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TimeSpan {
    /// First millisecond in the span.
    pub start: TimestampMs,
    /// First millisecond after the span.
    pub end: TimestampMs,
}

/// What to do with one gap.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BackfillPlan {
    /// Ask the server for history, one request per chunk, in order. The
    /// chunks are adjacent, do not overlap, and together cover the widened span.
    Recover(Vec<TimeSpan>),
    /// Close the gap now with `NotRecoverable`; the server is not asked.
    Close(NotRecoverableReason),
    /// Leave the gap pending; the decision needs a fact not known yet.
    Defer,
}

fn millis(d: Duration) -> i64 {
    i64::try_from(d.as_millis()).unwrap_or(i64::MAX)
}

/// The span history is asked for: the gap widened by the skew margin each side.
///
/// Never empty, even for a gap whose `detected_at` is not after `last_seen`.
pub fn backfill_span(gap: &DataGap, config: &BackfillConfig) -> TimeSpan {
    let margin = millis(config.skew_margin);
    let start = gap.last_seen.get().saturating_sub(margin);
    let end = gap
        .detected_at
        .get()
        .max(gap.last_seen.get())
        .saturating_add(margin)
        .max(start.saturating_add(1));
    TimeSpan {
        start: TimestampMs::new(start),
        end: TimestampMs::new(end),
    }
}

/// Splits `span` into adjacent chunks of at most `chunk_span`, in time order.
///
/// An empty or inverted span gives no chunks.
pub fn split_span(span: TimeSpan, chunk_span: Duration) -> Vec<TimeSpan> {
    let step = chunk_step(chunk_span);
    let mut chunks = Vec::new();
    let mut start = span.start.get();
    while start < span.end.get() {
        let end = start.saturating_add(step).min(span.end.get());
        chunks.push(TimeSpan {
            start: TimestampMs::new(start),
            end: TimestampMs::new(end),
        });
        start = end;
    }
    chunks
}
fn chunk_step(chunk_span: Duration) -> i64 {
    NonZeroU64::new(u64::try_from(millis(chunk_span)).unwrap_or(1))
        .map_or(1, NonZeroU64::get)
        .min(i64::MAX as u64) as i64
}

/// Decides what to do with one pending gap.
///
/// Checked in this order: an unrecoverable cause (`Unencodable`), a gap that
/// starts before the retention horizon (`TooOld`), then the channel's
/// history support (`NoHistory` closes, unknown defers, supported recovers).
pub fn plan_backfill(
    gap: &DataGap,
    support: HistorySupport,
    now: TimestampMs,
    config: &BackfillConfig,
) -> BackfillPlan {
    match planned_span(gap, support, now, config) {
        Ok(span) => BackfillPlan::Recover(split_span(span, config.chunk_span)),
        Err(decision) => decision,
    }
}

/// Resource refusal before allocating a history plan. The gap remains pending.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("history plan needs {requested} chunks, exceeding limit {limit}")]
pub struct PlanCapacityExceeded {
    /// Actual required chunks, calculated without allocating the vector.
    pub requested: u128,
    /// Configured maximum.
    pub limit: NonZeroUsize,
}

/// Plan with a host admission budget; preserves normal closure/defer decisions.
///
/// # Errors
/// The number of generated spans would exceed `limit`.
pub fn plan_backfill_bounded(
    gap: &DataGap,
    support: HistorySupport,
    now: TimestampMs,
    config: &BackfillConfig,
    limit: NonZeroUsize,
) -> Result<BackfillPlan, PlanCapacityExceeded> {
    let span = match planned_span(gap, support, now, config) {
        Ok(span) => span,
        Err(decision) => return Ok(decision),
    };
    let length = (i128::from(span.end.get()) - i128::from(span.start.get())).max(0) as u128;
    let requested = length.div_ceil(chunk_step(config.chunk_span) as u128);
    if requested > limit.get() as u128 {
        return Err(PlanCapacityExceeded { requested, limit });
    }
    Ok(BackfillPlan::Recover(split_span(span, config.chunk_span)))
}

fn planned_span(
    gap: &DataGap,
    support: HistorySupport,
    now: TimestampMs,
    config: &BackfillConfig,
) -> Result<TimeSpan, BackfillPlan> {
    if !gap.cause.is_recoverable() {
        return Err(BackfillPlan::Close(NotRecoverableReason::Unencodable));
    }
    let horizon = now.get().saturating_sub(millis(config.max_age));
    if gap.last_seen.get() < horizon {
        return Err(BackfillPlan::Close(NotRecoverableReason::TooOld));
    }
    match support {
        HistorySupport::Unsupported => Err(BackfillPlan::Close(NotRecoverableReason::NoHistory)),
        HistorySupport::Unknown => Err(BackfillPlan::Defer),
        HistorySupport::Supported => Ok(backfill_span(gap, config)),
    }
}

/// What identifies a recovered value among the readings already stored for
/// its channel: source timestamp and value. Status is left out on purpose: a
/// value history re-stamped Uncertain is still a duplicate (ADR 0015,
/// decision 3). Same timestamp with a different payload is a different key,
/// so a differing value is never dropped.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DedupeKey {
    t_origin: TimestampMs,
    payload: Payload,
}

impl DedupeKey {
    /// The source timestamp: two keys with the same one and different
    /// payloads are a conflict (ADR 0015, decision 3).
    pub fn t_origin(&self) -> TimestampMs {
        self.t_origin
    }

    /// The payload, as stored.
    pub fn payload(&self) -> &Payload {
        &self.payload
    }

    /// The key of `reading`, or `None` if it has no source timestamp (it
    /// cannot be recognised, so it is always stored).
    pub fn of(reading: &RawReading) -> Option<Self> {
        Some(Self {
            t_origin: reading.t_origin?,
            payload: reading.payload.clone(),
        })
    }
}

/// The planner input from the host's planning settings, without configuration or adapter I/O.
pub fn config_of(planning: &kyubi_core::configuration::PlanningPolicy) -> BackfillConfig {
    BackfillConfig {
        max_age: Duration::from_millis(planning.max_age_ms.get()),
        skew_margin: Duration::from_millis(planning.skew_margin_ms),
        chunk_span: Duration::from_millis(planning.chunk_span_ms.get()),
    }
}

/// The dedupe skew when the configuration does not set `dedupe_skew_ms`.
pub const DEFAULT_DEDUPE_SKEW: Duration = Duration::from_millis(defaults::DEFAULT_DEDUPE_MS);

/// How a recovered value compares with the values already there for its
/// channel, within the dedupe skew (ADR 0015, decision 3 and "Dedupe tolerance").
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DedupeMatch {
    /// Same source time and payload as a value already there: a duplicate.
    Exact,
    /// Same payload as a value at a source time up to the skew away: a
    /// duplicate; the copy already there (the live one) is kept.
    WithinSkew,
    /// A different payload up to the skew away, and no equal one: not a
    /// duplicate. Stored too, and flagged with the value already there.
    Conflict {
        /// Source time of the value already there.
        origin: TimestampMs,
        /// The value already there.
        payload: Payload,
    },
    /// Nothing within the skew: a new value.
    New,
}

/// The values already there for one channel (stored, or sealed earlier),
/// by source time, for dedupe with a skew. Bounded by what the caller puts
/// in: one chunk's span, widened by the skew.
#[derive(Debug, Clone, Default)]
pub struct DedupeWindow {
    by_origin: BTreeMap<TimestampMs, Vec<Payload>>,
}

impl DedupeWindow {
    /// Adds a value that is there.
    pub fn insert(&mut self, key: DedupeKey) {
        let values = self.by_origin.entry(key.t_origin).or_default();
        if !values.contains(&key.payload) {
            values.push(key.payload);
        }
    }

    /// How `key` compares with the values within `skew` of its source time.
    /// An equal value wins over a differing one; among differing ones, the
    /// nearest in time is named (the earlier on a tie).
    pub fn classify(&self, key: &DedupeKey, skew: Duration) -> DedupeMatch {
        let t = key.t_origin.get();
        let skew = millis(skew);
        let from = TimestampMs::new(t.saturating_sub(skew));
        let to = TimestampMs::new(t.saturating_add(skew));
        let near = || self.by_origin.range(from..=to);
        if self
            .by_origin
            .get(&key.t_origin)
            .is_some_and(|v| v.contains(&key.payload))
        {
            return DedupeMatch::Exact;
        }
        if near().any(|(_, values)| values.contains(&key.payload)) {
            return DedupeMatch::WithinSkew;
        }
        near()
            .flat_map(|(origin, values)| values.iter().map(move |p| (*origin, p)))
            .min_by_key(|(origin, _)| origin.get().abs_diff(t))
            .map_or(DedupeMatch::New, |(origin, payload)| {
                DedupeMatch::Conflict {
                    origin,
                    payload: payload.clone(),
                }
            })
    }
}

impl FromIterator<DedupeKey> for DedupeWindow {
    fn from_iter<I: IntoIterator<Item = DedupeKey>>(keys: I) -> Self {
        let mut window = Self::default();
        for key in keys {
            window.insert(key);
        }
        window
    }
}

/// How a gap's link record ends, from the final result of each chunk:
/// `Full` if none was cut short or failed, else `Partial` naming the worst
/// reason (a Bad result, then a failed read, then a cut-short one).
pub fn link_outcome(reasons: &[PartialReason]) -> RecoveryOutcome {
    let rank = |r: &PartialReason| match r {
        PartialReason::BadResult => 2,
        PartialReason::Failed => 1,
        PartialReason::CutShort => 0,
    };
    match reasons.iter().max_by_key(|r| rank(r)) {
        None => RecoveryOutcome::Full,
        Some(reason) => RecoveryOutcome::Partial(*reason),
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
                if let Some(Ok(link)) = other.open::<crate::GapRecovery>() {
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
    use crate::gap_recovery::{GapRecovery, RecoveryOutcome};
    use kyubi_core::GapCause;
    use kyubi_core::SeqId;
    use kyubi_core::{ChannelAddress, DeviceId, PayloadEncoding, SourceChannel};
    use kyubi_core::{EdgeId, LogId};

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

    fn key(ms: i64, value: u8) -> DedupeKey {
        DedupeKey {
            t_origin: TimestampMs::new(ms),
            payload: Payload::from(vec![value]),
        }
    }

    const SKEW: Duration = DEFAULT_DEDUPE_SKEW;

    #[test]
    fn a_1_ms_offset_is_a_duplicate_with_the_same_value_and_a_conflict_with_another() {
        let window: DedupeWindow = [key(1000, 1)].into_iter().collect();
        assert_eq!(window.classify(&key(1000, 1), SKEW), DedupeMatch::Exact);
        assert_eq!(
            window.classify(&key(1001, 1), SKEW),
            DedupeMatch::WithinSkew
        );
        assert_eq!(window.classify(&key(999, 1), SKEW), DedupeMatch::WithinSkew);
        assert_eq!(
            window.classify(&key(1001, 2), SKEW),
            DedupeMatch::Conflict {
                origin: TimestampMs::new(1000),
                payload: Payload::from(vec![1]),
            }
        );
    }

    #[test]
    fn the_skew_is_inclusive_and_nothing_beyond_it_matches() {
        let window: DedupeWindow = [key(1000, 1)].into_iter().collect();
        assert_eq!(
            window.classify(&key(1005, 1), SKEW),
            DedupeMatch::WithinSkew
        );
        assert_eq!(
            window.classify(&key(995, 2), SKEW),
            DedupeMatch::Conflict {
                origin: TimestampMs::new(1000),
                payload: Payload::from(vec![1]),
            }
        );
        assert_eq!(window.classify(&key(1006, 1), SKEW), DedupeMatch::New);
        assert_eq!(window.classify(&key(994, 2), SKEW), DedupeMatch::New);
        // A zero skew is the exact rule: same time only.
        assert_eq!(
            window.classify(&key(1001, 1), Duration::ZERO),
            DedupeMatch::New
        );
        assert!(matches!(
            window.classify(&key(1000, 2), Duration::ZERO),
            DedupeMatch::Conflict { .. }
        ));
    }

    #[test]
    fn an_equal_value_wins_over_a_differing_one_and_the_nearest_conflict_is_named() {
        let window: DedupeWindow = [key(997, 9), key(1003, 1), key(1001, 8)]
            .into_iter()
            .collect();
        assert_eq!(
            window.classify(&key(1000, 1), SKEW),
            DedupeMatch::WithinSkew
        );
        assert_eq!(
            window.classify(&key(1000, 5), SKEW),
            DedupeMatch::Conflict {
                origin: TimestampMs::new(1001),
                payload: Payload::from(vec![8]),
            }
        );
    }

    #[test]
    fn timestamps_rounded_by_history_are_duplicates_of_the_live_values() {
        // Live values at odd milliseconds; history rounds them to 10 ms.
        let live = [(10_003, 1), (10_108, 2), (10_195, 3), (10_301, 4)];
        let window: DedupeWindow = live.iter().map(|&(t, v)| key(t, v)).collect();
        for (t, v) in live {
            let rounded = (t + 5) / 10 * 10;
            assert_eq!(
                window.classify(&key(rounded, v), SKEW),
                DedupeMatch::WithinSkew
            );
        }
    }

    #[test]
    fn supported_recent_gap_is_chunked_over_the_widened_span() {
        let plan = plan_backfill(
            &gap(GapCause::Disconnected, 500, 600),
            HistorySupport::Supported,
            secs(700),
            &cfg(),
        );
        let BackfillPlan::Recover(chunks) = plan else {
            panic!("expected Recover");
        };
        assert_eq!(chunks.first().unwrap().start, secs(495));
        assert_eq!(chunks.last().unwrap().end, secs(605));
        assert_eq!(chunks.len(), 2); // 110 s in 60 s pieces
    }

    #[test]
    fn encode_failure_is_never_asked() {
        let plan = plan_backfill(
            &gap(GapCause::EncodeFailure, 500, 600),
            HistorySupport::Supported,
            secs(700),
            &cfg(),
        );
        assert_eq!(plan, BackfillPlan::Close(NotRecoverableReason::Unencodable));
    }

    #[test]
    fn old_gap_is_too_old_whatever_the_support() {
        for support in [
            HistorySupport::Supported,
            HistorySupport::Unsupported,
            HistorySupport::Unknown,
        ] {
            let plan = plan_backfill(
                &gap(GapCause::Silence, 100, 200),
                support,
                secs(1200),
                &cfg(),
            );
            assert_eq!(plan, BackfillPlan::Close(NotRecoverableReason::TooOld));
        }
    }

    #[test]
    fn gap_exactly_at_the_horizon_is_recovered() {
        let plan = plan_backfill(
            &gap(GapCause::Silence, 200, 210),
            HistorySupport::Supported,
            secs(1200),
            &cfg(),
        );
        assert!(matches!(plan, BackfillPlan::Recover(_)));
    }

    #[test]
    fn no_history_closes_and_unknown_defers() {
        let g = gap(GapCause::Downtime, 500, 600);
        assert_eq!(
            plan_backfill(&g, HistorySupport::Unsupported, secs(700), &cfg()),
            BackfillPlan::Close(NotRecoverableReason::NoHistory)
        );
        assert_eq!(
            plan_backfill(&g, HistorySupport::Unknown, secs(700), &cfg()),
            BackfillPlan::Defer
        );
    }

    #[test]
    fn inverted_gap_still_has_a_span() {
        let span = backfill_span(&gap(GapCause::Silence, 600, 500), &cfg());
        assert!(span.start < span.end);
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

    #[test]
    fn link_outcome_is_full_without_reasons_else_the_worst() {
        assert_eq!(link_outcome(&[]), RecoveryOutcome::Full);
        assert_eq!(
            link_outcome(&[PartialReason::CutShort, PartialReason::Failed]),
            RecoveryOutcome::Partial(PartialReason::Failed)
        );
        assert_eq!(
            link_outcome(&[PartialReason::Failed, PartialReason::BadResult]),
            RecoveryOutcome::Partial(PartialReason::BadResult)
        );
    }
}
