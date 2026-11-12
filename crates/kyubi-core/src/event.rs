//! What a source hands over (ADR 0007).

use crate::gap::DataGap;
use crate::reading::RawReading;
use crate::record::Record;

/// One item of a [`Source`](crate::Source)'s stream.
///
/// Readings, gaps and host lifecycle evidence share one stream: a reading,
/// then the gap after it, then the next reading. A source can produce
/// no check results or tombstones. Only the host can construct lifecycle evidence.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum SourceEvent {
    /// A reading as received.
    Reading(RawReading),
    /// No data can exist for a channel over a span of time.
    Gap(DataGap),
    /// Host-owned source outage evidence; never supplied by a package.
    Lifecycle(crate::source_lifecycle::SourceLifecycle),
}

impl From<SourceEvent> for Record {
    /// The record the pipeline stores for this event.
    fn from(event: SourceEvent) -> Self {
        match event {
            SourceEvent::Reading(reading) => Record::RawPayload(reading),
            SourceEvent::Gap(gap) => Record::DataGap(gap),
            SourceEvent::Lifecycle(event) => Record::SourceLifecycle(event),
        }
    }
}
