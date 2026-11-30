//! Plan a removable prefix of a recovered log. Filesystem mutation belongs to the writer.
use kyubi_adapter_contract::configuration::Retention;
use kyubi_core::SeqId;

use crate::SegmentInfo;

/// Number of consecutive closed segments eligible for retirement. Supply the recovered
/// inventory in log order, including its active tail. Physical sizes include compressed
/// segments at their stored size. Each destination contributes its durable *delivered*
/// prefix (a missing confirmation or unresolved refusal pins history).
pub fn removable_prefix(
    policy: Option<Retention>,
    segments: &[SegmentInfo],
    delivered: &[Option<SeqId>],
    now_ms: i64,
    sealed_at: impl Fn(&SegmentInfo) -> Option<i64>,
) -> usize {
    let Some(policy) = policy else { return 0 };
    let Some(floor) = delivered.iter().copied().min().flatten() else {
        return 0;
    };
    let Some((_, closed)) = segments.split_last() else {
        return 0;
    };
    let mut bytes: u128 = segments.iter().map(|s| u128::from(s.len)).sum();
    let mut count = 0;
    for segment in closed {
        if segment.last_id.is_none_or(|last| last > floor) {
            break;
        }
        let eligible = match policy {
            Retention::Gb(gb) => bytes > u128::from(gb.get()) * 1_000_000_000,
            Retention::Days(days) => sealed_at(segment).is_some_and(|at| {
                i128::from(now_ms) - i128::from(at) >= i128::from(days.get()) * 86_400_000
            }),
        };
        if !eligible {
            break;
        }
        count += 1;
        bytes -= u128::from(segment.len);
    }
    count
}

/// Under disk pressure (free space below the reserve, hole 57): the closed segments that may go
/// whatever the retention target says. Only the prefix every destination has delivered, and
/// never a segment sealed within `replay_window_ms` of `now_ms` (or one whose seal time is
/// unknown): the replay window stays whole. When this is zero and the disk is still low,
/// intake stays paused; nothing else is removed.
pub fn pressure_prefix(
    segments: &[SegmentInfo],
    delivered: &[Option<SeqId>],
    now_ms: i64,
    replay_window_ms: u64,
    sealed_at: impl Fn(&SegmentInfo) -> Option<i64>,
) -> usize {
    let Some(floor) = delivered.iter().copied().min().flatten() else {
        return 0;
    };
    let Some((_, closed)) = segments.split_last() else {
        return 0;
    };
    closed
        .iter()
        .take_while(|segment| {
            segment.last_id.is_some_and(|last| last <= floor)
                && sealed_at(segment).is_some_and(|at| {
                    i128::from(now_ms) - i128::from(at) >= i128::from(replay_window_ms)
                })
        })
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inventory() -> Vec<SegmentInfo> {
        (1..=4)
            .map(|id| SegmentInfo {
                first_id: SeqId::new(id).unwrap(),
                last_id: SeqId::new(id).ok(),
                path: id.to_string().into(),
                len: 500_000_000,
            })
            .collect()
    }

    #[test]
    fn size_counts_active_tail_and_stops_at_the_slowest_destination() {
        let segments = inventory();
        let gb = Some(Retention::Gb(1.try_into().unwrap()));
        let count = |floor: &[Option<SeqId>]| removable_prefix(gb, &segments, floor, 0, |_| None);
        assert_eq!(count(&[]), 0);
        assert_eq!(count(&[segments[3].last_id, None]), 0);
        assert_eq!(count(&[segments[0].last_id, segments[3].last_id]), 1);
        assert_eq!(count(&[segments[3].last_id]), 2);
    }

    #[test]
    fn age_keeps_active_tail_and_stops_at_first_unknown_or_recent_seal() {
        let segments = inventory();
        let days = Some(Retention::Days(1.try_into().unwrap()));
        let floor = [segments[3].last_id];
        let now = 86_400_000;
        assert_eq!(
            removable_prefix(days, &segments, &floor, now, |_| Some(0)),
            3
        );
        for date in [None, Some(1), Some(i64::MAX)] {
            assert_eq!(
                removable_prefix(days, &segments, &floor, now, |s| {
                    if s.first_id == SeqId::FIRST {
                        Some(0)
                    } else {
                        date
                    }
                }),
                1
            );
        }
        assert_eq!(
            removable_prefix(None, &segments, &floor, now, |_| Some(0)),
            0
        );
    }

    #[test]
    fn pressure_removes_only_delivered_history_outside_the_replay_window() {
        let segments = inventory();
        let week = 7 * 86_400_000;
        let now = 10 * 86_400_000;
        // Segment n sealed n days after the epoch: 1..3 are closed, 4 is the active tail.
        let sealed = |s: &SegmentInfo| Some(i64::try_from(s.first_id.get()).unwrap() * 86_400_000);
        let all = [segments[3].last_id];
        assert_eq!(pressure_prefix(&segments, &all, now, week, sealed), 3);
        // Day 3 is inside the window of the last week: it stays, and so does what follows.
        assert_eq!(
            pressure_prefix(&segments, &all, 9 * 86_400_000 + 1, week, sealed),
            2
        );
        // A destination that has delivered only segment 1 pins the rest.
        assert_eq!(
            pressure_prefix(
                &segments,
                &[segments[0].last_id, segments[3].last_id],
                now,
                week,
                sealed
            ),
            1
        );
        // Nothing delivered, an unknown seal time or an empty inventory removes nothing.
        assert_eq!(pressure_prefix(&segments, &[None], now, week, sealed), 0);
        assert_eq!(pressure_prefix(&segments, &all, now, week, |_| None), 0);
        assert_eq!(pressure_prefix(&[], &all, now, week, sealed), 0);
    }

    #[test]
    fn hostile_settings_are_refused() {
        for input in [
            r#"{"gb":0}"#,
            r#"{"days":-1}"#,
            r#"{"days":"5"}"#,
            r#"{"gb":0.1}"#,
            r#"{"gb":1,"days":1}"#,
            r#"{"days":18446744073709551616}"#,
            r#"{"hours":1}"#,
        ] {
            assert!(serde_json::from_str::<Retention>(input).is_err(), "{input}");
        }
    }
}
