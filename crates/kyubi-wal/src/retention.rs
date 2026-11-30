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
