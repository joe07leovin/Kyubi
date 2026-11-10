//! Read-only installed-source identities and process messages (ADR 0037).
//! Source-v1 uses one bounded UTF-8 JSON document plus LF per frame, independently
//! of the platform's console encoding. Business-v1 framing remains unchanged.
use crate::{ChannelAddress, Hash32, ValueError, connection_setup::SetupDraft};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Immutable source-exchange representation version, independent of package versions.
pub const SOURCE_VERSION: u32 = 1;
/// Opt-in credential-aware source exchange; v1 bytes and meaning remain unchanged.
pub const CREDENTIAL_SOURCE_VERSION: u32 = 2;
fn namespace(value: &str) -> bool {
    !value.is_empty()
        && value
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'-'))
}

/// Installed-source ownership is distinct from a native implementation at the same endpoint.
/// Binds an adapter identity, endpoint, package and exact configuration.
pub fn installed_origin(
    adapter: &str,
    endpoint: &str,
    package: Hash32,
    configuration: Hash32,
) -> Hash32 {
    let mut digest = Sha256::new();
    digest.update(b"kyubi/installed-source-origin/v1\0");
    digest.update((adapter.len() as u64).to_be_bytes());
    digest.update(adapter.as_bytes());
    digest.update((endpoint.len() as u64).to_be_bytes());
    digest.update(endpoint.as_bytes());
    digest.update(package.as_bytes());
    digest.update(configuration.as_bytes());
    Hash32::from_bytes(digest.finalize().into())
}

/// Protocol-neutral wire channel; the host validates names/encoding before admission.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WireProtocol {
    /// Package-declared canonical namespace, independent of implementation identity.
    pub namespace: String,
}
impl WireProtocol {
    /// Validate the open namespace without selecting a driver.
    pub fn representation(&self) -> Result<&str, ValueError> {
        if !namespace(&self.namespace) {
            return Err(ValueError::InvalidAdapterSource);
        }
        Ok(&self.namespace)
    }
}

/// Protocol-neutral wire channel; conversion does not dispatch protocol drivers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WireChannel {
    /// Canonical protocol namespace declared by the package.
    pub protocol: WireProtocol,
    /// Exact adapter-canonical native address, without the external envelope.
    pub address: String,
    /// Existing lossless PayloadEncoding name; no implicit value coercion.
    pub encoding: String,
}
impl WireChannel {
    /// Admit an exact native/external identity using package-supplied protocol metadata.
    pub fn source_channel(
        &self,
        device: &crate::DeviceId,
    ) -> Result<crate::SourceChannel, ValueError> {
        let adapter = self.protocol.representation()?.to_owned();
        let encoding = crate::PayloadEncoding::from_name(&self.encoding)
            .ok_or(ValueError::InvalidAdapterSource)?;
        Ok(crate::SourceChannel {
            device: device.clone(),
            adapter,
            address: ChannelAddress::new(&self.address)?,
            encoding,
        })
    }
}

/// Bounded host request. No command/write operation is defined.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceRequest {
    /// Fixed exchange representation version.
    pub version: u32,
    /// Monotonically increasing session-local correlation; never wraps/reuses.
    pub request_id: u64,
    /// Exactly one read-only lifecycle operation.
    pub operation: SourceOperation,
}

/// Host-driven lifecycle; a read request supplies bounded backpressure.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum SourceOperation {
    /// Discover this running implementation before supplying connection settings.
    Describe {},
    /// Connect using reviewed settings and an exact requested signal selection.
    Open {
        /// Captured adapter settings; secrets must be host-resolved references.
        settings: SetupDraft,
        /// Exact allowed channels; an empty list permits only discovery.
        channels: Vec<WireChannel>,
    },
    /// Discover a bounded page if advertised; otherwise operator declares channels.
    Browse {
        /// Opaque previous-page token; None starts a traversal.
        cursor: Option<String>,
        /// Host-owned nonzero maximum returned channels, validated by the host.
        limit: usize,
    },
    /// Pull at most one bounded observation batch from the selected channels.
    Read {
        /// Host-owned nonzero batch capacity, validated independently on receipt.
        limit: usize,
    },
    /// Stop device intake and release the adapter's session; no pending writes exist.
    Close {},
}

/// Lossless value offered by a read-only adapter; the host assigns receive/run times.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WireSample {
    /// Must match one channel in the reviewed selection, including encoding.
    pub channel: WireChannel,
    /// Exact bytes in the declared encoding; no host scalar conversion.
    pub payload: Vec<u8>,
    /// Advisory source clock, never substituted for receive time.
    pub source_time_ms: Option<i64>,
    /// Canonical quality-class code, validated by the host.
    pub quality: Option<u8>,
    /// Optional protocol-native status, independent of canonical quality.
    pub status: Option<u32>,
}

/// Correlated adapter response. Unknown/duplicate fields are rejected during decoding.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceReply {
    /// Fixed exchange representation version.
    pub version: u32,
    /// Must match the single outstanding request.
    pub request_id: u64,
    /// Typed operation result; a mismatched variant is a protocol failure.
    pub result: SourceResult,
}

/// Read results advertise no device mutation authority.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum SourceResult {
    /// Running implementation must match the pinned installed package identity/version.
    Described {
        /// Independent implementation identity.
        id: String,
        /// Installed immutable implementation version.
        version: String,
        /// Actual supported read capabilities, checked against the package.
        capabilities: Vec<crate::adapter::ReadCapability>,
        /// Namespace/code bindings returned by the installed implementation, never driver dispatch.
        protocols: Vec<WireProtocol>,
        /// V2 running requirements must exactly match the reviewed manifest.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        credentials: Vec<crate::credentials::CredentialDeclaration>,
    },
    /// Connection established; no successful data collection is implied.
    Opened {},
    /// One bounded discovery page, with an explicit continuation token.
    Browsed {
        /// Page channel declarations.
        channels: Vec<WireChannel>,
        /// None ends this traversal.
        next: Option<String>,
    },
    /// One bounded observation batch; idle may be healthy.
    Read {
        /// Exact selected-channel values.
        samples: Vec<WireSample>,
    },
    /// Device intake/session closed.
    Closed {},
    /// Fixed error category; never echo vendor diagnostics or credentials on stdout.
    Failed {
        /// Explicit adapter outcome, never inferred from an empty read.
        reason: SourceFailure,
    },
}

/// Operator-actionable error classes; host presentation supplies the wording.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceFailure {
    /// Package does not support this operation or resource shape.
    Unsupported,
    /// Adapter settings need correction.
    Configuration,
    /// Endpoint cannot currently be reached.
    Unreachable,
    /// Endpoint owner has not authorized this identity.
    Authentication,
    /// Certificate preparation or explicit trust review is required.
    TrustRequired,
    /// Established session was lost; only the host coordinates its restart.
    Disconnected,
}
