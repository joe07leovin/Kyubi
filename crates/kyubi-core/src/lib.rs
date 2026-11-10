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
pub mod discovery;
mod encoding;
pub mod envelope;
pub mod error;
pub mod event;
pub mod gap;
pub mod gap_recovery;
pub mod id;
pub mod import;
pub mod kokonoe_payload;
pub mod kokonoe_position;
pub mod kokonoe_projection;
pub mod kokonoe_sparkplug;
pub mod kokonoe_topic;
pub mod kokonoe_transport;
pub mod kokonoe_view;
pub mod log;
pub mod mapping;
pub mod mapping_asset;
pub mod mapping_confidence;
pub mod mapping_diff;
pub mod mapping_equipment;
pub mod mapping_history;
pub mod mapping_ontology;
pub mod mapping_prefill;
pub mod mapping_review;
pub mod mapping_revision;
pub mod mapping_rules;
pub mod mapping_schema;
pub mod mapping_suggest;
pub mod mapping_template;
pub mod mapping_workspace;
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
pub use envelope::Envelope;
pub use error::{
    AdapterError, ChainError, ChainFault, DecodeError, EnvelopeError, ImportError,
    KokonoeTransportError, LogStoreError, MappingApplyError, ReadError, SinkError, SourceError,
    ValueError,
};
pub use event::SourceEvent;
pub use gap::{DataGap, GapCause};
pub use gap_recovery::{
    ConflictExample, Conflicts, DedupeSummary, GapRecovery, NotRecoverableReason, PartialReason,
    RecoveredValues, RecoveryOutcome,
};
pub use id::{Hash32, Limit, SeqId};
pub use import::{ImportPlan, ImportReceipt, plan_import};
pub use kokonoe_payload::{
    KokonoeMessage, Latest, MappingVersion, MessageKind, Origin, PayloadContext, replaces_latest,
    status_json,
};
pub use kokonoe_position::{AckTracker, KokonoePosition, OutOfOrder, PositionError};
pub use kokonoe_projection::{KokonoeProjection, Projected, Projection};
pub use kokonoe_sparkplug::{
    BdSeq, MetricDef, SparkplugError, SparkplugFace, SparkplugId, SparkplugMap, SparkplugMessage,
    SparkplugPoint,
};
pub use kokonoe_topic::{PointPath, Topic, TopicError, TopicMap, TopicRoot, TopicTree};
pub use kokonoe_transport::{BrokerAddr, PublishToken};
pub use kokonoe_view::{CompactedView, ViewEntry};
pub use log::{EdgeId, LogId, LogKind, RecordRef};
pub use mapping::{
    BatchRole, ChannelMapping, EngineeringRange, Isa95Path, Isa95Segment, UnitOfMeasure,
};
pub use mapping_history::{ApprovedBy, MappingChange, Provenance};
pub use mapping_rules::{MappingProblem, MappingProblemKind, RawMappingRow, check_mapping};
pub use mapping_schema::{Group, Required, Standard, Standards};
pub use ports::{
    AlarmSink, BoxFuture, BoxStream, Check, DraftSave, KokonoeTransport, LogImport, LogReplay,
    LogReplaySource, LogStore, MappingApply, RowReader, Sink, Source,
};
pub use reading::{
    LateDelivery, LateReason, Payload, QualityClass, RawReading, SourceMessageId, SourceQuality,
};
pub use record::{ActorId, CheckId, CheckOutcome, Record, RecordType, TombstoneReason};
pub use time::{MonoNs, RunId, TimestampMs};

pub mod runtime_config;

pub mod source_lifecycle;

pub mod operations;

pub mod appearance;
pub mod credentials;
pub mod inspect;
pub mod installed_sources;
