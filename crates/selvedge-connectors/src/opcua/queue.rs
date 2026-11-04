//! The bounded queue between the library's notification callback and the
//! device's event stream (ADR 0008, "Gaps").
//!
//! The callback runs inside the session's event loop and must never block
//! it, so [`Inbox::push`] never waits. When the queue is full, the value is
//! dropped, counted and logged, and an overflow mark is placed where the
//! value would have been. The consumer meets the mark exactly there: after
//! every value queued before the drop, before any value queued after it.
//! So the stream shows the channel's last reading, then the gap, then its
//! next reading. Never silence.
//!
//! Further drops of the same channel join its open mark as long as no newer
//! value of that channel was queued in between, so one gap covers them all.

use std::collections::VecDeque;
use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use opcua::types::DataValue;
use selvedge_core::TimestampMs;
use tokio::sync::Notify;

use super::mapping::Received;

/// A channel's position in the device's channel list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(super) struct ChannelIndex(pub(super) usize);

/// What the consumer takes from the queue.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Delivery {
    /// A value as the library handed it over, with when it was received.
    Value {
        channel: ChannelIndex,
        value: DataValue,
        received: Received,
    },
    /// Values of `channel` were dropped because the queue was full.
    Overflow {
        channel: ChannelIndex,
        /// Receive time of the channel's last value before the drop, or
        /// when the queue was created if there was none.
        last_seen: TimestampMs,
        /// Receive time of the last value dropped.
        until: TimestampMs,
        /// How many values were dropped.
        dropped: u64,
    },
}

/// Drops since the queue was created. Shared with whoever reports them.
#[derive(Debug, Default)]
pub struct OverflowCounters {
    dropped: AtomicU64,
    gaps: AtomicU64,
}

impl OverflowCounters {
    /// Values dropped because the queue was full.
    pub fn dropped(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }

    /// Overflow gaps handed to the consumer; each covers one or more drops.
    pub fn gaps(&self) -> u64 {
        self.gaps.load(Ordering::Relaxed)
    }
}

/// The memory one queued value takes, estimated conservatively from the
/// value's *decoded* in-memory form rather than its wire encoding: its slot in
/// the queue, plus every string, byte string, array element and nested value it
/// owns. An array holds a full [`Variant`](opcua::types::Variant) per element
/// (`Vec<Variant>`), so a large array of small scalars (booleans, bytes) costs
/// far more in memory than on the wire; counting the decoded form is what lets
/// the byte cap actually bound real memory. A single value larger than the byte
/// cap is dropped on its own (the per-value limit; see [`Inbox::push`]).
pub(super) fn value_bytes(value: &DataValue) -> usize {
    const SLOT: usize = std::mem::size_of::<(u64, ChannelIndex, DataValue, Received, usize)>();
    SLOT + value.value.as_ref().map_or(0, variant_heap)
}

/// Heap bytes a variant owns, counted conservatively. The variant's own inline
/// size is counted by its holder: the queue slot for the whole value, or the
/// parent array's backing store for a nested element.
fn variant_heap(variant: &opcua::types::Variant) -> usize {
    use opcua::types::{Array, Variant};
    let element = std::mem::size_of::<Variant>();
    match variant {
        // A null string reports length -1; clamp to 0.
        Variant::String(s) => usize::try_from(s.len()).unwrap_or(0),
        Variant::ByteString(b) => b.len(),
        Variant::Variant(inner) => element + variant_heap(inner),
        Variant::Array(array) => {
            std::mem::size_of::<Array>()
                + array
                    .values
                    .iter()
                    .map(|v| element + variant_heap(v))
                    .sum::<usize>()
        }
        _ => 0,
    }
}

/// Creates a queue holding at most `capacity` values. `last_seen` gives,
/// by channel index, the receive time of each channel's last reading before
/// this queue, where a gap of a channel with nothing queued yet starts;
/// channels without one start at `created`.
pub(super) fn bounded(
    capacity: NonZeroUsize,
    created: TimestampMs,
    last_seen: &[TimestampMs],
) -> (Inbox, Outbox) {
    let shared = Arc::new(Shared {
        state: Mutex::new(State {
            capacity: capacity.get(),
            byte_cap: usize::MAX,
            bytes: 0,
            created,
            values: VecDeque::new(),
            marks: VecDeque::new(),
            next_seq: 1,
            taken_through: 0,
            // Sequence number 0: before anything this queue holds.
            last_queued: last_seen.iter().map(|&t| Some((0, t))).collect(),
            closed: false,
        }),
        ready: Notify::new(),
        counters: Arc::new(OverflowCounters::default()),
    });
    (
        Inbox {
            shared: shared.clone(),
        },
        Outbox { shared },
    )
}

struct Shared {
    state: Mutex<State>,
    ready: Notify,
    counters: Arc<OverflowCounters>,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        // A panic while holding the lock leaves a consistent queue: every
        // change below is a single push or pop.
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

struct State {
    capacity: usize,
    /// Most bytes the queued values may take, all channels together.
    byte_cap: usize,
    /// Bytes the queued values take now, estimated by [`value_bytes`].
    bytes: usize,
    created: TimestampMs,
    /// Queued values, oldest first, each with its sequence number and size.
    values: VecDeque<(u64, ChannelIndex, DataValue, Received, usize)>,
    /// Open overflow marks, in order of `after`.
    marks: VecDeque<Mark>,
    /// The sequence number the next queued value gets.
    next_seq: u64,
    /// Every value with a sequence number up to this one has been taken.
    taken_through: u64,
    /// Per channel: the sequence number and receive time of its last queued
    /// value.
    last_queued: Vec<Option<(u64, TimestampMs)>>,
    closed: bool,
}

/// Dropped values of one channel, delivered after the value with sequence
/// number `after`.
struct Mark {
    after: u64,
    channel: ChannelIndex,
    last_seen: TimestampMs,
    until: TimestampMs,
    dropped: u64,
}

impl State {
    fn last_queued(&mut self, channel: ChannelIndex) -> &mut Option<(u64, TimestampMs)> {
        if self.last_queued.len() <= channel.0 {
            self.last_queued.resize(channel.0 + 1, None);
        }
        &mut self.last_queued[channel.0]
    }
}

/// The producer side, held by the notification callback. Dropping it closes
/// the queue: the consumer then takes what is left and ends.
pub(super) struct Inbox {
    shared: Arc<Shared>,
}

impl Inbox {
    /// Queues a value, or drops it and marks the gap when there is no room:
    /// the queue is at its value capacity, or its decoded memory
    /// ([`value_bytes`]) would pass the byte cap. A single value whose own
    /// decoded size is over the byte cap never fits, so it is always dropped
    /// (the per-value limit). Never waits.
    pub(super) fn push(&self, channel: ChannelIndex, value: DataValue, received: Received) {
        let mut state = self.shared.lock();
        let size = value_bytes(&value);
        if state.values.len() < state.capacity && state.bytes.saturating_add(size) <= state.byte_cap
        {
            let seq = state.next_seq;
            state.next_seq += 1;
            state.bytes += size;
            *state.last_queued(channel) = Some((seq, received.t_wall));
            state
                .values
                .push_back((seq, channel, value, received, size));
        } else {
            self.drop_value(&mut state, channel, received.t_wall);
        }
        drop(state);
        self.shared.ready.notify_one();
    }

    fn drop_value(&self, state: &mut State, channel: ChannelIndex, at: TimestampMs) {
        self.shared.counters.dropped.fetch_add(1, Ordering::Relaxed);
        let created = state.created;
        let last = *state.last_queued(channel);
        let after = state.next_seq - 1;
        // Join the channel's open mark if no newer value of it was queued
        // since: the gap then still sits right after its last value.
        let joinable = state
            .marks
            .iter_mut()
            .rev()
            .find(|m| m.channel == channel)
            .filter(|m| last.is_none_or(|(seq, _)| seq <= m.after));
        match joinable {
            Some(mark) => {
                mark.until = at;
                mark.dropped += 1;
            }
            None => {
                tracing::warn!(
                    channel = channel.0,
                    "the delivery queue is full ({} values, {} bytes; at most {} values, {} bytes): dropping values of this channel; an Overflow gap follows",
                    state.values.len(),
                    state.bytes,
                    state.capacity,
                    state.byte_cap
                );
                state.marks.push_back(Mark {
                    after,
                    channel,
                    last_seen: last.map_or(created, |(_, t)| t),
                    until: at,
                    dropped: 1,
                });
            }
        }
    }
}

impl Inbox {
    /// Closes the queue now: the consumer takes what is left and ends.
    pub(super) fn close(&self) {
        self.shared.lock().closed = true;
        self.shared.ready.notify_one();
    }
}

impl Drop for Inbox {
    fn drop(&mut self) {
        self.close();
    }
}

/// The consumer side.
pub(super) struct Outbox {
    shared: Arc<Shared>,
}

impl Outbox {
    /// How many values the queue holds at most.
    pub(super) fn capacity(&self) -> NonZeroUsize {
        NonZeroUsize::new(self.shared.lock().capacity).unwrap_or(NonZeroUsize::MIN)
    }

    /// Changes how many values the queue holds at most, for values pushed
    /// from now on. Values already queued stay, even above a smaller
    /// capacity.
    pub(super) fn set_capacity(&self, capacity: NonZeroUsize) {
        self.shared.lock().capacity = capacity.get();
    }

    /// Caps the memory the queued values take, all channels together, in
    /// bytes as [`value_bytes`] estimates them: past it a value is dropped
    /// and an Overflow gap marked, as when the queue is full. Never
    /// unbounded growth, however many items or values per publish.
    pub(super) fn set_byte_cap(&self, bytes: NonZeroUsize) {
        self.shared.lock().byte_cap = bytes.get();
    }

    /// Bytes the queued values take now, as estimated.
    #[cfg(test)]
    pub(super) fn bytes(&self) -> usize {
        self.shared.lock().bytes
    }

    /// The next delivery, waiting for one; `None` once the inbox is gone and
    /// everything has been taken.
    pub(super) async fn next(&mut self) -> Option<Delivery> {
        loop {
            if let Some(next) = self.try_next() {
                return next;
            }
            self.shared.ready.notified().await;
        }
    }

    /// The next delivery if one is ready: `Some(None)` when the queue is
    /// closed and empty, `None` when the caller should wait.
    pub(super) fn try_next(&mut self) -> Option<Option<Delivery>> {
        let mut state = self.shared.lock();
        if state
            .marks
            .front()
            .is_some_and(|m| m.after <= state.taken_through)
        {
            let mark = state.marks.pop_front()?;
            self.shared.counters.gaps.fetch_add(1, Ordering::Relaxed);
            return Some(Some(Delivery::Overflow {
                channel: mark.channel,
                last_seen: mark.last_seen,
                until: mark.until,
                dropped: mark.dropped,
            }));
        }
        if let Some((seq, channel, value, received, size)) = state.values.pop_front() {
            state.taken_through = seq;
            state.bytes -= size;
            return Some(Some(Delivery::Value {
                channel,
                value,
                received,
            }));
        }
        // A mark always follows a queued value, so with no values left every
        // mark has been handed over.
        if state.closed { Some(None) } else { None }
    }

    /// The drop counters, to report.
    pub(super) fn counters(&self) -> Arc<OverflowCounters> {
        self.shared.counters.clone()
    }
}

#[cfg(test)]
mod tests {
    use opcua::types::Variant;
    use selvedge_core::{MonoNs, RunId};

    use super::*;

    const A: ChannelIndex = ChannelIndex(0);
    const B: ChannelIndex = ChannelIndex(1);

    fn at(ms: i64) -> Received {
        Received {
            run: RunId::new(1),
            t_wall: TimestampMs::new(ms),
            t_mono: MonoNs::new(u64::try_from(ms).unwrap() * 1_000_000),
        }
    }

    fn value(n: i32) -> DataValue {
        DataValue::value_only(Variant::Int32(n))
    }

    fn queue(capacity: usize) -> (Inbox, Outbox) {
        bounded(
            NonZeroUsize::new(capacity).unwrap(),
            TimestampMs::new(0),
            &[],
        )
    }

    /// Everything the outbox holds, as compact text.
    fn drain(outbox: &mut Outbox) -> Vec<String> {
        take(outbox, usize::MAX)
    }

    /// Up to `n` deliveries, as compact text.
    fn take(outbox: &mut Outbox, n: usize) -> Vec<String> {
        let mut out = Vec::new();
        while out.len() < n
            && let Some(Some(delivery)) = outbox.try_next()
        {
            out.push(match delivery {
                Delivery::Value {
                    channel, received, ..
                } => format!("{}@{}", channel.0, received.t_wall.get()),
                Delivery::Overflow {
                    channel,
                    last_seen,
                    until,
                    dropped,
                } => format!(
                    "gap {} {}..{} x{dropped}",
                    channel.0,
                    last_seen.get(),
                    until.get()
                ),
            });
        }
        out
    }

    #[test]
    fn a_new_capacity_applies_to_values_pushed_after_it() {
        let (inbox, mut outbox) = queue(2);
        inbox.push(A, value(1), at(10));
        inbox.push(A, value(2), at(11));
        outbox.set_capacity(NonZeroUsize::new(3).unwrap());
        assert_eq!(outbox.capacity().get(), 3);
        inbox.push(A, value(3), at(12));
        inbox.push(A, value(4), at(13)); // dropped
        // Smaller than what is queued: those stay, new values are dropped.
        outbox.set_capacity(NonZeroUsize::MIN);
        inbox.push(B, value(5), at(14)); // dropped
        assert_eq!(
            drain(&mut outbox),
            ["0@10", "0@11", "0@12", "gap 0 12..13 x1", "gap 1 0..14 x1"]
        );
    }

    #[test]
    fn values_come_out_in_order() {
        let (inbox, mut outbox) = queue(4);
        inbox.push(A, value(1), at(10));
        inbox.push(B, value(2), at(11));
        inbox.push(A, value(3), at(12));
        assert_eq!(drain(&mut outbox), ["0@10", "1@11", "0@12"]);
    }

    #[test]
    fn a_dropped_value_becomes_a_gap_right_after_the_channels_last_value() {
        let (inbox, mut outbox) = queue(2);
        inbox.push(A, value(1), at(10));
        inbox.push(B, value(2), at(11));
        inbox.push(A, value(3), at(12)); // dropped
        inbox.push(A, value(4), at(13)); // dropped, joins the gap
        let counters = outbox.counters();
        assert_eq!(counters.dropped(), 2);
        assert_eq!(drain(&mut outbox), ["0@10", "1@11", "gap 0 10..13 x2"]);
        assert_eq!(counters.gaps(), 1);
        // Room again: the next value follows the gap.
        inbox.push(A, value(5), at(14));
        assert_eq!(drain(&mut outbox), ["0@14"]);
    }

    #[test]
    fn values_queued_after_a_drop_come_after_its_gap() {
        let (inbox, mut outbox) = queue(2);
        inbox.push(A, value(1), at(10));
        inbox.push(B, value(2), at(11));
        inbox.push(B, value(3), at(12)); // dropped
        assert_eq!(take(&mut outbox, 1), ["0@10"]);
        // One slot free: a newer B is queued behind the gap.
        inbox.push(B, value(4), at(13));
        assert_eq!(drain(&mut outbox), ["1@11", "gap 1 11..12 x1", "1@13"]);
    }

    #[test]
    fn a_drop_after_a_newer_value_is_a_new_gap() {
        let (inbox, mut outbox) = queue(2);
        inbox.push(A, value(1), at(10));
        inbox.push(B, value(2), at(11));
        inbox.push(A, value(3), at(12)); // dropped: gap 1
        assert_eq!(take(&mut outbox, 1), ["0@10"]);
        inbox.push(A, value(4), at(13)); // queued after gap 1
        inbox.push(A, value(5), at(14)); // dropped: gap 2, after 0@13
        assert_eq!(
            drain(&mut outbox),
            ["1@11", "gap 0 10..12 x1", "0@13", "gap 0 13..14 x1"]
        );
        assert_eq!(outbox.counters().gaps(), 2);
    }

    #[test]
    fn a_channel_with_no_value_yet_counts_from_the_queue_creation() {
        let (inbox, mut outbox) = queue(1);
        inbox.push(A, value(1), at(10));
        inbox.push(B, value(2), at(11)); // dropped, B never queued
        assert_eq!(drain(&mut outbox), ["0@10", "gap 1 0..11 x1"]);
    }

    #[test]
    fn the_byte_cap_bounds_memory_across_channels_with_overflow_marks() {
        let (inbox, mut outbox) = queue(1_000_000);
        let one = value_bytes(&value(0));
        // Room for three values, whatever the channel.
        outbox.set_byte_cap(NonZeroUsize::new(3 * one).unwrap());
        inbox.push(A, value(1), at(10));
        inbox.push(B, value(2), at(11));
        inbox.push(A, value(3), at(12));
        inbox.push(B, value(4), at(13)); // over the cap: dropped
        inbox.push(A, value(5), at(14)); // dropped
        assert_eq!(outbox.bytes(), 3 * one);
        assert_eq!(
            drain(&mut outbox),
            ["0@10", "1@11", "0@12", "gap 1 11..13 x1", "gap 0 12..14 x1"]
        );
        assert_eq!(outbox.bytes(), 0);
        // Taken out, the room is there again.
        inbox.push(A, value(6), at(15));
        assert_eq!(drain(&mut outbox), ["0@15"]);
    }

    #[test]
    fn text_counts_toward_the_byte_cap() {
        let short = DataValue::value_only(Variant::from("a"));
        let long = DataValue::value_only(Variant::from("a".repeat(10_000)));
        assert!(value_bytes(&long) >= value_bytes(&short) + 9_999);
    }

    #[test]
    fn decoded_size_counts_arrays_byte_strings_and_nesting() {
        use std::mem::size_of;
        // In memory an array holds a full Variant per element, so a bool or
        // byte array costs ~size_of::<Variant>() each, not one wire byte.
        let per = size_of::<Variant>();
        let bools = DataValue::value_only(Variant::from(vec![true; 10_000]));
        assert!(
            value_bytes(&bools) >= 10_000 * per,
            "{}",
            value_bytes(&bools)
        );
        let bytes_array = DataValue::value_only(Variant::from(vec![0u8; 10_000]));
        assert!(
            value_bytes(&bytes_array) >= 10_000 * per,
            "{}",
            value_bytes(&bytes_array)
        );
        // A byte string is a single Vec<u8>, so ~len bytes.
        let byte_string =
            DataValue::value_only(Variant::from(opcua::types::ByteString::from(vec![
                0u8;
                10_000
            ])));
        assert!(value_bytes(&byte_string) >= 10_000);
        let array = DataValue::value_only(Variant::from(vec![1.0f64; 5_000]));
        assert!(value_bytes(&array) >= 5_000 * per);
        let nested =
            DataValue::value_only(Variant::Variant(Box::new(Variant::from(vec![0u32; 5_000]))));
        assert!(value_bytes(&nested) >= 5_000 * per);
    }

    #[test]
    fn a_slow_consumer_is_bounded_by_decoded_memory_not_wire_size() {
        use std::mem::size_of;
        // A bool array is ~10 KB on the wire but ~10_000 Variants in memory.
        let big = || DataValue::value_only(Variant::from(vec![true; 10_000]));
        let real = 10_000 * size_of::<Variant>();
        assert!(
            value_bytes(&big()) >= real,
            "estimate {} underestimates real memory {real}",
            value_bytes(&big())
        );
        let (inbox, mut outbox) = queue(1_000_000);
        let cap = 8 * value_bytes(&big());
        outbox.set_byte_cap(NonZeroUsize::new(cap).unwrap());
        // A stalled consumer: nothing is taken while 1000 arrays arrive.
        for i in 0..1_000 {
            inbox.push(A, big(), at(10 + i));
        }
        assert!(outbox.bytes() <= cap, "{} > {cap}", outbox.bytes());
        let kept = drain(&mut outbox)
            .iter()
            .filter(|d| !d.starts_with("gap"))
            .count();
        // Real decoded memory held never passed the cap.
        assert!(kept * real <= cap, "{kept} values * {real} > {cap}");
        assert!(outbox.counters().dropped() > 0);
    }

    #[test]
    fn a_single_value_larger_than_the_byte_cap_is_dropped() {
        let big = DataValue::value_only(Variant::from(vec![true; 100_000]));
        let (inbox, mut outbox) = queue(1_000_000);
        // Cap below one value's decoded size: it can never fit, even alone.
        outbox.set_byte_cap(NonZeroUsize::new(value_bytes(&big) / 2).unwrap());
        inbox.push(A, big, at(10));
        assert_eq!(drain(&mut outbox), ["gap 0 0..10 x1"]);
        assert_eq!(outbox.counters().dropped(), 1);
    }

    #[test]
    fn a_channel_seen_before_this_queue_counts_from_that_reading() {
        // B's last reading came through an earlier subscription, at 7.
        let (inbox, mut outbox) = bounded(
            NonZeroUsize::new(1).unwrap(),
            TimestampMs::new(0),
            &[TimestampMs::new(5), TimestampMs::new(7)],
        );
        inbox.push(A, value(1), at(10));
        inbox.push(B, value(2), at(11)); // dropped
        inbox.push(B, value(3), at(12)); // dropped, joins
        assert_eq!(drain(&mut outbox), ["0@10", "gap 1 7..12 x2"]);
    }

    #[test]
    fn closing_hands_over_everything_then_ends() {
        let (inbox, mut outbox) = queue(1);
        inbox.push(A, value(1), at(10));
        inbox.push(A, value(2), at(11)); // dropped
        drop(inbox);
        assert_eq!(drain(&mut outbox), ["0@10", "gap 0 10..11 x1"]);
        assert!(matches!(outbox.try_next(), Some(None)));
    }

    #[tokio::test]
    async fn the_consumer_waits_for_values() {
        let (inbox, mut outbox) = queue(4);
        let consumer = tokio::spawn(async move {
            let mut seen = Vec::new();
            while let Some(delivery) = outbox.next().await {
                if let Delivery::Value { received, .. } = delivery {
                    seen.push(received.t_wall.get());
                }
            }
            seen
        });
        tokio::task::yield_now().await;
        inbox.push(A, value(1), at(10));
        inbox.push(A, value(2), at(11));
        drop(inbox);
        assert_eq!(consumer.await.unwrap(), [10, 11]);
    }
}
