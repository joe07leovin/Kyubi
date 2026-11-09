//! Initial explicit environment provider and bounded snapshot capture; no provider fallback.
use kyubi_core::{connection_setup::SetupDraft, credentials::*};
use std::num::NonZeroUsize;

/// Resolve only an explicitly declared environment reference in the parent process.
pub struct EnvironmentCredentials;
impl CredentialProvider for EnvironmentCredentials {
    fn resolve(
        &self,
        reference: &str,
        limit: NonZeroUsize,
    ) -> Result<SecretValue, CredentialError> {
        let name = environment_name(reference)?;
        let value = std::env::var(name).map_err(|_| CredentialError::Unavailable)?;
        SecretValue::new(value, limit)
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
            environment_name(reference)?;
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
            assert!(environment_name(reference).is_err());
        }
        assert!(matches!(
            EnvironmentCredentials
                .resolve("env:KYUBI_R4_DELIBERATELY_ABSENT_TEST_REFERENCE", nz(64)),
            Err(CredentialError::Unavailable)
        ));
        assert!(SecretValue::new(String::new(), nz(64)).is_err());
    }
}
