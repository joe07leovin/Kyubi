//! Portable reviewed settings documents. No second configuration authority.
use kyubi_core::{Hash32, configuration::*};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Document envelope bound; independent of deployment data budgets.
pub const MAX_DOCUMENT_BYTES: usize = 64 * 1024;
const VERSION: u32 = 7;

/// Editable candidate for the existing repository, never an automatically active file.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Document {
    version: u32,
    /// Revision exported for review; cannot overwrite a newer desired policy.
    pub expected_revision: String,
    /// Complete typed candidate; omitted and unknown settings fail visibly.
    pub policy: ConfigurationPolicy,
}
impl Document {
    /// Export the exact current desired snapshot, preserving all numeric values.
    pub fn new(snapshot: &ConfigurationSnapshot) -> Self {
        Self {
            version: VERSION,
            expected_revision: snapshot.revision.to_string(),
            policy: snapshot.policy,
        }
    }
    /// Parse a bounded full document, rejecting unsupported versions and values.
    pub fn parse(bytes: &[u8]) -> Result<Self, ConfigurationError> {
        if bytes.len() > MAX_DOCUMENT_BYTES {
            return Err(ConfigurationError::Capacity);
        }
        let text = std::str::from_utf8(bytes).map_err(|_| ConfigurationError::Invalid)?;
        let mut value: toml::Value =
            toml::from_str(text).map_err(|_| ConfigurationError::Invalid)?;
        if let Some(version @ (1..=6)) = value.get("version").and_then(toml::Value::as_integer) {
            let policy = value.get("policy").ok_or(ConfigurationError::Invalid)?;
            let body = serde_json::to_vec(policy).map_err(|_| ConfigurationError::Invalid)?;
            let policy = crate::decode_legacy_policy(
                &body,
                u32::try_from(version).map_err(|_| ConfigurationError::Invalid)?,
            )?;
            let table = value.as_table_mut().ok_or(ConfigurationError::Invalid)?;
            table.insert(
                "policy".into(),
                toml::Value::try_from(policy).map_err(|_| ConfigurationError::Invalid)?,
            );
            table.insert("version".into(), toml::Value::Integer(i64::from(VERSION)));
        }
        let document: Self = value.try_into().map_err(|_| ConfigurationError::Invalid)?;
        document.expected()?;
        Ok(document)
    }
    /// Validate and return its optimistic concurrency token.
    pub fn expected(&self) -> Result<Hash32, ConfigurationError> {
        if self.version != VERSION {
            return Err(ConfigurationError::Invalid);
        }
        self.policy.validate()?;
        self.expected_revision
            .parse()
            .map_err(|_| ConfigurationError::Invalid)
    }
    /// Human-editable TOML; the versioned file is a candidate until explicitly imported.
    pub fn encode(&self) -> Result<String, ConfigurationError> {
        self.expected()?;
        let text = toml::to_string_pretty(self).map_err(|_| ConfigurationError::Invalid)?;
        let encoded = format!(
            "# Reviewed candidate: export -> edit -> review -> import. No automatic activation.\n# _ms: milliseconds; _bytes: bytes; remaining units are named or item counts.\n{text}"
        );
        if encoded.len() > MAX_DOCUMENT_BYTES {
            return Err(ConfigurationError::Capacity);
        }
        Ok(encoded)
    }
    /// Bind review to exact file bytes, including its expected revision.
    pub fn review_digest(bytes: &[u8]) -> Hash32 {
        let mut hash = Sha256::new();
        hash.update(b"kyubi/settings-document-review/v1\0");
        hash.update(bytes);
        Hash32::from_bytes(hash.finalize().into())
    }
}
