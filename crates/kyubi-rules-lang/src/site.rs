//! Separate commissioning file; older collectors never read this contract.
use kyubi_core::rules::SiteId;
use serde::Deserialize;
use std::path::{Component, Path, PathBuf};
/// The site.toml proposal, read only by the later rules runtime.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Site {
    /// Site identity, identical on each box of this site.
    pub site: String,
    /// Independent rules WAL folder, outside raw log_dir.
    pub rules_log_dir: PathBuf,
    /// Independent definitions WAL folder, outside raw log_dir.
    pub definitions_log_dir: PathBuf,
    /// Independent rules pack folder, never passed to the context loader.
    pub rules_pack_dir: PathBuf,
}
/// Commissioning refusal, retaining TOML and identity causes.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Invalid TOML.
    #[error(transparent)]
    Toml(#[from] toml::de::Error),
    /// Invalid site id.
    #[error(transparent)]
    Id(#[from] kyubi_core::ValueError),
    /// Unsafe folder ownership.
    #[error("site.toml folders must be distinct normal paths outside raw log_dir")]
    Folders,
    /// Oversized commissioning file.
    #[error("site.toml exceeds document byte budget")]
    Budget,
}
impl Site {
    /// Parse separately from channels.toml and validate lexical folder ownership.
    /// Existing folders must additionally be canonicalized by the runtime before opening,
    /// so symlinks cannot move an owned WAL into another log's directory.
    /// # Errors
    /// Refuses malformed/overlong ids, unknown keys, parent traversal and overlapping folders.
    pub fn parse(text: &str, base: &Path, raw: &Path, max_bytes: usize) -> Result<Self, Error> {
        if text.len() > max_bytes {
            return Err(Error::Budget);
        }
        let site: Self = toml::from_str(text)?;
        SiteId::new(site.site.clone())?;
        let paths = [
            raw,
            &site.rules_log_dir,
            &site.definitions_log_dir,
            &site.rules_pack_dir,
        ];
        let mut resolved = Vec::new();
        for path in paths {
            if path.as_os_str().is_empty()
                || path
                    .components()
                    .any(|c| matches!(c, Component::ParentDir | Component::CurDir))
            {
                return Err(Error::Folders);
            }
            let full = if path.is_absolute() {
                path.to_owned()
            } else {
                base.join(path)
            };
            if resolved
                .iter()
                .any(|p: &PathBuf| p.starts_with(&full) || full.starts_with(p))
            {
                return Err(Error::Folders);
            }
            resolved.push(full);
        }
        Ok(site)
    }
}
