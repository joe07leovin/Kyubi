//! Initial explicit environment provider and bounded snapshot capture; no provider fallback.
use kyubi_adapter_contract::connection_setup::SetupDraft;
use kyubi_credentials::*;
use std::num::NonZeroUsize;

/// Resolve only an explicitly declared environment reference in the parent process.
struct EnvironmentCredentials;
impl CredentialProvider for EnvironmentCredentials {
    fn validate(&self, reference: &str) -> Result<(), CredentialError> {
        let (_, name) = reference_parts(reference)?;
        if !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
            return Err(CredentialError::Reference);
        }
        Ok(())
    }

    fn resolve(
        &self,
        reference: &str,
        limit: NonZeroUsize,
    ) -> Result<SecretValue, CredentialError> {
        let (_, name) = reference_parts(reference)?;
        self.validate(reference)?;
        let value = std::env::var(name).map_err(|_| CredentialError::Unavailable)?;
        SecretValue::new(value, limit)
    }
}

/// Scheme dispatch belongs here; consumers only see CredentialProvider.
/// Providers receive the validated reference, and cannot supply diagnostic strings.
#[derive(Default)]
pub struct Resolver {
    providers: std::collections::BTreeMap<String, std::sync::Arc<dyn CredentialProvider>>,
}
impl Resolver {
    /// Composition chooses the initially supported provider; no fallback is installed.
    pub fn environment() -> Self {
        Self {
            providers: [(
                "env".into(),
                std::sync::Arc::new(EnvironmentCredentials)
                    as std::sync::Arc<dyn CredentialProvider>,
            )]
            .into(),
        }
    }
    /// Duplicate registrations are errors; deployment cannot silently replace a provider.
    pub fn register(
        &mut self,
        scheme: &str,
        provider: std::sync::Arc<dyn CredentialProvider>,
    ) -> Result<(), CredentialError> {
        reference_parts(&format!("{scheme}:name"))?;
        if self.providers.contains_key(scheme) {
            return Err(CredentialError::Declaration);
        }
        self.providers.insert(scheme.into(), provider);
        Ok(())
    }
    fn provider(&self, reference: &str) -> Result<&dyn CredentialProvider, CredentialError> {
        let (scheme, _) = reference_parts(reference)?;
        self.providers
            .get(scheme)
            .map(std::sync::Arc::as_ref)
            .ok_or(CredentialError::Reference)
    }
    fn context(reference: &str, reason: CredentialError) -> CredentialError {
        let mut remaining = reason;
        let reason = loop {
            match remaining {
                CredentialError::Resolution { reason, .. } => remaining = *reason,
                category => break category,
            }
        };
        if reference_parts(reference).is_ok() {
            CredentialError::Resolution {
                reference: reference.into(),
                reason: Box::new(reason),
            }
        } else {
            CredentialError::Reference
        }
    }
}
impl CredentialProvider for Resolver {
    fn validate(&self, reference: &str) -> Result<(), CredentialError> {
        self.provider(reference)
            .and_then(|p| p.validate(reference))
            .map_err(|e| Self::context(reference, e))
    }
    fn resolve(
        &self,
        reference: &str,
        limit: NonZeroUsize,
    ) -> Result<SecretValue, CredentialError> {
        self.validate(reference)?;
        self.provider(reference)?
            .resolve(reference, limit)
            .and_then(|value| {
                if value.expose().len() > limit.get() {
                    Err(CredentialError::Budget)
                } else {
                    Ok(value)
                }
            })
            .map_err(|e| Self::context(reference, e))
    }
}

/// Capture once per operation/startup. Bound aggregate raw bytes before wire encoding;
/// the existing encoder independently enforces the exact escaped frame budget.
pub fn capture(
    declarations: &[CredentialDeclaration],
    settings: &SetupDraft,
    provider: &dyn CredentialProvider,
    budget: NonZeroUsize,
) -> Result<CredentialValues, CredentialError> {
    let mut values = CredentialValues::new();
    let mut remaining = budget.get();
    let mut fields = std::collections::BTreeSet::new();
    for declaration in declarations {
        if declaration.value_max_bytes > budget || !fields.insert(&declaration.field) {
            return Err(CredentialError::Declaration);
        }
        let Some(reference) = settings.values.get(&declaration.field) else {
            continue;
        };
        if reference.is_empty() {
            continue;
        } // Required fields were validated by the package schema.
        let value = provider.resolve(reference, declaration.value_max_bytes)?;
        remaining = remaining
            .checked_sub(value.expose().len())
            .ok_or(CredentialError::Budget)?;
        values.insert(declaration.field.clone(), value);
    }
    Ok(values)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    struct FixtureProvider(AtomicUsize);
    impl CredentialProvider for FixtureProvider {
        fn resolve(
            &self,
            reference: &str,
            limit: NonZeroUsize,
        ) -> Result<SecretValue, CredentialError> {
            reference_parts(reference)?;
            self.0.fetch_add(1, Ordering::SeqCst);
            SecretValue::new("canary-private-value".into(), limit)
        }
    }
    #[test]
    fn credential_snapshot_is_bounded_redacted_and_has_no_provider_fallback() {
        let nz = |n| NonZeroUsize::new(n).unwrap();
        let provider = FixtureProvider(AtomicUsize::new(0));
        let declaration = CredentialDeclaration {
            field: "token".into(),
            purpose: CredentialPurpose::Token,
            value_max_bytes: nz(64),
        };
        let draft = SetupDraft {
            adapter: "fixture".into(),
            values: std::collections::BTreeMap::from([(
                "token".into(),
                "env:FIXTURE_TOKEN".into(),
            )]),
        };
        let values = capture(
            std::slice::from_ref(&declaration),
            &draft,
            &provider,
            nz(128),
        )
        .unwrap();
        assert_eq!(provider.0.load(Ordering::SeqCst), 1);
        assert!(!format!("{values:?}").contains("canary-private-value"));
        assert_eq!(values["token"].expose(), "canary-private-value");
        assert!(
            capture(
                &[declaration.clone(), declaration.clone()],
                &draft,
                &provider,
                nz(128)
            )
            .is_err()
        );
        let small = CredentialDeclaration {
            value_max_bytes: nz(4),
            ..declaration
        };
        assert!(matches!(
            capture(&[small], &draft, &provider, nz(128)),
            Err(CredentialError::Budget)
        ));
        for reference in ["file:/private", "env:", "env:A B", "env:A=B"] {
            assert!(Resolver::environment().validate(reference).is_err());
        }
        assert!(matches!(
            EnvironmentCredentials
                .resolve("env:KYUBI_R4_DELIBERATELY_ABSENT_TEST_REFERENCE", nz(64)),
            Err(CredentialError::Unavailable)
        ));
        assert!(SecretValue::new(String::new(), nz(64)).is_err());
    }
}

#[cfg(test)]
mod resolver_tests {
    use super::*;
    use std::sync::Arc;
    #[test]
    fn registration_validation_and_failure_diagnostics_are_reference_only() {
        struct Fixture;
        impl CredentialProvider for Fixture {
            fn resolve(
                &self,
                _: &str,
                limit: NonZeroUsize,
            ) -> Result<SecretValue, CredentialError> {
                SecretValue::new("canary-do-not-log-this-value".into(), limit)
            }
        }
        let mut resolver = Resolver::environment();
        resolver
            .register("test", Arc::new(Fixture))
            .expect("unique fixture");
        let limit = NonZeroUsize::new(128).expect("fixture bound");
        assert_eq!(
            resolver
                .resolve("test:username", limit)
                .expect("registered provider")
                .expose(),
            "canary-do-not-log-this-value"
        );
        assert!(resolver.register("test", Arc::new(Fixture)).is_err());
        for value in [
            "plain-private-value",
            "test:",
            "env:",
            "env:INVALID NAME",
            "unknown:NAME",
        ] {
            assert!(resolver.validate(value).is_err());
        }
        for reference in ["unknown:NAME", "env:KYUBI_TASK_006_MISSING_CREDENTIAL"] {
            let error = resolver
                .resolve(reference, limit)
                .expect_err("unavailable")
                .to_string();
            assert!(error.contains(reference));
            assert!(!error.contains("canary-do-not-log-this-value"));
        }
    }
}
