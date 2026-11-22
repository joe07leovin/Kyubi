//! The one composition of credential providers: `env:` references and the local secret store
//! (`kyubi:` references) that the set-up form writes. Consumers see only the resolver.
use std::{path::Path, sync::Arc};

use kyubi_credentials::CredentialProvider;
use kyubi_security::secret_store::{SecretStore, StoreError};

/// The secret store of this configuration's state folder.
///
/// # Errors
/// The store's folder or key cannot be created or read.
pub fn store(config: &Path) -> Result<SecretStore, StoreError> {
    SecretStore::open(
        &kyubi_collector::state::dir(config).join("secrets"),
        kyubi_collector::settings::bootstrap()
            .runtime
            .runtime_input_max_bytes,
    )
}

/// Every registered provider. The store is opened only when a `kyubi:` reference is resolved and
/// is never created here, so a command that only reads changes nothing; a missing store leaves
/// its references unresolvable (the package then reports the credential unavailable).
pub fn resolver(config: &Path) -> Arc<dyn CredentialProvider> {
    let mut resolver = kyubi_security::credentials::Resolver::environment();
    let provider = kyubi_security::secret_store::StoreProvider::new(
        kyubi_collector::state::dir(config).join("secrets"),
        kyubi_collector::settings::bootstrap()
            .runtime
            .runtime_input_max_bytes,
    );
    if resolver
        .register(kyubi_engine_api::SECRET_SCHEME, Arc::new(provider))
        .is_err()
    {
        tracing::warn!("the secret store could not be registered");
    }
    Arc::new(resolver)
}
