//! Strict durable acknowledgement boundary for retained business submissions.
//! Valid shape is not proof of durability: callers must authenticate ingress.
use kyubi_adapter_contract::submission::DeliveryKey;
use kyubi_core::{LogId, LogKind, RecordRef, SeqId};
use serde::Deserialize;
use std::num::NonZeroUsize;

/// A validated wire receipt. The v1 body does not encode duplicate status.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcceptedReceipt {
    /// Exact retained identity and content acknowledged.
    pub key: DeliveryKey,
    /// Original sealed raw-log location.
    pub record: RecordRef,
    /// Original sealed envelope hash.
    pub hash: kyubi_core::Hash32,
}
/// Redacted receipt failures leave pending bytes and checkpoints unchanged.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ReceiptError {
    /// Configured receipt byte capacity exceeded.
    #[error("durable receipt exceeds byte budget")]
    Budget,
    /// Malformed, ambiguous, non-durable or unsupported receipt.
    #[error("invalid durable receipt")]
    Invalid,
    /// Identity/content differ from the retained submission.
    #[error("durable receipt does not match retained submission")]
    Mismatch,
    /// A repeated acknowledgement changed its sealed evidence.
    #[error("durable receipt changed; reconciliation required")]
    Changed,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WireReceipt {
    version: u8,
    durable: bool,
    identity_digest: String,
    content_digest: String,
    record_ref: WireReference,
    record_hash: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WireReference {
    log: String,
    seq: u64,
}
impl AcceptedReceipt {
    /// Validate a bounded authenticated reply against the exact retained key.
    /// This neither marks an outbox item accepted nor advances a checkpoint.
    pub fn decode(
        body: &[u8],
        expected: DeliveryKey,
        byte_budget: NonZeroUsize,
    ) -> Result<Self, ReceiptError> {
        if body.len() > byte_budget.get() {
            return Err(ReceiptError::Budget);
        }
        // Struct decoding rejects duplicate known fields and missing fields;
        // deny_unknown_fields applies at both levels, without Value round trips.
        let wire: WireReceipt = serde_json::from_slice(body).map_err(|_| ReceiptError::Invalid)?;
        if wire.version != 1 || !wire.durable {
            return Err(ReceiptError::Invalid);
        }
        let key = DeliveryKey {
            identity: crate::digest(&wire.identity_digest).map_err(|_| ReceiptError::Invalid)?,
            content: crate::digest(&wire.content_digest).map_err(|_| ReceiptError::Invalid)?,
        };
        let log: LogId = wire
            .record_ref
            .log
            .parse()
            .map_err(|_| ReceiptError::Invalid)?;
        if log.kind != LogKind::Raw {
            return Err(ReceiptError::Invalid);
        }
        let seq = SeqId::new(wire.record_ref.seq).map_err(|_| ReceiptError::Invalid)?;
        let hash = crate::digest(&wire.record_hash).map_err(|_| ReceiptError::Invalid)?;
        if key != expected {
            return Err(ReceiptError::Mismatch);
        }
        Ok(Self {
            key,
            record: RecordRef { log, seq },
            hash,
        })
    }
    /// A repeated ACK must retain the original location and hash, not just key.
    /// Call before replacing any previously persisted acknowledgement.
    pub fn check_repeat(&self, previous: &Self) -> Result<(), ReceiptError> {
        if self == previous {
            Ok(())
        } else {
            Err(ReceiptError::Changed)
        }
    }
}
