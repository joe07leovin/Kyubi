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

/// Entrance decisions sealed in the access log.
pub mod access_audit;
pub mod adapter;
pub mod adapter_capabilities;
pub mod adapter_sink;
pub mod adapter_source;
pub mod adapter_write;
mod alarm;
mod backfill;
pub mod business;
pub mod business_action;
pub mod business_action_audit;
pub mod business_execution;
mod chain;
mod channel;
pub mod command;
pub mod command_execution;
pub mod configuration;
pub mod connection_setup;
pub mod context;
mod context_audit;
/// Confirmed temporal context evidence and projections.
pub mod context_rows;
pub mod discovery;
mod encoding;
mod envelope;
mod error;
mod event;
mod gap;
mod gap_recovery;
mod id;
mod import;
/// Record kinds: the table, named kinds and the owner-only codec.
pub mod kinds;
mod kokonoe_position;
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
pub use backfill::{
    BackfillConfig, BackfillPlan, DEFAULT_DEDUPE_SKEW, DedupeKey, DedupeMatch, DedupeWindow,
    HistorySupport, PlanCapacityExceeded, TimeSpan, backfill_span, link_outcome, pending_gaps,
    plan_backfill, plan_backfill_bounded, plan_pending, split_span,
};
pub use chain::{Chain, ChainHead, verify, verify_from};
pub use channel::{
    ChannelAddress, ChannelId, DeviceId, PayloadEncoding, ScalarValue, SourceChannel,
};
pub use context_audit::{ApprovedBy, MappingChange, Provenance};
pub use encoding::{Decoder, Encoder};
pub use envelope::Envelope;
pub use error::{
    AdapterError, ChainError, ChainFault, DecodeError, EnvelopeError, ImportError, LogStoreError,
    MappingApplyError, ReadError, SinkError, SourceError, ValueError,
};
pub use event::SourceEvent;
pub use gap::{DataGap, GapCause};
pub use gap_recovery::{
    ConflictExample, Conflicts, DedupeSummary, GapRecovery, NotRecoverableReason, PartialReason,
    RecoveredValues, RecoveryOutcome,
};
pub use id::{Hash32, Limit, SeqId};
pub use import::{ImportPlan, ImportReceipt, plan_import};
pub use kinds::{Kind, NamedKind, RecordKind};
pub use kokonoe_position::{
    AckTracker, KokonoePosition, OutOfOrder, POSITION_LEN, POSITION_MAGIC, POSITION_VERSION,
    PositionError,
};
pub use log::{EdgeId, LogId, LogKind, RecordRef};
pub use measurement::{EngineeringRange, UnitOfMeasure, ucum_well_formed};
pub use ports::{
    AlarmSink, BoxFuture, BoxStream, Check, ConnectionPreviewDraft, ConnectionReview,
    DeclarationSection, LogImport, LogReplay, LogReplaySource, LogStore, MappingApply, RowReader,
    Sink, Source, WorkspaceReference, WorkspaceReferenceEntry, WorkspaceReferenceKind,
    WorkspaceStoragePaths,
};
pub use reading::{
    LateDelivery, LateReason, Payload, QualityClass, RawReading, SourceMessageId, SourceQuality,
};
pub use record::{
    ActorId, CheckId, CheckOutcome, Record, RecordType, TombstoneReason, UnknownRecord,
};
pub use time::{MonoNs, RunId, TimestampMs};

pub mod runtime_config;

pub mod source_lifecycle;
/// Source replay boundaries and durable receipt port.
pub mod source_position;

pub mod operations;

pub mod appearance;
pub mod credentials;
pub mod inspect;
pub mod installed_sources;

/// Package-owned version compatibility, independent of protocol identities.
pub mod adapter_versions;

pub mod presentation;

pub mod business_presentation;

/// Host pacing and failure controls, independent of installed protocols.
pub mod fault_control;

/// Shared clock-injected retry scheduling and bounded admission.
pub mod retry;

/// Package-declared physical device identity from captured settings.
pub mod device_identity;

/// Frozen rules evidence, values and identities.
pub mod rules;
