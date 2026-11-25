//! Shared test-only provider: registration changes, consumer code does not.
#![allow(clippy::expect_used)]
use kyubi_credentials::{CredentialError, CredentialProvider, SecretValue};
use std::{num::NonZeroUsize, sync::Arc};
/// Value returned by the fixture for leak checks.
pub const CANARY: &str = "fixture-private-credential-value-006-0123456789";
/// Provider registered for the test scheme.
pub struct Fixture;
impl CredentialProvider for Fixture {
    fn resolve(
        &self,
        reference: &str,
        limit: NonZeroUsize,
    ) -> Result<SecretValue, CredentialError> {
        self.validate(reference)?;
        SecretValue::new(CANARY.into(), limit)
    }
}
/// Build the resolver used by credential integration tests.
pub fn provider() -> kyubi_security::credentials::Resolver {
    let mut resolver = kyubi_security::credentials::Resolver::environment();
    resolver
        .register("test", Arc::new(Fixture))
        .expect("unique fixture scheme");
    resolver
}
