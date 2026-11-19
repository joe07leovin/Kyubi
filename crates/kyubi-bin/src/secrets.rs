//! The one composition of credential providers: `env:` references and the local secret store
//! (`kyubi:` references) that the set-up form writes. Consumers see only the resolver.
use std::{path::Path, sync::Arc};

use kyubi_core::credentials::CredentialProvider;
use kyubi_security::secret_store::{SecretStore, StoreError};

/// The secret store of this configuration's state folder.
///
/// # Errors
/// The store's folder or key cannot be created or read.
pub(crate) fn store(config: &Path) -> Result<SecretStore, StoreError> {
    SecretStore::open(
        &crate::state::dir(config).join("secrets"),
        crate::settings::bootstrap().runtime.runtime_input_max_bytes,
    )
}

/// Every registered provider; a store that cannot open leaves its references unresolvable
/// (the package then reports the credential unavailable), never a fallback.
pub(crate) fn resolver(config: &Path) -> Arc<dyn CredentialProvider> {
    let mut resolver = kyubi_security::credentials::Resolver::environment();
    match store(config) {
        Ok(store) => {
            if resolver
                .register(kyubi_engine_api::SECRET_SCHEME, Arc::new(store))
                .is_err()
            {
                tracing::warn!("the secret store could not be registered");
            }
        }
        Err(e) => tracing::warn!("{e}"),
    }
    Arc::new(resolver)
}
