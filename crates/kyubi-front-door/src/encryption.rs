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
        kyubi_security::Material::read(&tls.certificate, settings.limits.tls_material_bytes)?;
    let certificates =
        rustls_pemfile::certs(&mut material.bytes()).collect::<Result<Vec<_>, _>>()?;
    provider.validate(&tls.private_key_reference)?;
    let secret = provider.resolve(
        &tls.private_key_reference,
        settings.limits.tls_material_bytes,
    )?;
    let key =
        rustls_pemfile::private_key(&mut secret.expose().as_bytes())?.ok_or(StartError::Tls)?;
    let builder = rustls::ServerConfig::builder_with_provider(Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()?;
    let builder = if let Some(path) = &tls.client_ca {
        let material = kyubi_security::Material::read(path, settings.limits.tls_material_bytes)?;
        let mut roots = rustls::RootCertStore::empty();
        for certificate in rustls_pemfile::certs(&mut material.bytes()) {
            roots.add(certificate?)?;
        }
        let verifier = rustls::server::WebPkiClientVerifier::builder_with_provider(
            Arc::new(roots),
            Arc::new(rustls::crypto::ring::default_provider()),
        )
        .allow_unauthenticated()
        .build()?;
        builder.with_client_cert_verifier(verifier)
    } else {
        builder.with_no_client_auth()
    };
    let config = builder.with_single_cert(certificates, key)?;
    Ok(Some(TlsAcceptor::from(Arc::new(config))))
}
