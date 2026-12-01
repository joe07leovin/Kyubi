//! The rustls configuration every HTTP client is built with.
//!
//! One crypto provider (ring) is named here, per client, and handed to the HTTP client whole
//! (`reqwest::ClientBuilder::tls_backend_preconfigured`); no provider is ever installed as the
//! process default, so a build that compiles a second provider changes nothing. Trust is the
//! operating system's store (through rustls-platform-verifier) or exactly the roots given.

use std::sync::Arc;

use rustls::pki_types::{CertificateDer, PrivateKeyDer, pem::PemObject};

/// Whom the client trusts.
#[derive(Clone, Copy)]
pub enum HttpTrust<'a> {
    /// The operating system's certificate store.
    Platform,
    /// The operating system's store and also these PEM bundles (a private authority).
    PlatformPlus(&'a [Vec<u8>]),
    /// Only these PEM bundles, never the system store.
    Pem(&'a [Vec<u8>]),
    /// Only these DER certificates, never the system store.
    Der(&'a [Vec<u8>]),
}

/// A client certificate and key, both PEM, for mutual TLS.
pub type ClientAuthPem<'a> = (&'a [u8], &'a [u8]);

/// The configuration of an HTTP/1.1 client.
///
/// # Errors
/// The roots, certificate or key are not usable, or the system verifier cannot start.
pub fn http_client_config(
    trust: HttpTrust<'_>,
    client_auth: Option<ClientAuthPem<'_>>,
) -> Result<rustls::ClientConfig, String> {
    let mut config = client_config(trust, client_auth)?;
    // HTTP/1.1 only, as the client's own build has no HTTP/2.
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(config)
}

/// The configuration of any other TLS client over TCP (a database connection): the same
/// provider, trust and client certificate, no application protocol named.
///
/// # Errors
/// The roots, certificate or key are not usable, or the system verifier cannot start.
pub fn client_config(
    trust: HttpTrust<'_>,
    client_auth: Option<ClientAuthPem<'_>>,
) -> Result<rustls::ClientConfig, String> {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let builder = rustls::ClientConfig::builder_with_provider(Arc::clone(&provider))
        .with_protocol_versions(&[&rustls::version::TLS13, &rustls::version::TLS12])
        .map_err(|e| e.to_string())?;
    let builder = match trust {
        HttpTrust::Platform => {
            let verifier = rustls_platform_verifier::Verifier::new(provider)
                .map_err(|e| format!("the system certificate verifier cannot start: {e}"))?;
            builder
                .dangerous()
                .with_custom_certificate_verifier(Arc::new(verifier))
        }
        HttpTrust::PlatformPlus(bundles) => {
            let mut extra = Vec::new();
            for bundle in bundles {
                let found = CertificateDer::pem_slice_iter(bundle)
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(|_| "a trusted root is not PEM certificates".to_owned())?;
                if found.is_empty() {
                    return Err("a trusted root holds no certificate".into());
                }
                extra.extend(found);
            }
            let verifier =
                rustls_platform_verifier::Verifier::new_with_extra_roots(extra, provider)
                    .map_err(|e| format!("the system certificate verifier cannot start: {e}"))?;
            builder
                .dangerous()
                .with_custom_certificate_verifier(Arc::new(verifier))
        }
        HttpTrust::Pem(bundles) => {
            let mut roots = rustls::RootCertStore::empty();
            for bundle in bundles {
                let found = CertificateDer::pem_slice_iter(bundle)
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(|_| "a trusted root is not PEM certificates".to_owned())?;
                let (added, _) = roots.add_parsable_certificates(found);
                if added == 0 {
                    return Err("a trusted root holds no usable certificate".into());
                }
            }
            if roots.is_empty() {
                return Err("the trusted roots are empty".into());
            }
            builder.with_root_certificates(roots)
        }
        HttpTrust::Der(certificates) => {
            let mut roots = rustls::RootCertStore::empty();
            for certificate in certificates {
                roots
                    .add(CertificateDer::from(certificate.clone()))
                    .map_err(|_| "a trusted root is not a usable certificate".to_owned())?;
            }
            if roots.is_empty() {
                return Err("the trusted roots are empty".into());
            }
            builder.with_root_certificates(roots)
        }
    };
    let config = match client_auth {
        None => builder.with_no_client_auth(),
        Some((certificate, key)) => {
            let chain = CertificateDer::pem_slice_iter(certificate)
                .collect::<Result<Vec<_>, _>>()
                .map_err(|_| "the client certificate is not PEM".to_owned())?;
            if chain.is_empty() {
                return Err("the client certificate file holds no certificate".into());
            }
            let key = PrivateKeyDer::from_pem_slice(key)
                .map_err(|_| "the client key is not a PEM private key".to_owned())?;
            builder
                .with_client_auth_cert(chain, key)
                .map_err(|e| format!("the client certificate and key were refused: {e}"))?
        }
    };
    Ok(config)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_system_store_builds_with_ring_and_http_one() {
        let platform = http_client_config(HttpTrust::Platform, None).unwrap();
        assert_eq!(platform.alpn_protocols, vec![b"http/1.1".to_vec()]);
    }

    #[test]
    fn roots_that_are_not_certificates_are_refused() {
        for bundle in [Vec::new(), b"not a certificate".to_vec()] {
            let bundles = [bundle];
            assert!(http_client_config(HttpTrust::Pem(&bundles), None).is_err());
        }
        assert!(http_client_config(HttpTrust::Pem(&[]), None).is_err());
        assert!(http_client_config(HttpTrust::Der(&[vec![1, 2, 3]]), None).is_err());
    }

    #[test]
    fn a_client_certificate_and_key_that_are_not_pem_are_refused() {
        assert!(http_client_config(HttpTrust::Platform, Some((b"x", b"y"))).is_err());
    }
}
