//! What a native source package does around its protocol: its manifest, built on the shared
//! inventory builder, and the check at start that the running package is the one reviewed.
use kyubi_adapter_contract::adapter::{
    AdapterManifest, EntryPoint, MANIFEST_FILE, PackageFile, ReadCapability, SourceRating,
};
use kyubi_adapter_contract::adapter_source::{
    COLLECTOR_ID_ENV, DATA_DIRECTORY_ENV, MANIFEST_BYTES_ENV, SOURCE_ID_ENV,
};
use kyubi_adapter_contract::adapter_versions::Compatibility;
use kyubi_adapter_contract::connection_setup::SetupAdapter;
use std::num::NonZeroUsize;
use std::path::PathBuf;

/// What a native source package declares about itself.
pub struct NativeSource {
    /// The package's version (its crate's).
    pub version: &'static str,
    /// The source contract it speaks (`source-v3`, `source-v4`).
    pub contract: &'static str,
    /// The protocol it speaks.
    pub protocol: &'static str,
    /// The engine and host versions it works with.
    pub compatibility: Compatibility,
    /// Its reference rating.
    pub performance: Option<SourceRating>,
    /// Its connection setup declaration.
    pub setup: SetupAdapter,
    /// Its per-channel setup declaration.
    pub channel_setup: SetupAdapter,
    /// What it can do.
    pub capabilities: Vec<ReadCapability>,
    /// The arguments the host starts it with.
    pub arguments: Vec<String>,
}

/// Who published a package built here: a claim to verify, never trusted by itself.
pub const PUBLISHER: &str = "Kyubi local build; publisher claim requires independent verification";

/// The manifest of `source` for the exact built artifact, without I/O.
///
/// # Errors
/// The artifact's name, digest or length is not a valid inventory.
pub fn manifest(
    source: NativeSource,
    artifact: String,
    sha256: String,
    bytes: u64,
) -> Result<AdapterManifest, String> {
    let mut manifest = AdapterManifest::native(
        source.setup,
        PackageFile {
            path: artifact.clone(),
            sha256,
            bytes,
        },
        source.version,
        source.contract,
        kyubi_adapter_contract::adapter::ResourceKind::Signals,
    )
    .map_err(|_| "Invalid artifact inventory".to_owned())?;
    manifest.compatibility = source.compatibility;
    manifest.publisher = PUBLISHER.into();
    manifest.protocols = vec![source.protocol.into()];
    manifest.capabilities = source.capabilities;
    manifest.performance = source.performance;
    manifest.channel_setup = Some(source.channel_setup);
    manifest.entry = EntryPoint::Native {
        artifact,
        arguments: source.arguments,
    };
    Ok(manifest)
}

/// Where a started package works: its source and its data folder, from the host's invocation.
pub struct Invocation {
    /// The source it reads.
    pub source: String,
    /// Its own data folder (absolute).
    pub directory: PathBuf,
}

/// The host's invocation, once the package beside this executable is the one reviewed: its
/// pinned manifest, read through `read` within the host's budget, equals the manifest
/// `expected` gives for the same inventory.
///
/// # Errors
/// The invocation is incomplete or invalid, or the pinned manifest is missing, too large, or
/// not the reviewed one.
pub fn reviewed<E>(
    expected: impl Fn(String, String, u64) -> Result<AdapterManifest, String>,
    read: impl Fn(&std::path::Path, NonZeroUsize) -> Result<Vec<u8>, E>,
) -> Result<Invocation, String> {
    let value = |key| std::env::var(key).map_err(|_| "Missing package invocation scope".to_owned());
    let directory = PathBuf::from(value(DATA_DIRECTORY_ENV)?);
    let source = value(SOURCE_ID_ENV)?;
    kyubi_core::DeviceId::new(&source).map_err(|_| "Invalid source identity")?;
    kyubi_core::EdgeId::new(value(COLLECTOR_ID_ENV)?).map_err(|_| "Invalid collector identity")?;
    if !directory.is_absolute() {
        return Err("Package data path must be absolute".into());
    }
    let budget: NonZeroUsize = value(MANIFEST_BYTES_ENV)?
        .parse()
        .map_err(|_| "Invalid manifest budget")?;
    let path = std::env::current_exe()
        .map_err(|_| "Cannot locate artifact")?
        .parent()
        .ok_or("Missing package directory")?
        .join(MANIFEST_FILE);
    let bytes = read(&path, budget).map_err(|_| "Missing bounded regular manifest")?;
    let pinned: AdapterManifest =
        toml::from_str(std::str::from_utf8(&bytes).map_err(|_| "Invalid manifest encoding")?)
            .map_err(|_| "Invalid manifest")?;
    let inventory = pinned.files.first().ok_or("Missing artifact")?;
    let expected = expected(
        inventory.path.clone(),
        inventory.sha256.clone(),
        inventory.bytes,
    )?;
    if serde_json::to_value(&pinned).ok() != serde_json::to_value(expected).ok() {
        return Err("Running package does not match reviewed declarations".into());
    }
    Ok(Invocation { source, directory })
}
