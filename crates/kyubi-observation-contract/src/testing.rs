//! Disposable evidence fixtures for contract consumers.
#![allow(clippy::unwrap_used)]
use crate::*;
/// A valid receipt carrying the exact supplied last observation.
pub fn receipt(last: RawReading, count: u64) -> FoldedReadings {
    FoldedReadings {
        channel: last.channel.id(),
        baseline: SeqId::FIRST,
        count,
        since: last.t_wall,
        until: last.t_wall,
        run: last.run,
        first_mono: last.t_mono.get(),
        last_mono: last.t_mono.get(),
        policy: Hash32::from_bytes([0; 32]),
        message_ids: last.source_id.clone().into_iter().collect(),
        last,
    }
}
