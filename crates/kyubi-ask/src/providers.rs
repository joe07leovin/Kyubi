//! A site's reviewed Ask providers: each provider file is pinned by its digest and its declared
//! network, then becomes a drafter. Shared by every feature that asks (rules, schemas).

use anyhow::{Context as _, Result, anyhow, ensure};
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
    credentials: &dyn kyubi_core::credentials::CredentialProvider,
    request_bytes: usize,
    response_bytes: usize,
) -> Result<(Box<dyn crate::Drafter>, crate::http::SliceScope)> {
    let reviewed = reviewed
        .get(name)
        .context("The selected Ask provider has no reviewed package")?;
    let bytes = kyubi_fs::read_bounded(&base.join(&reviewed.file), limit)?;
    let actual = kyubi_core::Hash32::from_bytes(Sha256::digest(&bytes).into()).to_string();
    ensure!(
        actual == reviewed.sha256,
        "The Ask provider package differs from its reviewed digest"
    );
    let profile: Profile = toml::from_str(std::str::from_utf8(&bytes)?)
        .map_err(|_| anyhow!("Invalid Ask provider package"))?;
    Ok(match profile {
        Profile::Http(profile) => {
            let expected = match profile {
                crate::http::Profile::Messages { .. } => Network::ExternalHttps,
                crate::http::Profile::Chat { .. } => Network::Loopback,
            };
            ensure!(
                expected == reviewed.network,
                "The Ask provider network declaration does not match its package"
            );
            let scope = profile.slice();
            let drafter = crate::http::HttpDrafter::new(
                name,
                profile,
                credentials,
                request_bytes,
                response_bytes,
            )?;
            (Box::new(drafter), scope)
        }
        Profile::Process(package) => {
            ensure!(
                package.network == reviewed.network,
                "The Ask provider network declaration does not match its package"
            );
            let executable = std::path::absolute(base.join(package.executable))?;
            let bytes = kyubi_fs::read_bounded(&executable, package.executable_bytes)?;
            ensure!(
                kyubi_core::Hash32::from_bytes(Sha256::digest(&bytes).into()).to_string()
                    == package.executable_sha256,
                "The Ask provider executable differs from its reviewed digest"
            );
            let drafter = crate::package::PackageDrafter {
                name: name.to_owned(),
                spec: kyubi_process::ProcessSpec {
                    executable,
                    arguments: Vec::new(),
                    environment: BTreeMap::new(),
                },
                admission: kyubi_process::Admission::new(package.capacity)?,
                request_bytes,
                response_bytes,
            };
            (Box::new(drafter), package.slice)
        }
    })
}
