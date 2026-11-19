//! TLS options every protocol client uses: one rustls client configuration
//! with an explicit crypto provider, built from bounded PEM files.

/// TLS material for a far side configured with TLS on: the authorities that
/// check its certificate and, for mutual TLS, this client's certificate and key.
#[derive(Clone)]
pub struct TlsOptions {
    ca_pem: Vec<u8>,
    client_auth_pem: Option<(Vec<u8>, Vec<u8>)>,
}

impl std::fmt::Debug for TlsOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TlsOptions")
            .field("ca_bytes", &self.ca_pem.len())
            .field("client_auth_configured", &self.client_auth_pem.is_some())
            .finish_non_exhaustive()
    }
}

impl TlsOptions {
    /// Creates TLS options from a PEM-encoded CA certificate (or chain),
    /// used to check the far side.
    pub fn new(ca_pem: impl Into<Vec<u8>>) -> Self {
        Self {
            ca_pem: ca_pem.into(),
            client_auth_pem: None,
        }
    }

    /// Adds a PEM-encoded client certificate and private key, for mutual TLS.
    pub fn with_client_auth(
        mut self,
        cert_pem: impl Into<Vec<u8>>,
        key_pem: impl Into<Vec<u8>>,
    ) -> Self {
        self.client_auth_pem = Some((cert_pem.into(), key_pem.into()));
        self
    }

    /// # Errors
    /// The authorities, certificate or key are not usable PEM material.
    ///
    /// The client's TLS settings with the crypto provider named here, never the
    /// process default: a build that compiles more than one provider must not
    /// change, or stop, the broker check. Broker certificates are checked by
    /// rustls against the given authorities only.
    pub fn client_config(&self) -> Result<std::sync::Arc<rustls::ClientConfig>, String> {
        use rustls::pki_types::{CertificateDer, PrivateKeyDer, pem::PemObject};
        let mut roots = rustls::RootCertStore::empty();
        let authorities = CertificateDer::pem_slice_iter(&self.ca_pem)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| "the CA file is not PEM certificates".to_owned())?;
        roots.add_parsable_certificates(authorities);
        if roots.is_empty() {
            return Err("the CA file holds no usable certificate".into());
        }
        let provider = std::sync::Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let builder = rustls::ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(|e| e.to_string())?
            .with_root_certificates(roots);
        let mut config = match &self.client_auth_pem {
            None => builder.with_no_client_auth(),
            Some((cert, key)) => {
                let chain = CertificateDer::pem_slice_iter(cert)
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(|_| {
                        "the client certificate file is not PEM certificates".to_owned()
                    })?;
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
        // Each connection is a full handshake: no session secret outlives it.
        config.resumption = rustls::client::Resumption::disabled();
        Ok(std::sync::Arc::new(config))
    }

    /// Reads the broker CA and, for mutual TLS, the client certificate through the
    /// shared bounded certificate reader: each file is at most `limit` bytes and
    /// must be PEM certificates whose names hold no control characters. The key
    /// must be a PEM private key. Nothing is read past the limit.
    ///
    /// # Errors
    /// A file over the limit, not PEM, or material rustls refuses.
    pub fn from_files(
        ca: &std::path::Path,
        client: Option<(&std::path::Path, Vec<u8>)>,
        limit: std::num::NonZeroUsize,
    ) -> Result<Self, kyubi_security::Error> {
        use kyubi_security::{Encoding, Material};
        let read = |path: &std::path::Path| -> Result<Vec<u8>, kyubi_security::Error> {
            let material = Material::read(path, limit)?;
            material.inspect(Encoding::Pem)?;
            Ok(material.bytes().to_vec())
        };
        let mut options = Self::new(read(ca)?);
        if let Some((cert, key)) = client {
            use rustls::pki_types::{PrivateKeyDer, pem::PemObject};
            if key.len() > limit.get() {
                return Err(kyubi_security::Error::Budget);
            }
            PrivateKeyDer::from_pem_slice(&key).map_err(|_| kyubi_security::Error::Material)?;
            options = options.with_client_auth(read(cert)?, key);
        }
        options
            .client_config()
            .map_err(kyubi_security::Error::Profile)?;
        Ok(options)
    }

    #[cfg(test)]
    fn client_auth_pem(&self) -> Option<&(Vec<u8>, Vec<u8>)> {
        self.client_auth_pem.as_ref()
    }
}

#[cfg(test)]
mod tls_debug_tests {
    use super::*;
    #[test]
    fn tls_debug_never_exposes_certificate_or_private_key_bytes() {
        let cert = b"fixture-client-certificate".to_vec();
        let key = b"fixture-private-key".to_vec();
        let tls =
            TlsOptions::new(b"fixture-ca".to_vec()).with_client_auth(cert.clone(), key.clone());
        let diagnostic = format!("{tls:?}");
        assert!(!diagnostic.contains(&format!("{key:?}")));
        assert!(!diagnostic.contains(&format!("{cert:?}")));
        assert_eq!(tls.client_auth_pem(), Some(&(cert, key)));
    }
}
