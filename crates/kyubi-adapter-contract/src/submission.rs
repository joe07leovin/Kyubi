//! Generic identity and delivery primitives for submitted entities: what an adapter that
//! submits whole entities (business pages, snapshots) and the host that admits them both name.
//! Moved from kyubi-business unchanged; the hashing domains keep their original spelling.
use kyubi_core::Hash32;
use sha2::{Digest, Sha256};

/// Maximum submitted entity size, in bytes.
pub const MAX_PAYLOAD_BYTES: usize = 1_048_576;

/// Why a submitted identity part or payload is refused.
#[derive(Debug, Clone, Copy, thiserror::Error, PartialEq, Eq)]
pub enum SubmissionError {
    /// Identifier is empty, oversized or contains controls.
    #[error("identity must contain 1–512 UTF-8 bytes without control characters")]
    Identity,
    /// Submitted entity exceeds admission limit.
    #[error("business payload exceeds 1048576 bytes")]
    PayloadTooLarge,
}

/// Validated, case-sensitive external identity component; never normalized.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct IdentityPart(String);
impl IdentityPart {
    /// Accepts 1–512 UTF-8 bytes without control characters.
    ///
    /// # Errors
    /// The identity part is empty, exceeds 512 UTF-8 bytes, or contains control characters.
    pub fn new(value: impl Into<String>) -> Result<Self, SubmissionError> {
        let value = value.into();
        if value.is_empty() || value.len() > 512 || value.chars().any(char::is_control) {
            return Err(SubmissionError::Identity);
        }
        Ok(Self(value))
    }
    /// Exact external spelling.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Explicit source revision strategy; native and digest namespaces cannot collide.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Revision {
    /// Opaque vendor revision/change ID.
    Native(IdentityPart),
    /// Snapshot fallback: SHA-256 of exact submitted entity bytes.
    Content(Hash32),
}

/// Only explicit source deletion evidence can use Deleted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Operation {
    /// Observed object representation.
    Upsert,
    /// Source supplied an explicit deletion/tombstone.
    Deleted,
}
/// Encoding of exact submitted entity bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PayloadKind {
    /// UTF-8 JSON, syntax validated by the wire adapter.
    Json,
    /// Opaque bytes.
    Bytes,
}
/// Hash exact payload bytes for snapshot revision fallback.
///
/// # Errors
/// The payload exceeds the fixed representation byte limit.
pub fn payload_digest(payload: &[u8]) -> Result<Hash32, SubmissionError> {
    if payload.len() > MAX_PAYLOAD_BYTES {
        return Err(SubmissionError::PayloadTooLarge);
    }
    Ok(Hash32::from_bytes(Sha256::digest(payload).into()))
}
/// Submission-content hash; receipt/config metadata do not create a revision.
/// Source update time is advisory metadata and likewise excluded.
///
/// # Errors
/// The payload exceeds the fixed representation byte limit.
pub fn content_digest(
    operation: Operation,
    kind: PayloadKind,
    payload: &[u8],
) -> Result<Hash32, SubmissionError> {
    payload_digest(payload)?;
    let mut hash = Sha256::new();
    hash.update(b"\x73elvedge/business-content/v1\0");
    hash.update([match operation {
        Operation::Upsert => 0,
        Operation::Deleted => 1,
    }]);
    hash.update([match kind {
        PayloadKind::Json => 0,
        PayloadKind::Bytes => 1,
    }]);
    frame(&mut hash, payload);
    Ok(Hash32::from_bytes(hash.finalize().into()))
}
/// Length-prefixed field for a framed hash.
pub fn frame(hash: &mut Sha256, bytes: &[u8]) {
    hash.update((bytes.len() as u64).to_be_bytes());
    hash.update(bytes);
}

/// Expected identity and content of one outbox submission.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DeliveryKey {
    /// Scoped identity digest.
    pub identity: Hash32,
    /// Content digest expected in the durable receipt.
    pub content: Hash32,
}
