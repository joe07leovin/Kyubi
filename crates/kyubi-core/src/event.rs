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
    /// One replayable batch; all events and the position must append atomically.
    Batch {
        /// Ordered events admitted with this boundary.
        events: Vec<SourceEvent>,
        /// Host-owned identity and time with the opaque package token.
        position: crate::source_position::SourcePosition,
    },
    /// A reading as received.
    Reading(RawReading),
    /// No data can exist for a channel over a span of time.
    Gap(DataGap),
    /// Host-owned source outage evidence; never supplied by a package.
    Lifecycle(crate::source_lifecycle::SourceLifecycle),
}

impl SourceEvent {
    /// Flatten one source batch without changing event order. The caller retains its atomic boundary.
    pub fn into_records(self) -> Vec<Record> {
        match self {
            Self::Reading(r) => vec![Record::RawPayload(r)],
            Self::Gap(r) => vec![Record::DataGap(r)],
            Self::Lifecycle(r) => vec![Record::SourceLifecycle(r)],
            Self::Batch { events, position } => {
                let mut records = events
                    .into_iter()
                    .flat_map(Self::into_records)
                    .collect::<Vec<_>>();
                records.push(Record::SourcePosition(position));
                records
            }
        }
    }
}

impl TryFrom<SourceEvent> for Record {
    type Error = SourceEvent;
    /// A replay batch cannot be turned into one record or silently split.
    fn try_from(event: SourceEvent) -> Result<Self, Self::Error> {
        match event {
            SourceEvent::Reading(r) => Ok(Self::RawPayload(r)),
            SourceEvent::Gap(r) => Ok(Self::DataGap(r)),
            SourceEvent::Lifecycle(r) => Ok(Self::SourceLifecycle(r)),
            batch @ SourceEvent::Batch { .. } => Err(batch),
        }
    }
}
