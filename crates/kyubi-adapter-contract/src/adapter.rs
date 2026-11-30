//! Installed adapter package contracts. Metadata is not permission to execute code.

/// Failure reading, reviewing, or installing a package.
#[derive(thiserror::Error)]
pub enum PackageRepositoryError {
    /// The repository refused the request with an existing diagnostic.
    #[error("{0}")]
    Refused(String),
    /// A repository operation failed with a retained underlying cause.
    #[error("{message}")]
    Failed {
        /// Existing operator-facing diagnostic.
        message: String,
        /// Original repository failure.
        #[source]
        source: kyubi_core::AdapterError,
    },
}

/// Invalid package manifest or native inventory.
#[derive(Debug, thiserror::Error)]
pub enum ManifestError {
    /// The package version declarations are invalid.
    #[error("{0}")]
    Versions(#[from] crate::adapter_versions::VersionError),
    /// A declaration section is malformed, or refused by the crate that reads it.
    #[error("Declaration section {name} is invalid: {reason}")]
    Section {
        /// The section's key in the manifest's `sections` table (the reader's `DeclarationSection::NAME`).
        name: String,
        /// Why it was refused.
        reason: String,
    },
    /// The channel draft is invalid.
    #[error("{0}")]
    Draft(#[from] crate::connection_setup::SetupError),
    /// The setup or delivery declaration is invalid.
    #[error("{0}")]
    Declaration(&'static str),
    /// The required delivery declaration is absent.
    #[error("Delivery contract missing")]
    MissingDelivery,
    /// The sum of declared file sizes cannot be represented.
    #[error("Package byte count overflow")]
    ByteOverflow,

    /// Invalid source reference rating.
    #[error("Invalid source reference rating")]
    Rating,
    /// Invalid native package inventory.
    #[error("Invalid native package inventory")]
    Inventory,
    /// Package does not declare per-channel read options.
    #[error("Package does not declare per-channel read options")]
    ChannelOptions,
    /// Invalid implementation version.
    #[error("Invalid implementation version")]
    ImplementationVersion,
    /// Runtime document must name a declared non-code package file.
    #[error("Runtime document must name a declared non-code package file")]
    RuntimeDocument,
    /// IndependentChannelSettings validation failed.
    #[error(
        "Channel settings require an independent declaration without connection preparation actions"
    )]
    IndependentChannelSettings,
    /// Invalid or unsupported adapter manifest.
    #[error("Invalid or unsupported adapter manifest")]
    Manifest,
    /// Signal packages require their own reference performance declaration.
    #[error("Signal packages require their own reference performance declaration")]
    MissingRating,
    /// Package resource and read contract do not match.
    #[error("Package resource and read contract do not match")]
    ResourceContract,
    /// Delivery packages require only their delivery contract.
    #[error("Delivery packages require only their delivery contract")]
    DeliveryContract,
    /// Source packages cannot declare delivery authority.
    #[error("Source packages cannot declare delivery authority")]
    SourceAuthority,
    /// Repeated package capability or namespace.
    #[error("Repeated package capability or namespace")]
    RepeatedCapability,
    /// Invalid runtime requirement.
    #[error("Invalid runtime requirement")]
    RuntimeRequirement,
    /// Invalid entry arguments.
    #[error("Invalid entry arguments")]
    EntryArguments,
    /// Invalid, duplicate or unbound package file.
    #[error("Invalid, duplicate or unbound package file")]
    PackageFile,
    /// Package exceeds its budget or lacks the selected artifact.
    #[error("Package exceeds its budget or lacks the selected artifact")]
    Budget,
    /// Unsupported credential manifest or contract.
    #[error("Unsupported credential manifest or contract")]
    CredentialContract,
    /// Credential requirements must name distinct Reference fields.
    #[error("Credential requirements must name distinct Reference fields")]
    CredentialFields,
    /// Every Reference field needs an explicit credential requirement.
    #[error("Every Reference field needs an explicit credential requirement")]
    CredentialCoverage,
    /// Sealed-through requires a signal source and a declared position byte budget.
    #[error("Sealed-through requires a signal source and a declared position byte budget")]
    PositionBudget,
    /// Sealed-through requires the supported source-position version declaration.
    #[error("Sealed-through requires the supported source-position version declaration")]
    PositionContract,
}

use crate::connection_setup::SetupAdapter;
use kyubi_core::Hash32;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    num::NonZeroUsize,
};

/// Manifest and installation receipt representation version, not an operating limit.
pub const PACKAGE_VERSION: u32 = 1;
/// Explicit credential-aware manifest version; legacy bytes remain version one.
pub const CREDENTIAL_PACKAGE_VERSION: u32 = 2;
/// Manifest filename inside a package; it is not an executable entry point.
pub const MANIFEST_FILE: &str = "adapter.toml";

/// Read capabilities advertised by an installed implementation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReadCapability {
    /// Adapter-owned validation and explicitly reviewed local preparation.
    Setup,
    /// Bounded current-value reads.
    Read,
    /// Resource discovery; absence requires explicit resource declaration.
    Browse,
    /// Subscription data, pulled through the host's bounded source exchange.
    Subscribe,
    /// Historical reads with explicit source eligibility.
    History,
    /// Business-page read plans and decoding through the existing business contract.
    BusinessPages,
    /// Host confirms only durably sealed batches.
    SealedThrough,
}

/// Resource capability determines which installed contract applies.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResourceKind {
    /// Typed observations and source status/gap events.
    #[default]
    Signals,
    /// Resource observations with business identities and revisions.
    Business,
    /// Sealed-record delivery, with no source or command authority.
    Sink,
    /// Read-only extraction of labels from supplied engineering documents.
    Names,
    /// A gateway write driver: one attempt per command, no policy or audit.
    Write,
    /// A gateway command intake: requests in, results out, no policy or audit.
    Intake,
    /// A file scanner run before Kyubi parses a file from outside (scan-v1): one verdict per
    /// file, no source, delivery or command authority.
    Scan,
}

/// Installed code entry point. No shell expansion or post-install script exists.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum EntryPoint {
    /// Execute the reviewed package artifact directly.
    Native {
        /// Package-relative file named in the manifest hashes.
        artifact: String,
        /// Fixed arguments belonging to the reviewed package.
        arguments: Vec<String>,
    },
    /// Invoke a separately registered runtime, such as a JVM or interpreter.
    Runtime {
        /// Host runtime-profile identity; never a program path supplied by a source.
        runtime: String,
        /// Package-relative file passed using the runtime's declared invocation.
        artifact: String,
        /// Fixed reviewed entry-point arguments.
        arguments: Vec<String>,
    },
}
impl EntryPoint {
    /// Exact relative artifact selected for execution after installation approval.
    pub fn artifact(&self) -> &str {
        match self {
            Self::Native { artifact, .. } | Self::Runtime { artifact, .. } => artifact,
        }
    }
}

/// A file whose exact bytes are covered by the explicit package review.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PackageFile {
    /// Slash-separated portable relative path, with no links or parent traversal.
    pub path: String,
    /// Lowercase SHA-256 of the exact file contents; not publisher authentication.
    pub sha256: String,
    /// Exact file length in bytes.
    pub bytes: u64,
}

/// Package-owned reference performance contract. This describes a qualification
/// fixture, not an unconditional throughput guarantee on arbitrary hardware.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceRating {
    /// Minimum sealed source values per second under the stated conditions.
    pub values_per_second: std::num::NonZeroU64,
    /// Drive the source for this many milliseconds before measurement.
    pub warmup_ms: std::num::NonZeroU64,
    /// Measure durable delivery for this many milliseconds, including final flush.
    pub measurement_ms: std::num::NonZeroU64,
    /// Required source, selection, sampling, polling and deployment conditions.
    pub conditions: String,
}
impl SourceRating {
    /// Refuse unusable or overflowing declarations without imposing a host rate.
    ///
    /// # Errors
    /// The conditions text is empty or contains controls, or the total warmup and measurement duration overflows.
    pub fn validate(&self) -> Result<(), ManifestError> {
        if self.conditions.trim().is_empty()
            || self.conditions.chars().any(char::is_control)
            || self
                .warmup_ms
                .get()
                .checked_add(self.measurement_ms.get())
                .is_none()
        {
            return Err(ManifestError::Rating);
        }
        Ok(())
    }
}

/// Versioned package identity, safe form declaration and execution requirements.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AdapterManifest {
    /// Maximum UTF-8 bytes in an opaque replay position, required with sealed-through.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position_bytes: Option<NonZeroUsize>,
    /// Sections owned by the crates that read them, by name; stored as data, never read here.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub sections: BTreeMap<String, serde_json::Value>,
    /// Optional immutable implementation version when a site republishes data only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub implementation_version: Option<String>,
    /// Logical runtime document keys to reviewed inventory paths.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub data: BTreeMap<String, String>,
    /// Opaque far-side compatibility and offered destination representations.
    #[serde(
        default,
        skip_serializing_if = "crate::adapter_versions::Compatibility::is_empty"
    )]
    pub compatibility: crate::adapter_versions::Compatibility,
    /// Fixed manifest representation version.
    pub format_version: u32,
    /// Independent implementation identity; also the declaration's identity.
    pub id: String,
    /// Immutable package version; equal ID/version with different bytes conflicts.
    pub version: String,
    /// Claimed publisher, shown as unverified unless independently authenticated.
    pub publisher: String,
    /// Exact versioned installed capability contract.
    pub contract: String,
    /// Protocol namespaces; distinct from this implementation's identity.
    pub protocols: Vec<String>,
    /// Supported platform keys; `portable` requires an installed runtime profile.
    pub platforms: Vec<String>,
    /// Supported data/resource boundary.
    pub resources: ResourceKind,
    /// Actual implemented read capabilities; these grant no write authority.
    pub capabilities: Vec<ReadCapability>,
    /// Delivery contract and budgets, required only for sink packages.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sink: Option<crate::adapter_sink::Declaration>,
    /// Gateway package declaration, required only for write and intake packages.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<crate::adapter_write::Declaration>,
    /// Optional candidate-generation seed for the shared source outage policy.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outage_heartbeat_ms: Option<std::num::NonZeroU64>,
    /// Required for signal packages at installation; absent for business packages.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub performance: Option<SourceRating>,
    /// Fields and explicit preparation actions supplied to the common wizard.
    pub setup: SetupAdapter,
    /// Optional per-channel read fields, interpreted only by this package.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel_setup: Option<SetupAdapter>,
    /// Opt-in v2 credential requirements; absent legacy field stays absent on serialization.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub credentials: Vec<kyubi_credentials::CredentialDeclaration>,
    /// Reviewed executable or interpreter artifact.
    pub entry: EntryPoint,
    /// Exact package inventory; the manifest itself is separately hashed.
    pub files: Vec<PackageFile>,
}

/// Captured deployment budgets; every consumer receives these explicitly.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PackageLimits {
    /// Maximum bytes read to fingerprint a reviewed runtime executable.
    pub executable_bytes: NonZeroUsize,
    /// Maximum encoded manifest/registry document bytes.
    pub document_bytes: NonZeroUsize,
    /// Maximum total bytes in one package, including its manifest.
    pub package_bytes: NonZeroUsize,
    /// Maximum file count in one package.
    pub files: NonZeroUsize,
    /// Maximum retained managed package bytes, including orphaned staging data.
    pub installed_bytes: NonZeroUsize,
    /// Maximum registered versions; at capacity preserve prior registrations.
    pub versions: NonZeroUsize,
    /// Working buffer for streaming artifact verification and copying.
    pub copy_chunk_bytes: NonZeroUsize,
    /// Maximum managed filesystem entries examined for quota accounting.
    pub scan_entries: NonZeroUsize,
}

/// Portable package path admission shared by import and launch resolution.
pub fn package_path(value: &str) -> bool {
    !value.is_empty()
        && value.is_ascii()
        && !value.chars().any(|ch| {
            ch.is_control() || matches!(ch, '\\' | ':' | '?' | '*' | '"' | '<' | '>' | '|')
        })
        && value.split('/').all(|part| {
            let stem = part
                .split('.')
                .next()
                .unwrap_or_default()
                .to_ascii_uppercase();
            let device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
                || ["COM", "LPT"].iter().any(|prefix| {
                    stem.strip_prefix(prefix).is_some_and(|suffix| {
                        suffix.len() == 1 && matches!(suffix.as_bytes()[0], b'1'..=b'9')
                    })
                });
            !part.is_empty()
                && part != "."
                && part != ".."
                && !part.ends_with(['.', ' '])
                && !device
        })
}

impl ResourceKind {
    /// Kinds that read no plant source, so declare no read capability: a destination, the
    /// write side, and a scanner (it is handed a file's bytes).
    pub fn delivers_without_reading(self) -> bool {
        matches!(self, Self::Sink | Self::Write | Self::Intake | Self::Scan)
    }
}

impl AdapterManifest {
    /// Common native inventory. Packages fill their own capabilities, policies,
    /// protocol declarations and setup; no adapter is registered by this builder.
    ///
    /// # Errors
    /// The artifact filename is not a portable single component, its digest is not lowercase SHA-256, or its declared size is zero.
    pub fn native(
        setup: SetupAdapter,
        file: PackageFile,
        version: &str,
        contract: &str,
        resources: ResourceKind,
    ) -> Result<Self, ManifestError> {
        if !package_path(&file.path)
            || file.path.contains('/')
            || file.sha256.parse::<Hash32>().is_err()
            || file.sha256 != file.sha256.to_ascii_lowercase()
            || file.bytes == 0
        {
            return Err(ManifestError::Inventory);
        }
        Ok(Self {
            position_bytes: None,
            sections: BTreeMap::new(),
            data: Default::default(),
            implementation_version: None,
            compatibility: Default::default(),
            format_version: PACKAGE_VERSION,
            id: setup.id.clone(),
            version: version.into(),
            publisher: "Local build; verify publisher independently".into(),
            contract: contract.into(),
            protocols: Vec::new(),
            platforms: vec![format!(
                "{}-{}",
                std::env::consts::OS,
                std::env::consts::ARCH
            )],
            resources,
            capabilities: Vec::new(),
            sink: None,
            command: None,
            outage_heartbeat_ms: None,
            performance: None,
            setup,
            channel_setup: None,
            credentials: Vec::new(),
            entry: EntryPoint::Native {
                artifact: file.path.clone(),
                arguments: Vec::new(),
            },
            files: vec![file],
        })
    }
    /// Validate opaque per-channel options against their package declaration.
    /// There is no interpretation of setting names or addresses in shared code.
    ///
    /// # Errors
    /// Per-channel settings are undeclared or fail the declared setup constraints.
    pub fn validate_channel_settings(
        &self,
        channel: &crate::adapter_source::WireChannel,
    ) -> Result<(), ManifestError> {
        match &self.channel_setup {
            Some(schema) => schema
                .validate_draft_details(&crate::connection_setup::SetupDraft {
                    adapter: schema.id.clone(),
                    values: channel.settings.clone(),
                })
                .map_err(ManifestError::Draft),
            None if channel.settings.is_empty() => Ok(()),
            None => Err(ManifestError::ChannelOptions),
        }
    }
    /// Validate before showing Connect or admitting files; no code is launched.
    ///
    /// # Errors
    /// The manifest has an invalid identity, contract, file, runtime, setup, credential or version declaration, or exceeds its package budget.
    pub fn validate(&self, limits: PackageLimits) -> Result<(), ManifestError> {
        self.compatibility.validate()?;
        self.validate_position()?;
        for (name, section) in &self.sections {
            if name.trim().is_empty() || name.chars().any(char::is_control) || !section.is_object()
            {
                return Err(ManifestError::Section {
                    name: name.clone(),
                    reason: "a section has a plain name and is a table".into(),
                });
            }
        }
        if self
            .implementation_version
            .as_ref()
            .is_some_and(|v| v.is_empty() || v.chars().any(char::is_control))
        {
            return Err(ManifestError::ImplementationVersion);
        }
        for (key, path) in &self.data {
            if !package_path(key)
                || !package_path(path)
                || path == self.entry.artifact()
                || !self.files.iter().any(|f| &f.path == path)
            {
                return Err(ManifestError::RuntimeDocument);
            }
        }
        let text = |value: &str| !value.trim().is_empty() && !value.chars().any(char::is_control);
        self.setup.validate().map_err(ManifestError::Declaration)?;
        if let Some(channel) = &self.channel_setup {
            channel.validate().map_err(ManifestError::Declaration)?;
            if channel.id == self.setup.id || !channel.actions.is_empty() {
                return Err(ManifestError::IndependentChannelSettings);
            }
        }
        if !matches!(
            self.format_version,
            PACKAGE_VERSION | CREDENTIAL_PACKAGE_VERSION
        ) || self.id != self.setup.id
            || !text(&self.version)
            || !text(&self.publisher)
            || self.protocols.is_empty()
            || self.platforms.is_empty()
            || (self.capabilities.is_empty() && !self.resources.delivers_without_reading())
            || self
                .protocols
                .iter()
                .chain(&self.platforms)
                .any(|s| !text(s))
            || self.files.is_empty()
            || self.files.len() > limits.files.get()
            || !package_path(self.entry.artifact())
        {
            return Err(ManifestError::Manifest);
        }
        self.validate_credentials()?;
        match (&self.resources, &self.performance) {
            (ResourceKind::Signals, Some(rating)) => rating.validate()?,
            (
                ResourceKind::Business
                | ResourceKind::Names
                | ResourceKind::Write
                | ResourceKind::Intake
                | ResourceKind::Scan,
                None,
            ) => {}
            (ResourceKind::Sink, Some(rating)) => rating.validate()?,
            _ => {
                return Err(ManifestError::MissingRating);
            }
        }
        let expected_contract = match self.resources {
            ResourceKind::Signals if self.format_version == CREDENTIAL_PACKAGE_VERSION => {
                "source-v4"
            }
            ResourceKind::Signals => "source-v3",
            ResourceKind::Business => "business-v1",
            ResourceKind::Sink => crate::adapter_sink::CONTRACT,
            ResourceKind::Names => "source-v3",
            ResourceKind::Write => crate::adapter_write::WRITE_CONTRACT,
            ResourceKind::Intake => crate::adapter_write::INTAKE_CONTRACT,
            ResourceKind::Scan => crate::adapter_scan::SCAN_CONTRACT,
        };
        if self.contract != expected_contract
            || (self.resources == ResourceKind::Signals
                && !self.capabilities.contains(&ReadCapability::Read))
            || (self.resources == ResourceKind::Business
                && !self.capabilities.contains(&ReadCapability::BusinessPages))
            || (self.resources == ResourceKind::Names
                && (self.capabilities != [ReadCapability::Browse] || self.channel_setup.is_some()))
            || (self.resources == ResourceKind::Scan
                && (!self.capabilities.is_empty() || self.channel_setup.is_some()))
        {
            return Err(ManifestError::ResourceContract);
        }
        if self.resources == ResourceKind::Sink {
            if !self.capabilities.is_empty() || self.channel_setup.is_some() || self.sink.is_none()
            {
                return Err(ManifestError::DeliveryContract);
            }
            self.sink
                .as_ref()
                .ok_or(ManifestError::MissingDelivery)?
                .validate()
                .map_err(ManifestError::Declaration)?;
        } else if self.sink.is_some() {
            return Err(ManifestError::SourceAuthority);
        }
        let gateway = matches!(self.resources, ResourceKind::Write | ResourceKind::Intake);
        match &self.command {
            Some(declaration)
                if gateway
                    && self.capabilities.is_empty()
                    && self.channel_setup.is_none()
                    && declaration.adapter.is_some() == (self.resources == ResourceKind::Write) =>
            {
                declaration.validate().map_err(ManifestError::Declaration)?;
            }
            None if !gateway => {}
            _ => return Err(ManifestError::ResourceContract),
        }
        let unique = |items: &[String]| items.iter().collect::<BTreeSet<_>>().len() == items.len();
        if !unique(&self.protocols)
            || !unique(&self.platforms)
            || self.capabilities.iter().collect::<BTreeSet<_>>().len() != self.capabilities.len()
        {
            return Err(ManifestError::RepeatedCapability);
        }
        match &self.entry {
            EntryPoint::Runtime {
                runtime, arguments, ..
            } => {
                if !text(runtime) || arguments.iter().any(|v| v.contains('\0')) {
                    return Err(ManifestError::RuntimeRequirement);
                }
            }
            EntryPoint::Native { arguments, .. } => {
                if self.platforms.iter().any(|p| p == "portable")
                    || arguments.iter().any(|v| v.contains('\0'))
                {
                    return Err(ManifestError::EntryArguments);
                }
            }
        }
        let mut names = BTreeSet::new();
        let mut bytes = 0_u64;
        for file in &self.files {
            if !package_path(&file.path)
                || file.path.eq_ignore_ascii_case(MANIFEST_FILE)
                || !names.insert(file.path.to_ascii_lowercase())
                || file.sha256.parse::<Hash32>().is_err()
                || file.sha256 != file.sha256.to_ascii_lowercase()
            {
                return Err(ManifestError::PackageFile);
            }
            bytes = bytes
                .checked_add(file.bytes)
                .ok_or(ManifestError::ByteOverflow)?;
        }
        if bytes > limits.package_bytes.get() as u64
            || !self
                .files
                .iter()
                .any(|file| file.path == self.entry.artifact())
        {
            return Err(ManifestError::Budget);
        }
        Ok(())
    }

    /// Validate the opt-in security contract without I/O or deployment default substitution.
    ///
    /// # Errors
    /// Credential requirements do not match the declared reference fields or credential contract.
    pub fn validate_credentials(&self) -> Result<(), ManifestError> {
        let v2 = self.format_version == CREDENTIAL_PACKAGE_VERSION;
        if (!v2
            && (self.format_version != PACKAGE_VERSION
                || !self.credentials.is_empty()
                || (self.resources == ResourceKind::Signals && self.contract != "source-v3")))
            || (v2
                && ((self.resources != ResourceKind::Signals
                    && self.resources != ResourceKind::Sink)
                    || (self.resources == ResourceKind::Signals
                        && (self.contract != "source-v4" || self.credentials.is_empty()))
                    || (self.resources == ResourceKind::Sink
                        && self.contract != crate::adapter_sink::CONTRACT)))
        {
            return Err(ManifestError::CredentialContract);
        }
        if v2 {
            validate_credential_fields(&self.setup, &self.credentials)?;
        }
        Ok(())
    }
}

/// Validate explicit credential metadata against the declared Reference fields.
///
/// # Errors
/// A field is unknown, duplicated, not a Reference, or lacks a requirement.
pub fn validate_credential_fields(
    setup: &SetupAdapter,
    credentials: &[kyubi_credentials::CredentialDeclaration],
) -> Result<(), ManifestError> {
    use crate::connection_setup::SetupValueKind;
    let mut declared = BTreeSet::new();
    for credential in credentials {
        if !declared.insert(&credential.field)
            || !setup.fields.iter().any(|field| {
                field.id == credential.field && matches!(field.kind, SetupValueKind::Reference)
            })
        {
            return Err(ManifestError::CredentialFields);
        }
    }
    if setup.fields.iter().any(|field| {
        matches!(field.kind, SetupValueKind::Reference) && !declared.contains(&field.id)
    }) {
        return Err(ManifestError::CredentialCoverage);
    }
    Ok(())
}

/// Recorded immutable installation; configuration pins both identity and digest.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InstalledAdapter {
    /// Exact installed manifest.
    pub manifest: AdapterManifest,
    /// Hash of the admitted manifest bytes, which bind all artifact hashes.
    pub digest: String,
    /// Actual retained package bytes, manifest included.
    pub bytes: u64,
}

/// Exact code-install review, never a generic execution authorization.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PackageReview {
    /// Package identity/content proposed for installation.
    pub package: InstalledAdapter,
    /// Expected registry revision; another installer invalidates the review.
    pub expected: String,
    /// Host-created digest binding the source bytes, registry base and package.
    pub review: String,
}

/// Installed-package infrastructure port; application policy stays outside storage.
pub trait PackageRepository: Send {
    /// Inspect exact installed versions without executing their code.
    ///
    /// # Errors
    /// The installed package inventory cannot be read or validated.
    fn installed(&self) -> Result<Vec<InstalledAdapter>, PackageRepositoryError>;
    /// Inspect a host-local candidate without installing or launching it.
    ///
    /// # Errors
    /// The candidate package cannot be read or fails review.
    fn review(&self, source: &str) -> Result<PackageReview, PackageRepositoryError>;
    /// Revalidate and publish the exact explicitly trusted candidate.
    ///
    /// # Errors
    /// The package or review is invalid, stale, or cannot be installed.
    fn install(
        &mut self,
        source: &str,
        review: &str,
    ) -> Result<InstalledAdapter, PackageRepositoryError>;
}

impl AdapterManifest {
    /// The section registered by `S`, decoded and checked by `S` alone; `None` when absent.
    ///
    /// # Errors
    /// The section does not decode as `S`, or `S` refuses it.
    pub fn section<S: kyubi_core::DeclarationSection>(&self) -> Result<Option<S>, ManifestError> {
        let refused = |reason: String| ManifestError::Section {
            name: S::NAME.into(),
            reason,
        };
        let Some(value) = self.sections.get(S::NAME) else {
            return Ok(None);
        };
        let section = S::deserialize(value).map_err(|e| refused(e.to_string()))?;
        section.check().map_err(refused)?;
        Ok(Some(section))
    }

    /// Store `section` under its registered name after `S` checks it.
    ///
    /// # Errors
    /// `S` refuses the section, or it does not encode as a table.
    pub fn set_section<S: kyubi_core::DeclarationSection>(
        &mut self,
        section: &S,
    ) -> Result<(), ManifestError> {
        let refused = |reason: String| ManifestError::Section {
            name: S::NAME.into(),
            reason,
        };
        section.check().map_err(refused)?;
        let mut value = serde_json::to_value(section).map_err(|e| refused(e.to_string()))?;
        // TOML has no null: an absent optional value is stored absent.
        fn drop_nulls(value: &mut serde_json::Value) {
            match value {
                serde_json::Value::Object(map) => {
                    map.retain(|_, v| !v.is_null());
                    map.values_mut().for_each(drop_nulls);
                }
                serde_json::Value::Array(items) => items.iter_mut().for_each(drop_nulls),
                _ => {}
            }
        }
        drop_nulls(&mut value);
        if !value.is_object() {
            return Err(refused("a section is a table".into()));
        }
        self.sections.insert(S::NAME.into(), value);
        Ok(())
    }
}

impl AdapterManifest {
    /// Replay is explicitly versioned; it never silently downgrades to unacknowledged reads.
    ///
    /// # Errors
    /// The replay-position contract or its token budget is invalid.
    pub fn validate_position(&self) -> Result<(), ManifestError> {
        if self.capabilities.contains(&ReadCapability::SealedThrough)
            != self.position_bytes.is_some()
            || (self.position_bytes.is_some() && self.resources != ResourceKind::Signals)
        {
            return Err(ManifestError::PositionBudget);
        }
        if self.position_bytes.is_some()
            && !self.compatibility.speaks.iter().any(|rule| {
                rule.label == crate::adapter_source::POSITION_LABEL
                    && rule
                        .accepted
                        .iter()
                        .any(|version| version == crate::adapter_source::POSITION_VERSION)
            })
        {
            return Err(ManifestError::PositionContract);
        }
        Ok(())
    }
}

impl From<String> for PackageRepositoryError {
    fn from(message: String) -> Self {
        Self::Refused(message)
    }
}
impl From<&str> for PackageRepositoryError {
    fn from(message: &str) -> Self {
        Self::Refused(message.to_owned())
    }
}

// Provider causes remain available through Error::source, but Debug must not
// expose a parser's captured document or credential-bearing input.
impl std::fmt::Debug for PackageRepositoryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PackageRepositoryError")
            .field("message", &self.to_string())
            .finish_non_exhaustive()
    }
}
