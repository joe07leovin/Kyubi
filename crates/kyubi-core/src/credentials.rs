//! Transient credentials and provider port. No environment, filesystem or protocol I/O.
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, num::NonZeroUsize};
use zeroize::Zeroizing;

/// Fixed failures never contain a reference value, password or provider exception.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CredentialError {
    /// A validated reference identity, never a resolved value or provider diagnostic.
    #[error("credential reference {reference}: {reason}")]
    Resolution {
        /// Validated reference identity; never an inline value.
        reference: String,
        /// Fixed provider failure category.
        reason: Box<CredentialError>,
    },
    /// Unsupported reference grammar/provider.
    #[error("unsupported credential reference; use a registered scheme:name reference")]
    Reference,
    /// Missing, empty or non-text provider value.
    #[error("credential unavailable; check the declared reference")]
    Unavailable,
    /// Captured byte allowance exceeded.
    #[error("credential exceeds its declared byte budget")]
    Budget,
    /// Invalid package requirements or mismatched supplied field set.
    #[error("credential declarations do not match the source settings")]
    Declaration,
}

/// Provider grammar is an immutable reference format, not deployment policy.
///
/// # Errors
/// The reference does not use the supported scheme-and-name grammar.
pub fn reference_parts(reference: &str) -> Result<(&str, &str), CredentialError> {
    let (scheme, name) = reference
        .split_once(':')
        .ok_or(CredentialError::Reference)?;
    if scheme.is_empty()
        || name.is_empty()
        || !scheme
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        || name.chars().any(|ch| ch.is_control() || ch.is_whitespace())
    {
        return Err(CredentialError::Reference);
    }
    Ok((scheme, name))
}

/// Explicit use declared by a package; no certificate/private-key semantics inferred.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CredentialPurpose {
    /// Adapter-owned login identity.
    Username,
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
#[derive(Clone, PartialEq, Eq)]
pub struct SecretValue(Zeroizing<String>);
impl SecretValue {
    /// Take ownership even on rejection so the supplied allocation is cleared.
    ///
    /// # Errors
    /// The value is empty or exceeds the captured byte budget.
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
    /// Validate a reference without resolving its value or performing network I/O.
    ///
    /// # Errors
    /// The reference grammar or provider-specific syntax is unsupported.
    fn validate(&self, reference: &str) -> Result<(), CredentialError> {
        reference_parts(reference).map(|_| ())
    }

    /// Resolve one explicitly authorized reference under a required value-byte bound.
    ///
    /// # Errors
    /// The reference is invalid, unavailable, empty, or exceeds the supplied byte budget.
    fn resolve(&self, reference: &str, limit: NonZeroUsize)
    -> Result<SecretValue, CredentialError>;
}

/// Configuration decoding admits reference syntax, never an inline value.
/// The injected provider then validates supported schemes before activation.
///
/// # Errors
/// The value is not a string or does not follow the credential-reference grammar.
pub fn deserialize_reference<'de, D: serde::Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    let reference = String::deserialize(d)?;
    reference_parts(&reference)
        .map_err(|_| serde::de::Error::custom("invalid credential reference"))?;
    Ok(reference)
}
