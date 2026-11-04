//! What a source hands over (ADR 0007).

use crate::gap::DataGap;
use crate::reading::RawReading;
use crate::record::Record;

/// One item of a [`Source`](crate::Source)'s stream.
///
/// Readings and gaps share one stream, so their order is kept: a reading,
/// then the gap after it, then the next reading. A source can produce
/// nothing else; check results and tombstones never come from a source.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum SourceEvent {
    /// A reading as received.
    Reading(RawReading),
    /// No data can exist for a channel over a span of time.
    Gap(DataGap),
}

impl From<SourceEvent> for Record {
    /// The record the pipeline stores for this event.
    fn from(event: SourceEvent) -> Self {
        match event {
            SourceEvent::Reading(reading) => Record::RawPayload(reading),
            SourceEvent::Gap(gap) => Record::DataGap(gap),
        }
    }
}
