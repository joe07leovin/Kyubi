//! Read-only installed-source identities and process messages (ADR 0037).
//! Source-v3 uses one bounded UTF-8 JSON document plus LF per frame, independently
//! of the platform's console encoding. Business-v1 framing remains unchanged.
use crate::connection_setup::SetupDraft;
use kyubi_core::{ChannelAddress, Hash32, ValueError};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Immutable source-exchange representation version, independent of package versions.
pub const SOURCE_VERSION: u32 = 3;
/// Immutable replay capability version label in the existing compatibility exchange.
pub const POSITION_LABEL: &str = "source-position";
/// Current interpretation of the opaque batch receipt lifecycle.
pub const POSITION_VERSION: &str = "1";
/// Credential-aware source exchange, with transient private values only in Open.
pub const CREDENTIAL_SOURCE_VERSION: u32 = 4;
/// Trusted, non-secret process context supplied by composition, never device input.
pub const COLLECTOR_ID_ENV: &str = "KYUBI_COLLECTOR_ID";
/// Stable source identity for local identity and state ownership.
pub const SOURCE_ID_ENV: &str = "KYUBI_SOURCE_ID";
/// Package-owned mutable state directory; never the collector's WAL directory.
pub const DATA_DIRECTORY_ENV: &str = "KYUBI_ADAPTER_DATA_DIRECTORY";
/// Captured certificate-preparation policy, containing no private material.
pub const SECURITY_POLICY_ENV: &str = "KYUBI_ADAPTER_SECURITY_POLICY";
/// Admission budget for reading the package's own immutable manifest.
pub const MANIFEST_BYTES_ENV: &str = "KYUBI_ADAPTER_MANIFEST_BYTES";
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
    ///
    /// # Errors
    /// The namespace is empty or violates the canonical namespace grammar.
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
    /// Adapter-owned per-channel read options. They are configuration, not
    /// part of the raw channel hash; source ownership binds their exact values.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub settings: std::collections::BTreeMap<String, String>,
    /// Canonical protocol namespace declared by the package.
    pub protocol: WireProtocol,
    /// Exact adapter-canonical native address, without the external envelope.
    pub address: String,
    /// Existing lossless PayloadEncoding name; no implicit value coercion.
    pub encoding: String,
}
impl WireChannel {
    /// Admit an exact native/external identity using package-supplied protocol metadata.
    ///
    /// # Errors
    /// The namespace or encoding name is invalid, or the address is empty.
    pub fn source_channel(
        &self,
        device: &kyubi_core::DeviceId,
    ) -> Result<kyubi_core::SourceChannel, ValueError> {
        let adapter = self.protocol.representation()?.to_owned();
        let encoding = kyubi_core::PayloadEncoding::from_name(&self.encoding)
            .ok_or(ValueError::InvalidAdapterSource)?;
        Ok(kyubi_core::SourceChannel {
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

/// Capability purpose of one independently owned package session.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourcePurpose {
    /// Live intake owns the package's subscription or polling state.
    #[default]
    Collect,
    /// Independent read-only address discovery.
    Browse,
    /// Independent historical reads; do not start live intake.
    History,
}

/// Host-driven lifecycle; a read request supplies bounded backpressure.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum SourceOperation {
    /// Read actual far-side version evidence from the opened session.
    PeerVersions {},
    /// Discover this running implementation before supplying connection settings.
    Describe {},
    /// Connect using reviewed settings and an exact requested signal selection.
    Open {
        /// Stable host-owned source identity, independent of package settings.
        connection: String,
        /// Last sealed position for this ownership; absent for ordinary sources.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        resume: Option<String>,
        /// Explicit session purpose; optional for existing current-value packages.
        #[serde(default)]
        purpose: SourcePurpose,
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
    /// Stop new intake, then continue Read until all admitted events are drained.
    StopIntake {},
    /// Receipt of an atomic durable batch, before another read or shutdown.
    SealedThrough {
        /// Exact token the source attached to that batch.
        token: String,
    },
    /// Independent, read-only historical traversal of one selected channel.
    History {
        /// Exact channel/span/cursor captured by the recovery consumer.
        query: crate::adapter_capabilities::HistoryQuery,
        /// Maximum returned observations, independent of the adapter's own batching.
        limit: usize,
    },
    /// Adapter-owned read-only settings validation; grants no activation.
    Validate {
        /// Exact declared settings, containing references rather than credentials.
        settings: SetupDraft,
    },
    /// Review one declared local preparation action without executing it.
    ReviewSetup {
        /// Exact declared settings.
        settings: SetupDraft,
        /// Stable declared action identifier.
        action: String,
        /// Host-supplied revision and actor binding.
        context: crate::adapter_capabilities::SetupContext,
    },
    /// Execute only the exact independently confirmed preparation review.
    ConfirmSetup {
        /// Exact settings from the review.
        settings: SetupDraft,
        /// Exact declared action identifier.
        action: String,
        /// Original host-supplied revision/actor binding.
        context: crate::adapter_capabilities::SetupContext,
        /// Review digest; never an implicit trust grant from connection testing.
        digest: String,
    },
    /// Stop device intake and release the adapter's session; no pending writes exist.
    Close {},
    /// An approved settings revision for the open session ("settings N"). The
    /// host has validated it against the declaration; the package applies its
    /// live fields to the next decision and, for reconnect fields, drains,
    /// reconnects on the same process and resumes. Admitted readings stay
    /// held until sealed, so nothing is lost.
    Settings {
        /// Host-owned revision label.
        revision: String,
        /// The complete new settings.
        settings: SetupDraft,
    },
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

/// Source-only diagnostics. A package cannot report a WAL-integrity decision or
/// choose the log/device scope of an alarm; the host owns those authorities.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum SourceNotice {
    /// Transient connection failure; detail remains inside the adapter.
    ConnectionFailure {},
    /// An expired local identity prevents connection until replaced.
    IdentityExpired {},
    /// Public server identity requires explicit review.
    ServerCertificateRejected {
        /// Public fingerprint as reported by the adapter.
        thumbprint: String,
        /// Public rejected certificate location.
        file: String,
    },
    /// The local public certificate is near expiry.
    ClientCertificateExpiring {
        /// Public certificate location; never a private key.
        file: String,
        /// Certificate's expiry in RFC 3339.
        not_after: String,
    },
    /// The local public certificate expired.
    ClientCertificateExpired {
        /// Public certificate location.
        file: String,
        /// Certificate's expiry in RFC 3339.
        not_after: String,
    },
    /// The adapter's explicitly bounded diagnostic handoff overflowed.
    AlarmOverflow {
        /// Number of diagnostics not delivered; zero is invalid.
        count: u64,
    },
}

/// Ordered subscription evidence. Polling packages may return snapshot samples;
/// streaming packages preserve readings and gap events in their original order.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum WireEvent {
    /// Source-wide loss report. The host owns per-channel gaps and retry evidence.
    Loss {
        /// Disconnected or silence canonical cause code.
        cause: u8,
    },
    /// Source diagnostic, independent of raw reading/gap order.
    Notice {
        /// Fixed diagnostic class and public certificate metadata only.
        notice: SourceNotice,
    },
    /// Lossless observed representation, explicitly bound to a selected address.
    Reading {
        /// Reviewed channel identity; the observation may report a changed value type.
        selected: WireChannel,
        /// Exact observed value. Address and namespace must match `selected`.
        sample: WireSample,
    },
    /// Adapter-observed gap; only the engine can seal or recover it.
    Gap {
        /// Reviewed channel affected by the gap.
        channel: WireChannel,
        /// Canonical gap-cause code, interpreted by the domain model.
        cause: u8,
        /// Last observed host-wall millisecond at the adapter.
        last_seen_ms: i64,
        /// Adapter detection wall millisecond; clock rollback remains visible.
        detected_at_ms: i64,
    },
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
    /// Replayable samples and their one atomic sealed boundary.
    Positioned {
        /// One ordinary Read or ordered Events result; no nested position or other operation.
        batch: Box<SourceResult>,
        /// Opaque position; no host interpretation.
        token: String,
    },
    /// Far-side confirmation of the supplied durable token completed.
    SealedThrough {},
    /// Neutral version observations, including explicit unannounced values.
    PeerVersions {
        /// One observation per declared label.
        versions: Vec<crate::adapter_versions::PeerVersion>,
    },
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
        credentials: Vec<kyubi_credentials::CredentialDeclaration>,
    },
    /// Session admitted; actual device health and collection readiness are separate.
    Opened {
        /// Actual observed state; process-pipe liveness never implies device health.
        link: crate::operations::LinkState,
    },
    /// One bounded discovery page, with an explicit continuation token.
    Browsed {
        /// Page channel declarations.
        channels: Vec<WireChannel>,
        /// Optional adapter-owned names; absent metadata retains exact addresses.
        #[serde(default)]
        names: Vec<crate::adapter_capabilities::DiscoveredChannel>,
        /// Omitted resources with adapter-owned canonical identities and reasons.
        #[serde(default)]
        issues: Vec<crate::adapter_capabilities::BrowseIssue>,
        /// None ends this traversal.
        next: Option<String>,
        /// A final page can still be incomplete because a declared browse limit was reached.
        complete: bool,
    },
    /// One bounded observation batch; idle may be healthy.
    Read {
        /// Exact selected-channel values.
        samples: Vec<WireSample>,
    },
    /// Ordered streaming observations; requires the declared subscribe capability.
    Events {
        /// Adapter-observed source health, separate from process-pipe liveness.
        link: crate::operations::LinkState,
        /// One bounded ordered batch; no sample or gap may be silently discarded.
        events: Vec<WireEvent>,
        /// True only when intake has ended and this batch exhausts its queue.
        finished: bool,
        /// Fixed failure class, never raw vendor diagnostics. A terminal issue
        /// is surfaced only after the complete admitted queue has drained.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        issue: Option<SourceFailure>,
    },
    /// New device intake has stopped; already admitted events still need reading.
    IntakeStopped {},
    /// One independent historical page, with explicit eligibility/completeness.
    History {
        /// The engine alone converts this evidence into sealed recovery records.
        page: crate::adapter_capabilities::HistoryPage,
    },
    /// Read-only validation outcome, not a running collector.
    Validated {
        /// Structured, value-redacted adapter explanation.
        report: crate::connection_setup::SetupReport,
    },
    /// Proposed local preparation action; no mutation has happened.
    SetupReviewed {
        /// Exact adapter review binding and structured explanation.
        review: crate::connection_setup::SetupReview,
    },
    /// Explicitly confirmed local preparation completed, separate from activation.
    SetupConfirmed {
        /// Structured result, never raw credentials or device writes.
        report: crate::connection_setup::SetupReport,
    },
    /// Device intake/session closed.
    Closed {},
    /// The revision is in effect (`reconnected` when the session reconnected for it).
    SettingsApplied {
        /// The revision now in effect.
        revision: String,
        /// Whether the session reconnected to apply it.
        reconnected: bool,
    },
    /// The package refused the revision; the previous one stays in effect.
    SettingsRefused {
        /// The revision refused.
        revision: String,
        /// Bounded plain reason.
        reason: String,
    },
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
    /// A confirmed local preparation may have completed; inspect evidence before retry.
    Uncertain,
    /// Captured frame, value or resource capacity cannot represent the requested result.
    Budget,
    /// Package does not support this operation or resource shape.
    Unsupported,
    /// Adapter settings need correction.
    Configuration,
    /// Supplied engineering document is malformed or has an unrecognized layout.
    MalformedDocument,
    /// Endpoint cannot currently be reached.
    Unreachable,
    /// Endpoint owner has not authorized this identity.
    Authentication,
    /// Certificate preparation or explicit trust review is required.
    TrustRequired,
    /// A replaceable local identity expired; do not fabricate a write outcome.
    IdentityExpired,
    /// Established session was lost; only the host coordinates its restart.
    Disconnected,
}

impl SourceFailure {
    /// Immutable protocol categories, used for exact envelope-budget admission.
    pub const ALL: &'static [Self] = &[
        Self::Uncertain,
        Self::Budget,
        Self::Unsupported,
        Self::Configuration,
        Self::MalformedDocument,
        Self::Unreachable,
        Self::Authentication,
        Self::TrustRequired,
        Self::IdentityExpired,
        Self::Disconnected,
    ];
}
