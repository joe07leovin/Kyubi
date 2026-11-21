//! Read-only versioned plugin exchange, independent of implementation language.
pub mod read;
use kyubi_adapter_contract::submission::IdentityPart;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Initial read-only process protocol version. No mutation verbs are defined.
pub const PROTOCOL_VERSION: u8 = 1;
/// Serve one bounded invocation of the existing business-v1 protocol. Native
/// packages supply only interpretation; framing/correlation stay shared.
pub fn serve_one(
    input: impl std::io::Read,
    mut output: impl std::io::Write,
    request_bytes: std::num::NonZeroUsize,
    response_bytes: std::num::NonZeroUsize,
    handle: impl FnOnce(Operation, Value) -> Result<Value, ProtocolError>,
) -> Result<(), ProtocolError> {
    use std::io::Read;
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Incoming {
        version: u8,
        request_id: String,
        operation: Operation,
        params: Value,
    }
    let mut bytes = Vec::new();
    let budget = request_bytes.get().min(crate::MAX_BODY_BYTES);
    input
        .take(budget as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| ProtocolError::Document)?;
    if bytes.len() > budget {
        return Err(ProtocolError::Budget);
    }
    let unique: crate::json::UniqueValue =
        serde_json::from_slice(&bytes).map_err(|_| ProtocolError::Document)?;
    let request: Incoming =
        serde_json::from_value(unique.0).map_err(|_| ProtocolError::Document)?;
    if request.version != PROTOCOL_VERSION {
        return Err(ProtocolError::Version);
    }
    IdentityPart::new(&request.request_id).map_err(|_| ProtocolError::Document)?;
    let result = handle(request.operation, request.params)?;
    let reply = serde_json::json!({"version":PROTOCOL_VERSION,"request_id":request.request_id,"operation":request.operation,"result":result});
    let bytes =
        crate::json::encode_bounded(&reply, response_bytes.get().min(crate::MAX_BODY_BYTES))
            .map_err(|_| ProtocolError::Budget)?;
    output
        .write_all(&bytes)
        .map_err(|_| ProtocolError::Document)
}
/// Explicit plugin operation; an advertisement is never authorization.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Operation {
    /// Discover installed plugin identity and read capabilities.
    Describe,
    /// Produce a vendor read plan for separately validated host transport.
    PlanRead,
    /// Interpret a response without owning its delivery/checkpoint.
    DecodePage,
}
/// Fixed, redacted protocol failure.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ProtocolError {
    /// Invalid shape, duplicate fields or malformed JSON.
    #[error("invalid plugin protocol document")]
    Document,
    /// Unsupported protocol version.
    #[error("unsupported plugin protocol version")]
    Version,
    /// Reply belongs to a different operation or request.
    #[error("plugin response correlation mismatch")]
    Correlation,
    /// Configured byte bound was exceeded.
    #[error("plugin protocol byte budget exceeded")]
    Budget,
    /// Invalid plugin identity or repeated/empty capabilities.
    #[error("invalid plugin capabilities")]
    Capabilities,
}
#[derive(Serialize)]
struct Request<'a> {
    version: u8,
    request_id: &'a str,
    operation: Operation,
    params: &'a Value,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Reply {
    version: u8,
    request_id: String,
    operation: Operation,
    result: Value,
}
/// Validated read capabilities, not a policy or execution permit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    /// Installed vendor/plugin identity, distinct from a connection instance.
    pub plugin_id: IdentityPart,
    /// Opaque installed plugin version.
    pub plugin_version: IdentityPart,
    /// Supported read operations.
    pub capabilities: Vec<Operation>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WireManifest {
    plugin_id: String,
    plugin_version: String,
    capabilities: Vec<Operation>,
}
impl Manifest {
    /// Validates discovery data. Mutation and repeated capabilities are refused.
    pub fn decode(value: Value) -> Result<Self, ProtocolError> {
        let value: WireManifest =
            serde_json::from_value(value).map_err(|_| ProtocolError::Document)?;
        if value.capabilities.is_empty()
            || value
                .capabilities
                .iter()
                .enumerate()
                .any(|(index, operation)| {
                    *operation == Operation::Describe
                        || value.capabilities[..index].contains(operation)
                })
        {
            return Err(ProtocolError::Capabilities);
        }
        Ok(Self {
            plugin_id: IdentityPart::new(value.plugin_id)
                .map_err(|_| ProtocolError::Capabilities)?,
            plugin_version: IdentityPart::new(value.plugin_version)
                .map_err(|_| ProtocolError::Capabilities)?,
            capabilities: value.capabilities,
        })
    }
}
/// Encodes a single request under a hard allocation/serialization bound.
pub fn encode_request(
    request_id: &str,
    operation: Operation,
    params: &Value,
    max_bytes: usize,
) -> Result<Vec<u8>, ProtocolError> {
    IdentityPart::new(request_id).map_err(|_| ProtocolError::Document)?;
    crate::json::encode_bounded(
        &Request {
            version: PROTOCOL_VERSION,
            request_id,
            operation,
            params,
        },
        max_bytes.min(crate::MAX_BODY_BYTES),
    )
    .map_err(|_| ProtocolError::Budget)
}
/// Decodes one complete reply, rejecting ambiguous nested result objects too.
/// Domain-specific results require separate validation before use.
pub fn decode_reply(
    bytes: &[u8],
    request_id: &str,
    operation: Operation,
    max_bytes: usize,
) -> Result<Value, ProtocolError> {
    if bytes.len() > max_bytes.min(crate::MAX_BODY_BYTES) {
        return Err(ProtocolError::Budget);
    }
    let unique: crate::json::UniqueValue =
        serde_json::from_slice(bytes).map_err(|_| ProtocolError::Document)?;
    let reply: Reply = serde_json::from_value(unique.0).map_err(|_| ProtocolError::Document)?;
    if reply.version != PROTOCOL_VERSION {
        return Err(ProtocolError::Version);
    }
    if reply.request_id != request_id || reply.operation != operation {
        return Err(ProtocolError::Correlation);
    }
    Ok(reply.result)
}
