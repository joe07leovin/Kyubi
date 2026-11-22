#![deny(
    missing_debug_implementations,
    clippy::allow_attributes_without_reason,
    clippy::missing_errors_doc,
    clippy::missing_panics_doc
)]
//! Kyubi Lite domain core.
//!
//! Holds the domain types (channels, readings, gaps, records, envelopes, the
//! hash chain, alarms) and the port traits exposed at the crate root. This crate performs no I/O
//! and depends on no async runtime or protocol crate; adapters live in their
//! own crates and depend only on this one.

/// Defines a non-empty UTF-8 identifier newtype.
macro_rules! text_id {
    ($(#[$meta:meta])* $name:ident, $kind:literal) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub struct $name(String);

        impl $name {
            /// Creates the identifier. Fails if `value` is empty.
            ///
            /// # Errors
            /// The supplied identifier is empty.
            pub fn new(value: impl Into<String>) -> Result<Self, $crate::error::ValueError> {
                let value = value.into();
                if value.is_empty() {
                    return Err($crate::error::ValueError::EmptyText { kind: $kind });
                }
                Ok(Self(value))
            }

            /// Returns the identifier as a string slice.
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(&self.0)
            }
        }
    };
}

mod alarm;
mod chain;
mod channel;
mod encoding;
mod envelope;
mod error;
mod event;
mod gap;
mod id;
mod import;
/// Record kinds: the table, named kinds and the owner-only codec.
pub mod kinds;
mod log;
mod measurement;
mod ports;
mod reading;
mod record;
#[cfg(feature = "test-support")]
pub mod testing;
mod time;
/// Translation activation evidence in the raw chain.
pub mod translation;

pub use alarm::{Alarm, AlarmKind, AlarmSite, Collapser, Delivery, Severity};
pub use chain::{Chain, ChainHead, verify, verify_from};
pub use channel::{
    ChannelAddress, ChannelId, DeviceId, PayloadEncoding, ScalarValue, SourceChannel,
};
pub use encoding::{Decoder, Encoder};
pub use envelope::{Envelope, SiteUnknown};
pub use error::{
    AdapterError, ChainError, ChainFault, DecodeError, EnvelopeError, ImportError, LogStoreError,
    ReadError, SinkError, SourceError, ValueError,
};
pub use event::SourceEvent;
pub use gap::{DataGap, GapCause};
pub use id::{Hash32, Limit, SeqId};
pub use import::{ImportPlan, ImportReceipt, plan_import};
pub use kinds::{DeliveryGate, Kind, KindOwner, KindOwners, NamedKind, RecordKind, Undeclared};
pub use log::{EdgeId, LogId, LogKind, RecordRef};
pub use measurement::{EngineeringRange, UnitOfMeasure, ucum_well_formed};
pub use ports::{
    AlarmSink, BoxFuture, BoxStream, Check, ConnectionPreviewDraft, ConnectionReview,
    DeclarationSection, LogImport, LogReplay, LogReplaySource, LogStore, RowReader, Sink, Source,
    WorkspaceReference, WorkspaceReferenceEntry, WorkspaceReferenceKind, WorkspaceStoragePaths,
};
pub use reading::{
    LateDelivery, LateReason, Payload, QualityClass, RawReading, SourceMessageId, SourceQuality,
};
pub use record::{
    ActorId, CheckId, CheckOutcome, Record, RecordType, TombstoneReason, UnknownRecord,
};
pub use time::{DAY_MS, HOUR_MS, MINUTE_MS, MonoNs, RunId, SECOND_MS, TimeSpan, TimestampMs};

pub mod source_lifecycle;
/// Source replay boundaries and durable receipt port.
pub mod source_position;
