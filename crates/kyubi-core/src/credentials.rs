//! Transient credentials and provider port. No environment, filesystem or protocol I/O.
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, num::NonZeroUsize};
use zeroize::Zeroizing;

/// Fixed failures never contain a reference value, password or provider exception.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum CredentialError {
    /// Unsupported reference grammar/provider.
    #[error("unsupported credential reference; use a declared env:NAME reference")]
    Reference,
    /// Missing, empty or non-text provider value.
    #[error("credential unavailable; check the declared environment reference")]
    Unavailable,
    /// Captured byte allowance exceeded.
    #[error("credential exceeds its declared byte budget")]
    Budget,
    /// Invalid package requirements or mismatched supplied field set.
    #[error("credential declarations do not match the source settings")]
    Declaration,
}

/// Provider grammar is an immutable reference format, not deployment policy.
pub fn environment_name(reference: &str) -> Result<&str, CredentialError> {
    let name = reference
        .strip_prefix("env:")
        .ok_or(CredentialError::Reference)?;
    if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
        return Err(CredentialError::Reference);
    }
    Ok(name)
}

/// Explicit use declared by a package; no certificate/private-key semantics inferred.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CredentialPurpose {
    /// Adapter-owned password authentication.
    Password,
    /// Adapter-owned bearer/API token authentication.
    Token,
}

/// Manifest-v2 requirement, linked to one Reference setup field.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CredentialDeclaration {
    /// Existing setup field ID; duplicates and undeclared fields are refused.
    pub field: String,
    /// Human-reviewable use, never a network permission.
    pub purpose: CredentialPurpose,
    /// Required bound for the resolved UTF-8 value in bytes; no live default.
    pub value_max_bytes: NonZeroUsize,
}

/// Non-persistent value; Debug is redacted and owned allocation clears on drop.
/// Explicit exposure is only for native authentication or a bounded private encoder.
pub struct SecretValue(Zeroizing<String>);
impl SecretValue {
    /// Take ownership even on rejection so the supplied allocation is cleared.
    pub fn new(value: String, limit: NonZeroUsize) -> Result<Self, CredentialError> {
        let value = Zeroizing::new(value);
        if value.is_empty() {
            return Err(CredentialError::Unavailable);
        }
        if value.len() > limit.get() {
            return Err(CredentialError::Budget);
        }
        Ok(Self(value))
    }
    /// Borrow only at the authentication/wire boundary; never include in diagnostics.
    pub fn expose(&self) -> &str {
        &self.0
    }
}
impl std::fmt::Debug for SecretValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SecretValue([REDACTED])")
    }
}
/// Captured field/value snapshot; does not implement persistence serialization.
pub type CredentialValues = BTreeMap<String, SecretValue>;

/// Captured provider implementation is injected; no ambient lookup in core.
pub trait CredentialProvider: Send + Sync {
    /// Resolve one explicitly authorized reference under a required value-byte bound.
    fn resolve(&self, reference: &str, limit: NonZeroUsize)
    -> Result<SecretValue, CredentialError>;
}
