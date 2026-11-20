//! Protocol-independent business observation identity and delivery decisions.
//!
//! Submission hashes identify external revisions/content; canonical WAL
//! envelopes additionally seal receipt and configuration attribution.
use kyubi_core::Hash32;
use sha2::{Digest, Sha256};

/// Maximum submitted entity size, in bytes.
pub const MAX_PAYLOAD_BYTES: usize = 1_048_576;

/// Validated, case-sensitive external identity component; never normalized.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct IdentityPart(String);
impl IdentityPart {
    /// Accepts 1–512 UTF-8 bytes without control characters.
    ///
    /// # Errors
    /// The identity part is empty, exceeds 512 UTF-8 bytes, or contains control characters.
    pub fn new(value: impl Into<String>) -> Result<Self, BusinessError> {
        let value = value.into();
        if value.is_empty() || value.len() > 512 || value.chars().any(char::is_control) {
            return Err(BusinessError::Identity);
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

/// Scope separates datasets even when vendors reuse their IDs.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ObservationIdentity {
    /// Stable dataset/source namespace.
    pub scope: IdentityPart,
    /// Configured connector instance.
    pub instance: IdentityPart,
    /// Vendor entity type, not an inferred CMMS class.
    pub entity_kind: IdentityPart,
    /// Opaque vendor object identifier.
    pub external_id: IdentityPart,
    /// Source revision strategy and value.
    pub revision: Revision,
}
impl ObservationIdentity {
    /// Framed identity hash; excludes configuration and receipt time.
    pub fn digest(&self) -> Hash32 {
        let mut hash = Sha256::new();
        hash.update(b"\x73elvedge/business-identity/v1\0");
        for part in [
            &self.scope,
            &self.instance,
            &self.entity_kind,
            &self.external_id,
        ] {
            frame(&mut hash, part.as_str().as_bytes());
        }
        match &self.revision {
            Revision::Native(id) => {
                hash.update([0]);
                frame(&mut hash, id.as_str().as_bytes());
            }
            Revision::Content(digest) => {
                hash.update([1]);
                frame(&mut hash, digest.as_bytes());
            }
        }
        Hash32::from_bytes(hash.finalize().into())
    }
}
fn frame(hash: &mut Sha256, bytes: &[u8]) {
    hash.update((bytes.len() as u64).to_be_bytes());
    hash.update(bytes);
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
pub fn payload_digest(payload: &[u8]) -> Result<Hash32, BusinessError> {
    if payload.len() > MAX_PAYLOAD_BYTES {
        return Err(BusinessError::PayloadTooLarge);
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
) -> Result<Hash32, BusinessError> {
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
/// Domain decision; persistence adapters supply existing durable content only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Admission {
    /// No retained durable identity exists.
    New,
    /// Return the original durable record reference; do not append again.
    Duplicate,
    /// Same identity has different content; never overwrite.
    Conflict,
}
/// Classifies a submission against the retained durable dedupe index.
pub fn classify(existing: Option<Hash32>, submitted: Hash32) -> Admission {
    match existing {
        None => Admission::New,
        Some(value) if value == submitted => Admission::Duplicate,
        Some(_) => Admission::Conflict,
    }
}
/// What a plugin can prove about source changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ChangeEvidence {
    /// Only current objects; intermediate updates/deletions may be missed.
    Snapshot,
    /// Vendor change feed, with its documented retention limits.
    ChangeFeed,
}
/// Vendor-owned pagination, not a universal HTTP-client assumption.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Pagination {
    /// Offset pages; source mutation can shift page boundaries.
    Offset,
    /// Opaque vendor continuation token.
    Cursor,
}
/// Declared capabilities; none imply a complete history guarantee.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Capabilities {
    /// Source observation semantics.
    pub changes: ChangeEvidence,
    /// Page traversal mechanism.
    pub pagination: Pagination,
    /// Vendor exposes explicit deletion evidence.
    pub explicit_deletions: bool,
    /// Vendor supplies stable revision IDs, otherwise use payload hashing.
    pub native_revisions: bool,
    /// Vendor guarantees stable ordering across this traversal.
    pub stable_order: bool,
}
/// Expected identity and content of one outbox submission.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DeliveryKey {
    /// Scoped identity digest.
    pub identity: Hash32,
    /// Content digest expected in the durable receipt.
    pub content: Hash32,
}
/// Bounded page completion gate. A receipt is trusted only after the adapter
/// verifies a durable ingress response; this type cannot establish durability.
#[derive(Debug)]
pub struct PageGate {
    pending: Vec<(DeliveryKey, bool)>,
}
impl PageGate {
    /// At most 500 submissions; repeated identical keys need one ACK.
    /// Same identity with different content in a page is rejected.
    ///
    /// # Errors
    /// The page exceeds 500 submissions or one identity has conflicting content.
    pub fn new(keys: impl IntoIterator<Item = DeliveryKey>) -> Result<Self, BusinessError> {
        let mut pending: Vec<(DeliveryKey, bool)> = Vec::new();
        for (scanned, key) in keys.into_iter().enumerate() {
            if scanned == 500 {
                return Err(BusinessError::PageTooLarge);
            }
            if let Some((existing, _)) = pending
                .iter()
                .find(|(value, _)| value.identity == key.identity)
            {
                if existing.content != key.content {
                    return Err(BusinessError::PageConflict);
                }
                continue;
            }
            if pending.len() == 500 {
                return Err(BusinessError::PageTooLarge);
            }
            pending.push((key, false));
        }
        Ok(Self { pending })
    }
    /// Marks only an exact expected durable identity/content receipt.
    ///
    /// # Errors
    /// The receipt does not match an expected identity and content key.
    pub fn acknowledge(&mut self, receipt: DeliveryKey) -> Result<(), BusinessError> {
        let (_, accepted) = self
            .pending
            .iter_mut()
            .find(|(key, _)| *key == receipt)
            .ok_or(BusinessError::ForeignReceipt)?;
        *accepted = true;
        Ok(())
    }
    /// Cursor advancement is allowed only when every item is accepted.
    /// Empty authenticated pages are complete and can be healthy idle.
    pub fn complete(&self) -> bool {
        self.pending.iter().all(|(_, accepted)| *accepted)
    }
}
/// Contract validation failures.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum BusinessError {
    /// A sealed business record whose body this build cannot read.
    #[error("sealed business record cannot be read: {0}")]
    Unreadable(kyubi_core::DecodeError),
    /// Submitted bytes or revision disagree with their digest.
    #[error("business content/revision digest mismatch")]
    ContentMismatch,
    /// Same identity with another content digest.
    #[error("source revision conflicts with durable content")]
    RevisionConflict,
    /// Preserve all retained identities; never silently evict.
    #[error("business dedupe capacity exhausted; increase capacity before retrying")]
    IndexFull,
    /// Too many distinct entities in one page.
    #[error("business page exceeds 500 submissions")]
    PageTooLarge,
    /// One source revision has conflicting content in the same page.
    #[error("conflicting source revision within page")]
    PageConflict,
    /// Receipt does not match an expected page identity and content.
    #[error("receipt does not match this page")]
    ForeignReceipt,
    /// Identifier is empty, oversized or contains controls.
    #[error("identity must contain 1–512 UTF-8 bytes without control characters")]
    Identity,
    /// Submitted entity exceeds admission limit.
    #[error("business payload exceeds 1048576 bytes")]
    PayloadTooLarge,
}

kyubi_core::record_kind!(BusinessObservation, "BusinessObservation");

#[cfg(test)]
mod tests {
    use super::*;
    fn part(s: &str) -> IdentityPart {
        IdentityPart::new(s).unwrap()
    }
    #[test]
    fn scopes_revisions_and_field_boundaries_are_distinct() {
        let mut id = ObservationIdentity {
            scope: part("site"),
            instance: part("cmms"),
            entity_kind: part("work_order"),
            external_id: part("42"),
            revision: Revision::Native(part("1")),
        };
        let original = id.digest();
        id.scope = part("other");
        assert_ne!(original, id.digest());
        id.scope = part("site");
        id.revision = Revision::Content(payload_digest(b"1").unwrap());
        assert_ne!(original, id.digest());
        id.revision = Revision::Native(part("1"));
        id.entity_kind = part("work_order4");
        id.external_id = part("2");
        assert_ne!(original, id.digest());
    }
    #[test]
    fn duplicate_and_conflict_are_explicit() {
        let a = content_digest(Operation::Upsert, PayloadKind::Json, b"{}").unwrap();
        let b = content_digest(Operation::Deleted, PayloadKind::Json, b"{}").unwrap();
        assert_eq!(classify(None, a), Admission::New);
        assert_eq!(classify(Some(a), a), Admission::Duplicate);
        assert_eq!(classify(Some(a), b), Admission::Conflict);
        assert_ne!(
            a,
            content_digest(Operation::Upsert, PayloadKind::Bytes, b"{}").unwrap()
        );
    }
    #[test]
    fn limits_and_case_are_preserved() {
        assert!(IdentityPart::new("").is_err());
        assert!(IdentityPart::new("a\nb").is_err());
        assert!(IdentityPart::new("x".repeat(513)).is_err());
        assert_ne!(part("A"), part("a"));
        assert!(payload_digest(&vec![0; MAX_PAYLOAD_BYTES + 1]).is_err());
    }
}

#[cfg(test)]
mod delivery_tests {
    use super::*;
    #[test]
    fn partial_wrong_and_repeated_receipts_cannot_advance_cursor() {
        let a = DeliveryKey {
            identity: Hash32::from_bytes([1; 32]),
            content: Hash32::from_bytes([2; 32]),
        };
        let b = DeliveryKey {
            identity: Hash32::from_bytes([3; 32]),
            content: a.content,
        };
        let mut page = PageGate::new([a, b, a]).unwrap();
        assert!(!page.complete());
        page.acknowledge(a).unwrap();
        page.acknowledge(a).unwrap();
        assert!(!page.complete());
        assert_eq!(
            page.acknowledge(DeliveryKey {
                identity: b.identity,
                content: Hash32::from_bytes([9; 32])
            }),
            Err(BusinessError::ForeignReceipt)
        );
        page.acknowledge(b).unwrap();
        assert!(page.complete());
        assert!(PageGate::new([]).unwrap().complete());
        assert!(matches!(
            PageGate::new([
                a,
                DeliveryKey {
                    identity: a.identity,
                    content: b.identity
                }
            ]),
            Err(BusinessError::PageConflict)
        ));
        let oversized = (0u64..501).map(|n| {
            let mut bytes = [0; 32];
            bytes[..8].copy_from_slice(&n.to_be_bytes());
            DeliveryKey {
                identity: Hash32::from_bytes(bytes),
                content: a.content,
            }
        });
        assert!(matches!(
            PageGate::new(oversized),
            Err(BusinessError::PageTooLarge)
        ));
    }
}

/// Exact business submission sealed in the raw chain (record code 13).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct BusinessObservation {
    /// Scoped external revision identity.
    pub identity: ObservationIdentity,
    /// Attribution of the connector configuration used.
    pub config_digest: Hash32,
    /// Advisory source update time.
    pub source_updated_at_ms: Option<i64>,
    /// Locally assigned receipt time, never accepted from a connector.
    pub received_at: kyubi_core::TimestampMs,
    /// Upsert or explicit source tombstone.
    pub operation: Operation,
    /// Declared submitted byte representation.
    pub payload_kind: PayloadKind,
    /// Exact submitted entity bytes, not a whole HTTP page.
    pub payload: Vec<u8>,
    /// Digest of operation, kind and payload.
    pub content_digest: Hash32,
}
impl BusinessObservation {
    /// Validates content and snapshot revision without normalization or I/O.
    ///
    /// # Errors
    /// The payload exceeds its byte limit, or the content digest or content-based revision differs from the computed hash.
    pub fn validate(&self) -> Result<(), BusinessError> {
        if content_digest(self.operation, self.payload_kind, &self.payload)? != self.content_digest
        {
            return Err(BusinessError::ContentMismatch);
        }
        if let Revision::Content(expected) = self.identity.revision
            && expected != payload_digest(&self.payload)?
        {
            return Err(BusinessError::ContentMismatch);
        }
        Ok(())
    }
    pub(crate) fn encode(&self, enc: &mut kyubi_core::Encoder) {
        for part in [
            &self.identity.scope,
            &self.identity.instance,
            &self.identity.entity_kind,
            &self.identity.external_id,
        ] {
            enc.text(part.as_str());
        }
        match &self.identity.revision {
            Revision::Native(value) => {
                enc.u8(0).text(value.as_str());
            }
            Revision::Content(value) => {
                enc.u8(1).hash(value);
            }
        }
        enc.hash(&self.config_digest)
            .opt_i64(self.source_updated_at_ms)
            .i64(self.received_at.get())
            .u8(match self.operation {
                Operation::Upsert => 0,
                Operation::Deleted => 1,
            })
            .u8(match self.payload_kind {
                PayloadKind::Json => 0,
                PayloadKind::Bytes => 1,
            })
            .bytes(&self.payload)
            .hash(&self.content_digest);
    }
    pub(crate) fn decode(
        dec: &mut kyubi_core::Decoder<'_>,
    ) -> Result<Self, kyubi_core::DecodeError> {
        let invalid = || kyubi_core::ValueError::InvalidBusiness;
        let mut part =
            || IdentityPart::new(dec.text()?).map_err(|_| kyubi_core::DecodeError::from(invalid()));
        let scope = part()?;
        let instance = part()?;
        let entity_kind = part()?;
        let external_id = part()?;
        let revision = match dec.u8()? {
            0 => Revision::Native(IdentityPart::new(dec.text()?).map_err(|_| invalid())?),
            1 => Revision::Content(dec.hash()?),
            _ => return Err(invalid().into()),
        };
        let config_digest = dec.hash()?;
        let source_updated_at_ms = dec.opt_i64()?;
        let received_at = kyubi_core::TimestampMs::new(dec.i64()?);
        let operation = match dec.u8()? {
            0 => Operation::Upsert,
            1 => Operation::Deleted,
            _ => return Err(invalid().into()),
        };
        let payload_kind = match dec.u8()? {
            0 => PayloadKind::Json,
            1 => PayloadKind::Bytes,
            _ => return Err(invalid().into()),
        };
        let bytes = dec.bytes()?;
        if bytes.len() > MAX_PAYLOAD_BYTES {
            return Err(invalid().into());
        }
        let value = Self {
            identity: ObservationIdentity {
                scope,
                instance,
                entity_kind,
                external_id,
                revision,
            },
            config_digest,
            source_updated_at_ms,
            received_at,
            operation,
            payload_kind,
            payload: bytes.to_vec(),
            content_digest: dec.hash()?,
        };
        value.validate().map_err(|_| invalid())?;
        Ok(value)
    }
}

/// Durable receipt from the sole WAL writer, including original record hash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DurableReceipt {
    /// Matching identity/content for page completion.
    pub key: DeliveryKey,
    /// Original sealed location, even after redelivery.
    pub record: kyubi_core::RecordRef,
    /// Original envelope hash.
    pub hash: Hash32,
    /// True when returning an already sealed revision.
    pub duplicate: bool,
}
/// Bounded in-memory index rebuilt from retained sealed records before serving.
/// Never evicts: capacity exhaustion refuses new identities instead of silently
/// weakening deduplication. The WAL remains the authoritative index source.
#[derive(Debug)]
pub struct DurableIndex {
    entries: std::collections::HashMap<Hash32, DurableReceipt>,
    capacity: usize,
}
impl DurableIndex {
    /// Capacity is explicit; this index never allocates beyond it.
    pub fn new(capacity: usize) -> Self {
        Self {
            entries: std::collections::HashMap::new(),
            capacity,
        }
    }
    /// Checks for a duplicate/conflict or reserves no state for a new identity.
    /// Callers serialize this decision with append and remember on the sole writer.
    ///
    /// # Errors
    /// The key conflicts with an existing durable identity or a new key would exceed index capacity.
    pub fn lookup(&self, key: DeliveryKey) -> Result<Option<DurableReceipt>, BusinessError> {
        if let Some(receipt) = self.entries.get(&key.identity) {
            if receipt.key.content != key.content {
                return Err(BusinessError::RevisionConflict);
            }
            let mut receipt = receipt.clone();
            receipt.duplicate = true;
            return Ok(Some(receipt));
        }
        if self.entries.len() >= self.capacity {
            return Err(BusinessError::IndexFull);
        }
        Ok(None)
    }
    /// Insert only an envelope returned by durable append or verified replay.
    ///
    /// # Errors
    /// The observation is invalid, conflicts with a sealed identity, or would exceed index capacity.
    pub fn remember(
        &mut self,
        log: &kyubi_core::LogId,
        envelope: &kyubi_core::Envelope,
    ) -> Result<(), BusinessError> {
        if let Some(value) = envelope.open::<BusinessObservation>() {
            let value = value.map_err(BusinessError::Unreadable)?;
            value.validate()?;
            let key = DeliveryKey {
                identity: value.identity.digest(),
                content: value.content_digest,
            };
            if self.lookup(key)?.is_none() {
                self.entries.insert(
                    key.identity,
                    DurableReceipt {
                        key,
                        record: kyubi_core::RecordRef {
                            log: log.clone(),
                            seq: envelope.id(),
                        },
                        hash: *envelope.hash(),
                        duplicate: false,
                    },
                );
            }
        }
        Ok(())
    }
}
/// Failures of the durable submission boundary.
#[derive(Debug, thiserror::Error)]
pub enum IngestError {
    /// Invalid input, conflict or exhausted configured index capacity.
    #[error(transparent)]
    Admission(#[from] BusinessError),
    /// Service stopping, unavailable or failed append; safe to retry unchanged input.
    #[error("business writer unavailable; retry unchanged submission")]
    Unavailable,
}
/// Runtime-neutral durable ingestion port; implemented through the sole writer.
#[async_trait::async_trait]
pub trait BusinessIngest: Send + Sync {
    /// Returns only after append sync; lost replies must be safe to retry.
    ///
    /// # Errors
    /// The observation is invalid, conflicts with durable evidence, or cannot be committed.
    async fn ingest(&self, observation: BusinessObservation)
    -> Result<DurableReceipt, IngestError>;
}
