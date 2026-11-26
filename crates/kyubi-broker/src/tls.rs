//! The listener's TLS: the certificate chain from a file, the private key from a credential
//! reference, safe default protocol versions.

use std::sync::Arc;

use tokio_rustls::{TlsAcceptor, rustls};

/// The acceptor for `[tls]`.
///
/// # Errors
/// A certificate or key that cannot be read or used.
pub fn acceptor(
    tls: &crate::settings::Tls,
    resolve: &dyn Fn(&str) -> Result<String, String>,
    max_bytes: usize,
) -> Result<TlsAcceptor, String> {
    let limit = max_bytes.max(64 * 1024);
    let chain = std::fs::read(&tls.certificate)
        .map_err(|e| format!("the certificate {}: {e}", tls.certificate.display()))?;
    if chain.len() > limit {
        return Err("the certificate file is larger than allowed".into());
    }
    use rustls::pki_types::{CertificateDer, PrivateKeyDer, pem::PemObject};
    let certificates = CertificateDer::pem_slice_iter(&chain)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("the certificate: {e}"))?;
    let key = resolve(&tls.private_key)?;
    let key = PrivateKeyDer::from_pem_slice(key.as_bytes()).map_err(|e| match e {
        rustls::pki_types::pem::Error::NoItemsFound => {
            "the private key reference holds no key".to_owned()
        }
        e => format!("the private key: {e}"),
    })?;
    let config = rustls::ServerConfig::builder_with_provider(Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .map_err(|e| e.to_string())?
    .with_no_client_auth()
    .with_single_cert(certificates, key)
    .map_err(|e| e.to_string())?;
    Ok(TlsAcceptor::from(Arc::new(config)))
}
