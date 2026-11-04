//! Export provenance shared by spreadsheet and CSV adapters (ADR 0009).

/// The stored mapping head when an export was captured. This is optimistic
/// concurrency metadata, not an authorization or a tamper-proof signature.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportMetadata {
    /// SHA-256 of the stored mapping bytes, or `none` for an empty store.
    pub base_digest: String,
    /// UTC capture time, as exported (not the workbook's modification time).
    pub captured_at: String,
}

impl ExportMetadata {
    /// Validates provenance. Malformed metadata must not become an unprotected import.
    pub fn validate(&self) -> Result<(), MetadataError> {
        let digest = &self.base_digest;
        if !(digest == "none"
            || (digest.len() == 64 && digest.bytes().all(|b| b.is_ascii_hexdigit())))
            || self.captured_at.trim().is_empty()
        {
            return Err(MetadataError);
        }
        Ok(())
    }
}

/// Export metadata is present but incomplete or malformed.
#[derive(Debug, thiserror::Error)]
#[error(
    "invalid export provenance: expected a base digest (SHA-256 or none) and captured-at time; re-export"
)]
pub struct MetadataError;
