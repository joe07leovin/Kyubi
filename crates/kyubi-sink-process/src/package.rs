//! Shared artifact inventory generation; packages supply all identity and operating settings.
use kyubi_core::{
    Hash32,
    adapter::{
        AdapterManifest, CREDENTIAL_PACKAGE_VERSION, EntryPoint, PackageFile, ResourceKind,
        SourceRating, package_path,
    },
    adapter_sink::{CONTRACT, DeliveryPolicy},
    connection_setup::SetupAdapter,
    credentials::CredentialDeclaration,
};
/// Build an installation manifest for exact artifact bytes and a package-owned declaration.
pub fn manifest(
    artifact: PackageFile,
    setup: SetupAdapter,
    policy: DeliveryPolicy,
    rating: SourceRating,
    credentials: Vec<CredentialDeclaration>,
    protocols: Vec<String>,
) -> Result<AdapterManifest, String> {
    let PackageFile {
        path: artifact,
        sha256,
        bytes,
    } = artifact;
    if !package_path(&artifact)
        || artifact.contains('/')
        || sha256.parse::<Hash32>().is_err()
        || sha256 != sha256.to_ascii_lowercase()
        || bytes == 0
    {
        return Err("Invalid artifact inventory".into());
    }
    Ok(AdapterManifest {
        outage_heartbeat_ms: None,
        format_version: CREDENTIAL_PACKAGE_VERSION,
        id: setup.id.clone(),
        version: env!("CARGO_PKG_VERSION").into(),
        publisher: "Kyubi local build; verify publisher independently".into(),
        contract: CONTRACT.into(),
        protocols,
        platforms: vec![format!(
            "{}-{}",
            std::env::consts::OS,
            std::env::consts::ARCH
        )],
        resources: ResourceKind::Sink,
        capabilities: vec![],
        sink: Some(kyubi_core::adapter_sink::Declaration {
            capabilities: [
                kyubi_core::adapter_sink::Capability::Validate,
                kyubi_core::adapter_sink::Capability::Deliver,
            ]
            .into_iter()
            .collect(),
            policy,
        }),
        performance: Some(rating),
        setup,
        channel_setup: None,
        credentials,
        entry: EntryPoint::Native {
            artifact: artifact.clone(),
            arguments: vec![],
        },
        files: vec![PackageFile {
            path: artifact,
            sha256,
            bytes,
        }],
    })
}
