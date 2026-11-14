//! Installed delivery contract. Packages receive sealed evidence, never a log writer.
use crate::{Envelope, LogId, SeqId, connection_setup::SetupDraft};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    num::{NonZeroU64, NonZeroUsize},
};

/// Immutable contract name, independent of deployment settings.
pub const CONTRACT: &str = "sink-v1";
/// Immutable frame representation version.
pub const VERSION: u32 = 1;
/// Stable logical destination identity supplied by composition, never source input.
pub const DESTINATION_ID_ENV: &str = "KYUBI_DESTINATION_ID";

/// Mandatory small capability set for the sealed delivery contract.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Capability {
    /// Adapter-owned settings validation, without evidence delivery.
    Validate,
    /// Ordered sealed evidence delivery and explicit destination confirmation.
    Deliver,
    /// Neutral temporal context carried in the same sealed stream.
    Context,
}
/// Manifest-owned delivery declaration, independent of source capabilities.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Declaration {
    /// Exact implemented delivery capabilities; no command authority exists.
    pub capabilities: std::collections::BTreeSet<Capability>,
    /// Package-selected operating budgets.
    pub policy: DeliveryPolicy,
}
impl Declaration {
    /// Refuse an incomplete or unsupported mandatory contract.
    pub fn validate(&self) -> Result<(), &'static str> {
        if ![Capability::Validate, Capability::Deliver]
            .iter()
            .all(|c| self.capabilities.contains(c))
        {
            return Err("incomplete delivery capability declaration");
        }
        Ok(())
    }
}

/// Package-owned delivery settings, bounded by the captured host policy.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeliveryPolicy {
    /// Maximum records in a single ordered batch.
    pub batch_records: NonZeroUsize,
    /// Maximum encoded request including framing.
    pub request_bytes: NonZeroUsize,
    /// Maximum encoded response including framing.
    pub response_bytes: NonZeroUsize,
    /// Maximum simultaneous unconfirmed destination messages.
    pub in_flight: NonZeroUsize,
    /// Destination confirmation deadline in milliseconds.
    pub ack_timeout_ms: NonZeroU64,
    /// Delay between failed attempts, in milliseconds.
    pub retry_ms: NonZeroU64,
    /// Poll delay at the current sealed head, in milliseconds.
    pub idle_ms: NonZeroU64,
    /// Parser structural nesting budget.
    pub json_depth: NonZeroUsize,
}
impl DeliveryPolicy {
    /// Reject a package that exceeds any operator-owned ceiling.
    pub fn within(&self, ceiling: &Self) -> Result<(), &'static str> {
        if self.batch_records > ceiling.batch_records
            || self.request_bytes > ceiling.request_bytes
            || self.response_bytes > ceiling.response_bytes
            || self.in_flight > ceiling.in_flight
            || self.ack_timeout_ms > ceiling.ack_timeout_ms
            || self.retry_ms > ceiling.retry_ms
            || self.idle_ms > ceiling.idle_ms
            || self.json_depth > ceiling.json_depth
        {
            return Err("delivery policy exceeds host ceiling");
        }
        Ok(())
    }
}

/// Approved context; each package interprets only fields it supports.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MappingRow {
    /// Canonical channel identity, independent of destination naming.
    pub channel: String,
    /// Named, neutral schema fields; no protocol-owned structure in the host.
    pub fields: BTreeMap<String, String>,
}

impl MappingRow {
    /// Decode the neutral canonical identity without interpreting a native address.
    pub fn channel_id(&self) -> Result<crate::ChannelId, crate::ValueError> {
        self.channel.parse().map(crate::ChannelId::from_hash)
    }
}

/// Exactly one ordered request, correlated across the private process pipe.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    /// Fixed contract version.
    pub version: u32,
    /// Strictly increasing correlation identity.
    pub request_id: u64,
    /// Requested operation; no device-write operation exists.
    pub operation: Operation,
}
/// Small delivery capability surface. Secret values are private Open side data.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Operation {
    /// Inspect the opened destination's actual version evidence.
    PeerVersions {},
    /// Validate settings without sending evidence or changing a position.
    Validate {
        /// Exact package settings.
        settings: SetupDraft,
    },
    /// Open one destination for one log and approved mapping revision.
    Open {
        /// Source log identity.
        log: String,
        /// Captured settings.
        settings: SetupDraft,
        /// Approved contextual mappings.
        mappings: Vec<MappingRow>,
    },
    /// Exact sealed envelope bytes, in increasing sequence order.
    Deliver {
        /// Bounded batch; no mutable WAL handle crosses this boundary.
        envelopes: Vec<Vec<u8>>,
    },
    /// Maintain destination sessions and rebirth obligations while the sealed head is idle.
    Maintain {},
    /// Release resources before reporting closure.
    Close {},
}
/// Destination confirmation, never a local queue acceptance receipt.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "result", rename_all = "snake_case", deny_unknown_fields)]
pub enum Outcome {
    /// Actual far-side versions; missing announcements remain explicit unknowns.
    PeerVersions {
        /// One entry per manifest version label.
        versions: Vec<crate::adapter_versions::PeerVersion>,
    },
    /// Validated settings.
    Valid {},
    /// Destination session opened.
    Opened {},
    /// All records through this sequence have been confirmed by the destination.
    Delivered {
        /// Last contiguous confirmed sequence.
        through: u64,
    },
    /// Session maintenance completed; this never advances delivery progress.
    Maintained {},
    /// Resources released.
    Closed {},
    /// Fixed failure category; vendor diagnostics and credentials never cross the pipe.
    Failed {},
    /// Credential-redacted package failure, bounded by the reply budget.
    Rejected {
        /// One plain line owned by the destination adapter.
        reason: String,
    },
}
/// Correlated package reply.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reply {
    /// Fixed contract version.
    pub version: u32,
    /// Exact matching request identity.
    pub request_id: u64,
    /// Destination result.
    pub outcome: Outcome,
}
/// Decode and admit an ordered contiguous batch without changing sealed bytes.
pub fn decode_batch(
    bytes: &[Vec<u8>],
    policy: &DeliveryPolicy,
) -> Result<Vec<Envelope>, &'static str> {
    if bytes.is_empty() || bytes.len() > policy.batch_records.get() {
        return Err("invalid delivery batch size");
    }
    let mut records: Vec<Envelope> = Vec::with_capacity(bytes.len());
    for bytes in bytes {
        let next = Envelope::decode(bytes).map_err(|_| "invalid sealed envelope")?;
        if let Some(previous) = records.last()
            && (previous.id().next().ok() != Some(next.id()) || previous.hash() != next.prev_hash())
        {
            return Err("delivery batch is not a contiguous sealed chain");
        }
        records.push(next);
    }
    Ok(records)
}
/// Independent durable progress, injected by composition and advanced after confirmation only.
pub trait PositionStore: Send + Sync {
    /// Missing, corrupt or wrong-log evidence resumes at the first sequence.
    fn load(&self, destination: &str, log: &LogId) -> Result<Option<SeqId>, crate::AdapterError>;
    /// Persist a confirmed contiguous prefix atomically.
    fn save(
        &self,
        destination: &str,
        log: &LogId,
        through: SeqId,
    ) -> Result<(), crate::AdapterError>;
}
