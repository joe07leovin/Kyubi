//! Shared artifact inventory generation; packages supply all identity and operating settings.
use kyubi_adapter_contract::{
    adapter::{
        AdapterManifest, CREDENTIAL_PACKAGE_VERSION, PackageFile, ResourceKind, SourceRating,
    },
    adapter_sink::{CONTRACT, DeliveryPolicy},
    connection_setup::SetupAdapter,
};
use kyubi_credentials::CredentialDeclaration;
/// Adapter-owned artifact identity; its version is never the host crate's version.
pub struct NativeArtifact {
    /// Exact reviewed file inventory.
    pub file: PackageFile,
    /// The calling adapter's implementation version.
    pub version: String,
}
/// Build an installation manifest for exact artifact bytes and a package-owned declaration.
pub fn manifest(
    artifact: NativeArtifact,
    setup: SetupAdapter,
    policy: DeliveryPolicy,
    rating: SourceRating,
    credentials: Vec<CredentialDeclaration>,
    protocols: Vec<String>,
    compatibility: kyubi_adapter_contract::adapter_versions::Compatibility,
) -> Result<AdapterManifest, String> {
    let mut manifest = AdapterManifest::native(
        setup,
        artifact.file,
        &artifact.version,
        CONTRACT,
        ResourceKind::Sink,
    )
    .map_err(|error| error.to_string())?;
    manifest.format_version = CREDENTIAL_PACKAGE_VERSION;
    manifest.compatibility = compatibility;
    manifest.protocols = protocols;
    manifest.sink = Some(kyubi_adapter_contract::adapter_sink::Declaration {
        capabilities: [
            kyubi_adapter_contract::adapter_sink::Capability::Validate,
            kyubi_adapter_contract::adapter_sink::Capability::Deliver,
        ]
        .into_iter()
        .collect(),
        policy,
    });
    manifest.performance = Some(rating);
    manifest.credentials = credentials;
    Ok(manifest)
}

/// Declare that the backend takes the host's in-flight window with each delivery.
pub fn enable_window(manifest: &mut AdapterManifest) -> Result<(), String> {
    manifest
        .sink
        .as_mut()
        .ok_or("Missing sink declaration")?
        .capabilities
        .insert(kyubi_adapter_contract::adapter_sink::Capability::Window);
    Ok(())
}

/// Declare that the backend describes its own target and takes the contract's name with each
/// delivery (the host's mapping-contract check, docs/designs/output-mapping.md).
pub fn enable_describe(manifest: &mut AdapterManifest) -> Result<(), String> {
    manifest
        .sink
        .as_mut()
        .ok_or("Missing sink declaration")?
        .capabilities
        .insert(kyubi_adapter_contract::adapter_sink::Capability::Describe);
    Ok(())
}

/// Declare that the backend writes from the signed contract's lines sent with each delivery.
pub fn enable_mapped(manifest: &mut AdapterManifest) -> Result<(), String> {
    manifest
        .sink
        .as_mut()
        .ok_or("Missing sink declaration")?
        .capabilities
        .insert(kyubi_adapter_contract::adapter_sink::Capability::Mapped);
    Ok(())
}

/// Declare that the backend reads back what arrived at its target ("What arrived").
pub fn enable_arrived(manifest: &mut AdapterManifest) -> Result<(), String> {
    manifest
        .sink
        .as_mut()
        .ok_or("Missing sink declaration")?
        .capabilities
        .insert(kyubi_adapter_contract::adapter_sink::Capability::Arrived);
    Ok(())
}

/// Declare that the backend renders, without sending, what a delivery would send ("Will send").
pub fn enable_preview(manifest: &mut AdapterManifest) -> Result<(), String> {
    manifest
        .sink
        .as_mut()
        .ok_or("Missing sink declaration")?
        .capabilities
        .insert(kyubi_adapter_contract::adapter_sink::Capability::Preview);
    Ok(())
}

/// Declare that the backend may answer `held` (an archive paused for a removal): the host says
/// at open whether it understands that answer, and an older host gets the plain failure.
pub fn enable_hold(manifest: &mut AdapterManifest) -> Result<(), String> {
    manifest
        .sink
        .as_mut()
        .ok_or("Missing sink declaration")?
        .capabilities
        .insert(kyubi_adapter_contract::adapter_sink::Capability::Hold);
    Ok(())
}
