//! Bounded public material uses shared certificate infrastructure; keys are references.
use crate::settings::{Settings, StartError};
use kyubi_core::credentials::CredentialProvider;
use std::sync::Arc;
use tokio_rustls::{TlsAcceptor, rustls};
pub(crate) fn capture(
    settings: &Settings,
    provider: &dyn CredentialProvider,
) -> Result<Option<TlsAcceptor>, StartError> {
    let Some(tls) = &settings.tls else {
        return Ok(None);
    };
    let material =
        kyubi_security::Material::read(&tls.certificate, settings.limits.tls_material_bytes)
            .map_err(|_| StartError::Tls)?;
    let certificates = rustls_pemfile::certs(&mut material.bytes())
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| StartError::Tls)?;
    provider
        .validate(&tls.private_key_reference)
        .map_err(|_| StartError::Tls)?;
    let secret = provider
        .resolve(
            &tls.private_key_reference,
            settings.limits.tls_material_bytes,
        )
        .map_err(|_| StartError::Tls)?;
    let key = rustls_pemfile::private_key(&mut secret.expose().as_bytes())
        .map_err(|_| StartError::Tls)?
        .ok_or(StartError::Tls)?;
    let config = rustls::ServerConfig::builder_with_provider(Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .map_err(|_| StartError::Tls)?
    .with_no_client_auth()
    .with_single_cert(certificates, key)
    .map_err(|_| StartError::Tls)?;
    Ok(Some(TlsAcceptor::from(Arc::new(config))))
}
