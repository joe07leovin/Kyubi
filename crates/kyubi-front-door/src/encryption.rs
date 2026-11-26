//! Bounded public material uses shared certificate infrastructure; keys are references.
use crate::settings::{Settings, StartError};
use kyubi_credentials::CredentialProvider;
use std::sync::Arc;
use tokio_rustls::rustls::pki_types::{CertificateDer, PrivateKeyDer, pem::PemObject};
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
    let certificates = CertificateDer::pem_slice_iter(material.bytes())
        .collect::<Result<Vec<_>, _>>()
        .map_err(pem)?;
    provider.validate(&tls.private_key_reference)?;
    let secret = provider.resolve(
        &tls.private_key_reference,
        settings.limits.tls_material_bytes,
    )?;
    let key = PrivateKeyDer::from_pem_slice(secret.expose().as_bytes()).map_err(|e| match e {
        rustls::pki_types::pem::Error::NoItemsFound => StartError::Tls,
        e => pem(e),
    })?;
    let builder = rustls::ServerConfig::builder_with_provider(Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()?;
    let builder = if let Some(path) = &tls.client_ca {
        let material = kyubi_security::Material::read(path, settings.limits.tls_material_bytes)?;
        let mut roots = rustls::RootCertStore::empty();
        for certificate in CertificateDer::pem_slice_iter(material.bytes()) {
            roots.add(certificate.map_err(pem)?)?;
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

/// PEM that cannot be read: said as before (rustls-pemfile reported it as an I/O error).
fn pem(error: rustls::pki_types::pem::Error) -> StartError {
    StartError::ClientPem(std::io::Error::other(error))
}
