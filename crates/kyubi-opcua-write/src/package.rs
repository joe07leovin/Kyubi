//! The installed write-driver package: its manifest, and the `open` that reads
//! the reviewed write operating policy from the settings document (the same
//! owner the workspace reviews) and builds one [`OpcUaWriteDriver`].
use crate::OpcUaWriteDriver;
use kyubi_adapter_contract::adapter::{AdapterManifest, PackageFile, ResourceKind};
use kyubi_adapter_contract::adapter_write::{Declaration, DriverOpen, WRITE_CONTRACT};
use kyubi_adapter_contract::connection_setup::ConfigurationSettingsOwner as _;
use kyubi_core::SourceChannel;
use kyubi_opcua_common::write_settings::{WriteSettings, WriteSettingsOwner};
use std::num::{NonZeroU64, NonZeroUsize};

const POLICY: &str = include_str!("../../../connectors/kyubi-opcua-write/policy.toml");

/// Package-owned bounds.
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    /// Adapter id of the channels written (the reader's namespace).
    pub adapter: String,
    /// Protocols named in the manifest.
    pub protocols: Vec<String>,
    /// Worker threads.
    pub runtime_threads: NonZeroUsize,
    /// Pipe frame bound.
    pub frame_bytes: NonZeroUsize,
    /// Open wait.
    pub open_ms: NonZeroU64,
}

/// The package policy.
///
/// # Errors
/// The shipped policy file is invalid.
pub fn policy() -> Result<Policy, String> {
    toml::from_str(POLICY).map_err(|error| error.to_string())
}

/// The installation manifest for exact artifact bytes.
///
/// # Errors
/// The shipped declarations are invalid or the inventory is not.
pub fn manifest(path: String, sha256: String, bytes: u64) -> Result<AdapterManifest, String> {
    let policy = policy()?;
    let mut manifest = AdapterManifest::native(
        WriteSettingsOwner
            .declaration()
            .map_err(|error| error.to_string())?,
        PackageFile {
            path,
            sha256,
            bytes,
        },
        env!("CARGO_PKG_VERSION"),
        WRITE_CONTRACT,
        ResourceKind::Write,
    )
    .map_err(|error| error.to_string())?;
    manifest.protocols = policy.protocols;
    manifest.command = Some(Declaration {
        adapter: Some(policy.adapter),
        frame_bytes: policy.frame_bytes,
        open_ms: policy.open_ms,
        fencing: true,
    });
    Ok(manifest)
}

/// The effective settings: the retained draft over the document, the
/// document's own table, or the frozen historical policy with no document.
///
/// # Errors
/// The document or draft is invalid.
pub fn settings(open: &DriverOpen) -> Result<WriteSettings, String> {
    let owner = WriteSettingsOwner;
    let Some(text) = open.document.as_deref() else {
        return Ok(WriteSettings::legacy_019());
    };
    let document = match &open.saved {
        Some(draft) => owner
            .restore_saved(text, draft)
            .map_err(|error| error.to_string())?,
        None => text.to_owned(),
    };
    let requested = owner.read(&document).map_err(|error| error.to_string())?;
    WriteSettings::from_draft(&requested)
}

/// Build the driver for `channel` from the open frame; returns it and the
/// canonical settings (JSON text) the gateway binds into its policy digest.
///
/// # Errors
/// Invalid settings, or a target or endpoint the loopback simulator profile refuses.
pub fn open(
    channel: SourceChannel,
    open: &DriverOpen,
) -> Result<(OpcUaWriteDriver, String), String> {
    let settings = settings(open)?;
    let driver = OpcUaWriteDriver::demo_with_settings(
        open.endpoint.clone(),
        channel,
        open.state.clone().into(),
        open.acknowledge_insecure,
        settings,
    )
    .map_err(|error| error.to_string())?;
    let canonical = serde_json::to_string(&settings).map_err(|error| error.to_string())?;
    Ok((driver, canonical))
}
