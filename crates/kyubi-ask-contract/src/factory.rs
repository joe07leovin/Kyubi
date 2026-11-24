//! The application's provider-construction port; reviewed declarations are data, not drivers.
use crate::{AskError, Drafter};
use kyubi_credentials::CredentialProvider;
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    num::NonZeroUsize,
    path::{Path, PathBuf},
};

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

/// Which slice of the model the caller sends: the whole site (the same every time, so it is
/// cached per site) or only what the sentence needs (smaller, for a small local model).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SliceScope {
    /// The site's whole slice, within the caller's limits.
    #[default]
    Site,
    /// The smallest slice the sentence needs.
    Sentence,
}

/// A captured, reviewed provider selection. The factory alone opens its provider files.
pub struct Selection<'a> {
    /// Reviewed provider declarations from the site's settings.
    pub reviewed: &'a BTreeMap<String, Reviewed>,
    /// The selected declaration.
    pub name: &'a str,
    /// Base for its reviewed file.
    pub base: &'a Path,
    /// Maximum provider-file bytes.
    pub file_bytes: NonZeroUsize,
    /// Credential resolver supplied by the composition root.
    pub credentials: &'a dyn CredentialProvider,
    /// Maximum serialized request bytes.
    pub request_bytes: usize,
    /// Maximum answer bytes.
    pub response_bytes: usize,
}

/// Constructs providers behind the neutral drafting port. Engines never load a driver.
pub trait Factory: Send + Sync {
    /// Construct the reviewed provider, or refuse without an implicit fallback.
    ///
    /// # Errors
    /// The provider is absent, not reviewed or cannot safely start.
    fn drafter(&self, selection: Selection<'_>) -> Result<(Box<dyn Drafter>, SliceScope), String>;
}

/// A composition with no drafting implementation. Non-AI features remain usable.
#[derive(Debug, Default)]
pub struct NoProvider;

impl Factory for NoProvider {
    fn drafter(&self, _: Selection<'_>) -> Result<(Box<dyn Drafter>, SliceScope), String> {
        Err(AskError::NoProvider.to_string())
    }
}
