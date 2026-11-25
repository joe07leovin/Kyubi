//! Exact-byte text reads; no package, protocol or environment policy lives here.
use sha2::Digest;
use std::{io, num::NonZeroUsize, path::PathBuf};
/// A caller-admitted regular file, with the exact digest and byte budget reviewed.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PinnedText {
    /// Absolute caller-admitted path.
    pub path: PathBuf,
    /// Exact lowercase SHA-256, not publisher authentication.
    pub sha256: String,
    /// Exact nonzero length; also bounds the read.
    pub bytes: NonZeroUsize,
}
impl PinnedText {
    /// Versioned environment envelope for reviewed text files.
    pub(super) const ENV: &str = "KYUBI_PACKAGE_DATA_V1";

    /// Refuse links, changed bytes or unsupported text, without a fallback.
    pub fn read(&self) -> io::Result<String> {
        let meta = std::fs::symlink_metadata(&self.path)?;
        if !self.path.is_absolute() || !meta.is_file() || meta.file_type().is_symlink() {
            return Err(io::Error::other(
                "Pinned text must be an absolute regular file",
            ));
        }
        let bytes = crate::read_bounded(&self.path, self.bytes)?;
        let digest = sha2::Sha256::digest(&bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        if bytes.len() != self.bytes.get() || digest != self.sha256 {
            return Err(io::Error::other("Pinned text changed since review"));
        }
        String::from_utf8(bytes).map_err(|_| io::Error::other("Pinned text must be UTF-8"))
    }
}
