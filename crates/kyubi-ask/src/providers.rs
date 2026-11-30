//! A site's reviewed Ask providers: each provider file is pinned by its digest and its declared
//! network, then becomes a drafter. Shared by every feature that asks (rules, schemas).

/// Why a provider was not loaded.
#[derive(Debug, thiserror::Error)]
pub enum ProviderError {
    /// The settings name a provider with no reviewed package.
    #[error("The selected Ask provider has no reviewed package")]
    NotReviewed,
    /// A file could not be read.
    #[error("Cannot read the Ask provider package: {0}")]
    Read(#[from] std::io::Error),
    /// The file is not what was reviewed.
    #[error("The Ask provider package differs from its reviewed digest")]
    Digest,
    /// The file is not a provider package.
    #[error("Invalid Ask provider package")]
    Invalid,
    /// The file's network is not the one reviewed.
    #[error("The Ask provider network declaration does not match its package")]
    Network,
    /// The program is not what was reviewed.
    #[error("The Ask provider executable differs from its reviewed digest")]
    Executable,
    /// The drafter could not be made.
    #[error("The Ask provider cannot start: {0}")]
    Start(String),
}

type Result<T> = std::result::Result<T, ProviderError>;

fn ensure(holds: bool, error: ProviderError) -> Result<()> {
    if holds { Ok(()) } else { Err(error) }
}
use serde::Deserialize;
use sha2::{Digest as _, Sha256};
use std::collections::BTreeMap;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};

/// A provider the site reviewed: its file, the file's digest, and the network it may use.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reviewed {
    /// The provider file, beside the site settings.
    pub file: PathBuf,
    /// Its reviewed digest.
    pub sha256: String,
    /// The network it declares.
    pub network: Network,
}
#[derive(Deserialize)]
#[serde(untagged)]
enum Profile {
    Http(crate::http::Profile),
    Process(Process),
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Process {
    /// Which slice the program gets.
    #[serde(default)]
    slice: crate::http::SliceScope,
    executable: PathBuf,
    executable_sha256: String,
    executable_bytes: NonZeroUsize,
    capacity: NonZeroUsize,
    network: Network,
}
#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
/// The network a provider may use.
pub enum Network {
    /// None.
    None,
    /// This computer only.
    Loopback,
    /// HTTPS to the outside.
    ExternalHttps,
}

/// The drafter of the reviewed provider `name`, its file read from `base` (at most `limit` bytes).
///
/// # Errors
/// No such provider, a digest or network that differs from the review, or an invalid file.
pub fn drafter(
    reviewed: &BTreeMap<String, Reviewed>,
    name: &str,
    base: &Path,
    limit: NonZeroUsize,
    credentials: &dyn kyubi_credentials::CredentialProvider,
    request_bytes: usize,
    response_bytes: usize,
) -> Result<(Box<dyn crate::Drafter>, crate::http::SliceScope)> {
    let reviewed = reviewed.get(name).ok_or(ProviderError::NotReviewed)?;
    let bytes = kyubi_fs::read_bounded(&base.join(&reviewed.file), limit)?;
    let actual = kyubi_core::Hash32::from_bytes(Sha256::digest(&bytes).into()).to_string();
    ensure(actual == reviewed.sha256, ProviderError::Digest)?;
    let profile: Profile = std::str::from_utf8(&bytes)
        .ok()
        .and_then(|text| toml::from_str(text).ok())
        .ok_or(ProviderError::Invalid)?;
    Ok(match profile {
        Profile::Http(profile) => {
            let expected = match profile {
                crate::http::Profile::Messages { .. } => Network::ExternalHttps,
                crate::http::Profile::Chat { .. } => Network::Loopback,
            };
            ensure(expected == reviewed.network, ProviderError::Network)?;
            let scope = profile.slice();
            let drafter = crate::http::HttpDrafter::new(
                name,
                profile,
                credentials,
                request_bytes,
                response_bytes,
            )
            .map_err(|e| ProviderError::Start(e.to_string()))?;
            (Box::new(drafter), scope)
        }
        Profile::Process(package) => {
            ensure(package.network == reviewed.network, ProviderError::Network)?;
            let executable = std::path::absolute(base.join(package.executable))?;
            let bytes = kyubi_fs::read_bounded(&executable, package.executable_bytes)?;
            ensure(
                kyubi_core::Hash32::from_bytes(Sha256::digest(&bytes).into()).to_string()
                    == package.executable_sha256,
                ProviderError::Executable,
            )?;
            let drafter = crate::package::PackageDrafter {
                name: name.to_owned(),
                spec: kyubi_process::ProcessSpec {
                    // Each draft starts the program again: its bytes are checked again then.
                    checked: vec![kyubi_fs::PinnedFile::resolved(
                        &executable,
                        package.executable_sha256.clone(),
                        package.executable_bytes,
                        // Read at a time: the configured budget for a provider's files.
                        limit,
                    )?],
                    executable,
                    arguments: Vec::new(),
                    environment: BTreeMap::new(),
                },
                admission: kyubi_process::Admission::new(package.capacity)
                    .map_err(|e| ProviderError::Start(e.to_string()))?,
                request_bytes,
                response_bytes,
            };
            (Box::new(drafter), package.slice)
        }
    })
}
