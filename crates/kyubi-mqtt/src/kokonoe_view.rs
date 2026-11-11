//! Kokonoe's compacted view (ADR 0018, M6 step 5): per state topic, the latest
//! sealed value or gap, rebuilt from the log. Broker-agnostic, no I/O.
//!
//! The view decides `retain`. A record is retained only when it becomes the
//! latest under [`replaces_latest`] **and** its `seq` is past every record the
//! view has already seen. A redelivery (republished after an ack timeout or a
//! lost session) or a replay after resuming from an older position (a missing
//! or untrusted position file resumes from record 1) has a `seq` the view has
//! already seen, so it is published without `retain` and never moves a
//! retained value backwards. Subscribers recognise it by its `seq` and drop it.
//! The view itself is republished, retained, at birth.

use std::collections::BTreeMap;

use crate::kokonoe_payload::{Latest, replaces_latest};
use kyubi_core::id::SeqId;

/// The latest message of one state topic.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ViewEntry {
    seq: SeqId,
    latest: Latest,
    payload: Vec<u8>,
}

impl ViewEntry {
    /// The record that holds the latest.
    pub fn seq(&self) -> SeqId {
        self.seq
    }

    /// What the forward-only rule knows about it.
    pub fn latest(&self) -> &Latest {
        &self.latest
    }

    /// The message bytes, as published.
    pub fn payload(&self) -> &[u8] {
        &self.payload
    }
}

/// Per state topic, the latest value or gap (ADR 0018, Birth).
#[derive(Debug, Clone, Default)]
pub struct CompactedView {
    entries: BTreeMap<String, ViewEntry>,
    through: Option<SeqId>,
}

impl CompactedView {
    /// An empty view.
    pub fn new() -> Self {
        Self::default()
    }

    /// The highest `seq` the view has seen.
    pub fn through(&self) -> Option<SeqId> {
        self.through
    }

    /// Whether record `seq`, making `latest` on `topic`, is published
    /// retained: it is new to the view and [`replaces_latest`] says so.
    pub fn retains(&self, topic: &str, seq: SeqId, latest: &Latest) -> bool {
        if self.through.is_some_and(|t| seq <= t) {
            return false;
        }
        replaces_latest(self.entries.get(topic).map(|e| &e.latest), latest)
    }

    /// Records that record `seq` was published (or read while rebuilding)
    /// to `topic`; `latest` is `None` for a message that is not a value or
    /// a gap. Returns whether it became the latest (see [`Self::retains`]).
    pub fn observe(
        &mut self,
        topic: &str,
        seq: SeqId,
        latest: Option<Latest>,
        payload: &[u8],
    ) -> bool {
        let became = latest.is_some_and(|l| self.retains(topic, seq, &l));
        if let (true, Some(latest)) = (became, latest) {
            self.entries.insert(
                topic.to_owned(),
                ViewEntry {
                    seq,
                    latest,
                    payload: payload.to_vec(),
                },
            );
        }
        self.through = self.through.max(Some(seq));
        became
    }

    /// Every entry, by topic.
    pub fn entries(&self) -> impl Iterator<Item = (&str, &ViewEntry)> {
        self.entries.iter().map(|(t, e)| (t.as_str(), e))
    }

    /// The entry of `topic`.
    pub fn get(&self, topic: &str) -> Option<&ViewEntry> {
        self.entries.get(topic)
    }

    /// How many topics the view holds.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the view holds nothing.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kokonoe_payload::Origin;
    use kyubi_core::time::TimestampMs;

    fn s(n: u64) -> SeqId {
        SeqId::new(n).unwrap_or_else(|_| unreachable!())
    }

    fn live(ms: i64) -> Latest {
        Latest::Value {
            origin: Origin::Live,
            time: TimestampMs::new(ms),
        }
    }

    fn backfill(ms: i64) -> Latest {
        Latest::Value {
            origin: Origin::Backfill,
            time: TimestampMs::new(ms),
        }
    }

    const T: &str = "kokonoe/a/state";

    #[test]
    fn resume_from_record_1_does_not_move_the_retained_value_backwards() {
        let mut view = CompactedView::new();
        for n in 1..=3 {
            assert!(view.observe(T, s(n), Some(live(n as i64 * 10)), &[n as u8]));
        }
        // Position file lost: records 1..=3 are read again.
        for n in 1..=3 {
            assert!(!view.retains(T, s(n), &live(n as i64 * 10)));
            assert!(!view.observe(T, s(n), Some(live(n as i64 * 10)), &[n as u8]));
        }
        let entry = view.get(T).unwrap_or_else(|| unreachable!());
        assert_eq!((entry.seq(), entry.payload()), (s(3), &[3u8][..]));
    }

    #[test]
    fn a_redelivery_is_never_retained_even_if_it_would_replace() {
        let mut view = CompactedView::new();
        view.observe(T, s(5), Some(live(50)), b"5");
        // Another topic's record 4, redelivered after record 5 was seen.
        assert!(!view.retains("kokonoe/b/state", s(4), &live(40)));
        assert!(view.retains("kokonoe/b/state", s(6), &live(40)));
    }

    #[test]
    fn only_a_record_that_replaces_the_latest_is_retained() {
        let mut view = CompactedView::new();
        view.observe(T, s(1), Some(live(100)), b"1");
        assert!(!view.observe(T, s(2), Some(backfill(50)), b"2"));
        assert!(!view.observe(T, s(3), None, b"recovery"));
        assert!(view.observe(T, s(4), Some(backfill(100)), b"4"));
        assert_eq!(view.get(T).map(ViewEntry::seq), Some(s(4)));
        assert_eq!((view.len(), view.through()), (1, Some(s(4))));
    }
}
