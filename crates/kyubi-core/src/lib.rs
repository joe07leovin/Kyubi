//! Kyubi Lite domain core.
//!
//! Holds the domain types (channels, readings, gaps, records, envelopes, the
//! hash chain, alarms) and the ports in [`ports`]. This crate performs no I/O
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

pub mod adapter;
pub mod adapter_capabilities;
pub mod adapter_sink;
pub mod adapter_source;
pub mod alarm;
pub mod backfill;
pub mod business;
pub mod business_action;
pub mod business_action_audit;
pub mod business_execution;
pub mod chain;
pub mod channel;
pub mod command;
pub mod command_execution;
pub mod configuration;
pub mod connection_setup;
pub mod context;
pub mod context_audit;
/// Confirmed temporal context evidence and projections.
pub mod context_rows;
pub mod discovery;
mod encoding;
pub mod envelope;
pub mod error;
pub mod event;
pub mod gap;
pub mod gap_recovery;
pub mod id;
pub mod import;
pub mod kokonoe_position;
pub mod log;
pub mod measurement;
pub mod ports;
pub mod reading;
pub mod record;
#[cfg(feature = "test-support")]
pub mod testing;
pub mod time;

pub use alarm::{Alarm, AlarmKind, AlarmSite, Collapser, Delivery, Severity};
pub use backfill::{
    BackfillConfig, BackfillPlan, DEFAULT_DEDUPE_SKEW, DedupeKey, DedupeMatch, DedupeWindow,
    HistorySupport, PlanCapacityExceeded, TimeSpan, backfill_span, link_outcome, pending_gaps,
    plan_backfill, plan_backfill_bounded, plan_pending, split_span,
};
pub use chain::{Chain, ChainHead, verify, verify_from};
pub use channel::{ChannelAddress, ChannelId, DeviceId, PayloadEncoding, SourceChannel};
pub use context_audit::{ApprovedBy, MappingChange, Provenance};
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
pub use kokonoe_position::{AckTracker, KokonoePosition, OutOfOrder, PositionError};
pub use log::{EdgeId, LogId, LogKind, RecordRef};
pub use measurement::{EngineeringRange, UnitOfMeasure};
pub use ports::{
    AlarmSink, BoxFuture, BoxStream, Check, LogImport, LogReplay, LogReplaySource, LogStore,
    MappingApply, RowReader, Sink, Source,
};
pub use reading::{
    LateDelivery, LateReason, Payload, QualityClass, RawReading, SourceMessageId, SourceQuality,
};
pub use record::{ActorId, CheckId, CheckOutcome, Record, RecordType, TombstoneReason};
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
