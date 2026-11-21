//! Separate commissioning file; older collectors never read this contract.
use kyubi_rules_contract::rules::SiteId;
use serde::Deserialize;
use std::path::{Component, Path, PathBuf};
/// The site.toml proposal, read only by the later rules runtime.
#[derive(Debug, Clone)]
pub struct Site {
    /// Site identity, identical on each box of this site.
    pub site: SiteId,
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
    /// A rules value its owner refuses.
    #[error("{0}")]
    Rules(#[from] kyubi_rules_contract::rules::RulesError),
    /// Unsafe folder ownership.
    #[error("site.toml folder {0:?} must be a distinct normal path outside raw log_dir")]
    Folders(PathBuf),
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
        let proposal: Proposal = toml::from_str(text)?;
        let site = Self {
            site: SiteId::new(proposal.site)?,
            rules_log_dir: proposal.rules_log_dir,
            definitions_log_dir: proposal.definitions_log_dir,
            rules_pack_dir: proposal.rules_pack_dir,
        };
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
                return Err(Error::Folders(path.to_owned()));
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
                return Err(Error::Folders(path.to_owned()));
            }
            resolved.push(full);
        }
        Ok(site)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Proposal {
    #[serde(default, rename = "ask")]
    _ask: Option<serde::de::IgnoredAny>,
    site: String,
    rules_log_dir: PathBuf,
    definitions_log_dir: PathBuf,
    rules_pack_dir: PathBuf,
}
