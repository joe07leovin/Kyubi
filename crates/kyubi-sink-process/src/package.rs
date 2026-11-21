//! Shared artifact inventory generation; packages supply all identity and operating settings.
use kyubi_core::{
    adapter::{
        AdapterManifest, CREDENTIAL_PACKAGE_VERSION, PackageFile, ResourceKind, SourceRating,
    },
    adapter_sink::{CONTRACT, DeliveryPolicy},
    connection_setup::SetupAdapter,
    credentials::CredentialDeclaration,
};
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
    compatibility: kyubi_core::adapter_versions::Compatibility,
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
    manifest.sink = Some(kyubi_core::adapter_sink::Declaration {
        capabilities: [
            kyubi_core::adapter_sink::Capability::Validate,
            kyubi_core::adapter_sink::Capability::Deliver,
        ]
        .into_iter()
        .collect(),
        policy,
    });
    manifest.performance = Some(rating);
    manifest.credentials = credentials;
    Ok(manifest)
}

/// Declare support only when the backend implements the neutral sealed context record.
pub fn enable_context(manifest: &mut AdapterManifest) -> Result<(), String> {
    manifest
        .sink
        .as_mut()
        .ok_or("Missing sink declaration")?
        .capabilities
        .insert(kyubi_core::adapter_sink::Capability::Context);
    manifest
        .compatibility
        .speaks
        .push(kyubi_core::adapter_versions::VersionRule {
            label: kyubi_context_contract::context_rows::LABEL.into(),
            accepted: vec![kyubi_context_contract::context_rows::VERSION.into()],
            minimum: None,
            maximum: None,
        });
    Ok(())
}

/// Declare that the backend takes the host's in-flight window with each delivery.
pub fn enable_window(manifest: &mut AdapterManifest) -> Result<(), String> {
    manifest
        .sink
        .as_mut()
        .ok_or("Missing sink declaration")?
        .capabilities
        .insert(kyubi_core::adapter_sink::Capability::Window);
    Ok(())
}
