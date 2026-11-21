//! Strict v1 wire decoder for external business connectors.
//! Optional loopback transport delegates durability to the core ingestion port.
//! No independent WAL writer or vendor logic is implemented here.
pub mod business_reader;
#[cfg(feature = "test-support")]
pub mod conformance;
pub mod delivery;
pub mod http_read;
mod ingress_protocol;
mod json;
pub mod mapping;
pub mod outbox;
pub mod plugin;
pub mod plugin_host;
pub mod receipt;
pub mod tls_profile;
use kyubi_adapter_contract::submission::{IdentityPart, Operation, PayloadKind, Revision};
use kyubi_business::business::{self, ObservationIdentity};
use kyubi_core::Hash32;
use serde::{Deserialize, Serialize};

/// Upper bound on an encoded submission (hex expands bytes twofold).
pub const MAX_BODY_BYTES: usize = 2_100_000;
/// Validated submission; exact bytes remain available to the durable writer.
#[derive(Debug)]
pub struct Submission {
    /// Stable scoped revision identity.
    pub identity: ObservationIdentity,
    /// Connector configuration attribution, excluded from revision identity.
    pub config_digest: Hash32,
    /// Optional vendor update time, advisory and excluded from content digest.
    pub source_updated_at_ms: Option<i64>,
    /// Explicit operation.
    pub operation: Operation,
    /// Submitted payload encoding.
    pub payload_kind: PayloadKind,
    /// Exact submitted entity bytes, not original HTTP page bytes.
    pub payload: Vec<u8>,
    /// Verified content hash.
    pub content_digest: Hash32,
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Wire {
    version: u8,
    scope: String,
    instance: String,
    entity_kind: String,
    external_id: String,
    revision: WireRevision,
    config_digest: String,
    source_updated_at_ms: Option<i64>,
    operation: String,
    payload_kind: String,
    payload_hex: String,
    content_digest: String,
}
#[derive(Deserialize, Serialize)]
#[serde(tag = "strategy", content = "value", deny_unknown_fields)]
enum WireRevision {
    #[serde(rename = "native")]
    Native(String),
    #[serde(rename = "content_sha256")]
    Content(String),
}
/// Invalid wire submission. Diagnostics never echo entity bodies or credentials.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Request exceeds the wire admission bound.
    #[error("submission body exceeds limit")]
    BodyTooLarge,
    /// Invalid JSON, duplicate/unknown fields or invalid field types.
    #[error("invalid business submission JSON")]
    Json,
    /// Unsupported wire vocabulary/version.
    #[error("unsupported business submission version or vocabulary")]
    Vocabulary,
    /// Hashes and payload use lowercase hex only.
    #[error("invalid lowercase hexadecimal value")]
    Hex,
    /// Invalid pure domain values.
    #[error(transparent)]
    Domain(#[from] business::BusinessError),
    /// JSON payload syntax is invalid.
    #[error("payload is not valid UTF-8 JSON")]
    PayloadJson,
    /// Claimed digest differs from submitted bytes/operation/encoding.
    #[error("business content digest mismatch")]
    DigestMismatch,
    /// Snapshot revision must hash the exact payload bytes.
    #[error("content revision does not match payload")]
    RevisionMismatch,
}
impl From<kyubi_adapter_contract::submission::SubmissionError> for Error {
    fn from(error: kyubi_adapter_contract::submission::SubmissionError) -> Self {
        Self::Domain(error.into())
    }
}
fn digest(text: &str) -> Result<Hash32, Error> {
    if text.len() != 64
        || !text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err(Error::Hex);
    }
    text.parse().map_err(|_| Error::Hex)
}
/// Decodes a bounded v1 request, preserving exact entity bytes.
/// This validates a submission; it does not accept it durably.
pub fn decode(body: &[u8]) -> Result<Submission, Error> {
    if body.len() > MAX_BODY_BYTES {
        return Err(Error::BodyTooLarge);
    }
    let wire: Wire = serde_json::from_slice(body).map_err(|_| Error::Json)?;
    if wire.version != 1 {
        return Err(Error::Vocabulary);
    }
    let operation = match wire.operation.as_str() {
        "upsert" => Operation::Upsert,
        "deleted" => Operation::Deleted,
        _ => return Err(Error::Vocabulary),
    };
    let payload_kind = match wire.payload_kind.as_str() {
        "json" => PayloadKind::Json,
        "bytes" => PayloadKind::Bytes,
        _ => return Err(Error::Vocabulary),
    };
    if wire.payload_hex.len() > kyubi_adapter_contract::submission::MAX_PAYLOAD_BYTES * 2 {
        return Err(business::BusinessError::PayloadTooLarge.into());
    }
    if !wire.payload_hex.len().is_multiple_of(2)
        || !wire
            .payload_hex
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err(Error::Hex);
    }
    let payload = wire
        .payload_hex
        .as_bytes()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| {
            fn nibble(b: u8) -> u8 {
                if b <= b'9' { b - b'0' } else { b - b'a' + 10 }
            }
            nibble(pair[0]) * 16 + nibble(pair[1])
        })
        .collect::<Vec<_>>();
    if payload_kind == PayloadKind::Json {
        serde_json::from_slice::<serde_json::Value>(&payload).map_err(|_| Error::PayloadJson)?;
    }
    let content_digest = digest(&wire.content_digest)?;
    if kyubi_adapter_contract::submission::content_digest(operation, payload_kind, &payload)?
        != content_digest
    {
        return Err(Error::DigestMismatch);
    }
    let revision = match wire.revision {
        WireRevision::Native(value) => Revision::Native(IdentityPart::new(value)?),
        WireRevision::Content(value) => {
            let value = digest(&value)?;
            if value != kyubi_adapter_contract::submission::payload_digest(&payload)? {
                return Err(Error::RevisionMismatch);
            }
            Revision::Content(value)
        }
    };
    Ok(Submission {
        identity: ObservationIdentity {
            scope: IdentityPart::new(wire.scope)?,
            instance: IdentityPart::new(wire.instance)?,
            entity_kind: IdentityPart::new(wire.entity_kind)?,
            external_id: IdentityPart::new(wire.external_id)?,
            revision,
        },
        config_digest: digest(&wire.config_digest)?,
        source_updated_at_ms: wire.source_updated_at_ms,
        operation,
        payload_kind,
        payload,
        content_digest,
    })
}

impl Submission {
    /// Encode a newly decoded entity for staging, preserving exact payload bytes.
    /// Never reconstruct an already retained request: resend its stored body.
    pub fn encode(&self) -> Result<Vec<u8>, Error> {
        if self.payload.len() > kyubi_adapter_contract::submission::MAX_PAYLOAD_BYTES {
            return Err(Error::BodyTooLarge);
        }
        let revision = match &self.identity.revision {
            Revision::Native(value) => WireRevision::Native(value.as_str().into()),
            Revision::Content(value) => WireRevision::Content(value.to_string()),
        };
        let wire = Wire {
            version: 1,
            scope: self.identity.scope.as_str().into(),
            instance: self.identity.instance.as_str().into(),
            entity_kind: self.identity.entity_kind.as_str().into(),
            external_id: self.identity.external_id.as_str().into(),
            revision,
            config_digest: self.config_digest.to_string(),
            source_updated_at_ms: self.source_updated_at_ms,
            operation: match self.operation {
                Operation::Upsert => "upsert",
                Operation::Deleted => "deleted",
            }
            .into(),
            payload_kind: match self.payload_kind {
                PayloadKind::Json => "json",
                PayloadKind::Bytes => "bytes",
            }
            .into(),
            payload_hex: self
                .payload
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect(),
            content_digest: self.content_digest.to_string(),
        };
        let bytes =
            crate::json::encode_bounded(&wire, MAX_BODY_BYTES).map_err(|_| Error::BodyTooLarge)?;
        decode(&bytes)?;
        Ok(bytes)
    }
    /// Assigns local receipt time at the trusted ingress boundary.
    pub fn observation(
        self,
        received_at: kyubi_core::TimestampMs,
    ) -> business::BusinessObservation {
        business::BusinessObservation {
            identity: self.identity,
            config_digest: self.config_digest,
            source_updated_at_ms: self.source_updated_at_ms,
            received_at,
            operation: self.operation,
            payload_kind: self.payload_kind,
            payload: self.payload,
            content_digest: self.content_digest,
        }
    }
}

/// Explicitly enabled loopback HTTP transport over the durable port.
pub mod server;
pub mod snapshot;
pub mod traversal;

/// Native JSON ingress operating settings and common editor owner.
pub mod server_settings;
