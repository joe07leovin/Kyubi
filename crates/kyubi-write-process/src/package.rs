//! Shared write manifest builder; packages supply identity and settings.
use kyubi_core::adapter::{AdapterManifest, PackageFile, ResourceKind};
use kyubi_core::{adapter_versions::Compatibility, connection_setup::SetupAdapter};

/// Build the installation manifest for exact artifact bytes. The write
/// declaration itself is returned by the digest-pinned artifact on Declare.
pub fn manifest(
    file: PackageFile,
    version: &str,
    setup: SetupAdapter,
    namespace: String,
    compatibility: Compatibility,
) -> Result<AdapterManifest, String> {
    let mut manifest = AdapterManifest::native(
        setup,
        file,
        version,
        kyubi_core::adapter_write::CONTRACT,
        ResourceKind::Write,
    )?;
    manifest.compatibility = compatibility;
    manifest.protocols = vec![namespace];
    Ok(manifest)
}
