//! Secrets by reference only. A setting names a secret (`env:NAME`); the value is resolved
//! through the injected [`CredentialProvider`] and held as a redacted, zeroized
//! [`SecretValue`]. An inline value is refused when the settings are read.
use crate::Error;
use kyubi_credentials::{CredentialProvider, SecretValue};
use serde::Deserialize;
use std::{num::NonZeroUsize, sync::Arc};

/// A validated `scheme:name` reference. It is an identity, not a value, so it may be shown.
#[derive(Clone, PartialEq, Eq, Deserialize)]
#[serde(transparent)]
pub struct SecretRef(
    #[serde(deserialize_with = "kyubi_credentials::deserialize_reference")] String,
);
impl SecretRef {
    /// Check the reference grammar; an inline secret (no `scheme:`) is refused.
    ///
    /// # Errors
    /// The text is not a `scheme:name` reference.
    pub fn parse(reference: &str) -> Result<Self, Error> {
        kyubi_credentials::reference_parts(reference)
            .map_err(|_| Error::Config("a secret must be a scheme:name reference"))?;
        Ok(Self(reference.to_owned()))
    }
    /// The reference identity.
    pub fn reference(&self) -> &str {
        &self.0
    }
}
impl std::fmt::Debug for SecretRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "SecretRef({})", self.0)
    }
}

/// The injected provider and the byte budget every resolved value must fit.
#[derive(Clone)]
pub struct Secrets {
    provider: Arc<dyn CredentialProvider>,
    limit: NonZeroUsize,
}
impl std::fmt::Debug for Secrets {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Secrets(limit {})", self.limit)
    }
}
impl Secrets {
    /// Capture the provider and the per-value byte budget (from settings).
    pub fn new(provider: Arc<dyn CredentialProvider>, limit: NonZeroUsize) -> Self {
        Self { provider, limit }
    }
    /// Check that the provider accepts the reference, without resolving it.
    ///
    /// # Errors
    /// The provider does not support the reference.
    pub fn validate(&self, reference: &SecretRef) -> Result<(), Error> {
        self.provider
            .validate(reference.reference())
            .map_err(|_| Error::Secret(reference.reference().to_owned()))
    }
    /// Resolve one reference under the byte budget.
    ///
    /// # Errors
    /// Unknown, empty or over-budget; the error names the reference only.
    pub fn resolve(&self, reference: &SecretRef) -> Result<SecretValue, Error> {
        self.provider
            .resolve(reference.reference(), self.limit)
            .map_err(|_| Error::Secret(reference.reference().to_owned()))
    }
}
