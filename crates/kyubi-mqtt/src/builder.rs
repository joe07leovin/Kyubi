//! Builder for [`MqttKokonoeTransport`] (Design principles: Builder for config).

use std::time::Duration;

use rumqttc::tokio_rustls::rustls;

use crate::{BrokerAddr, KokonoeTransportError};

use crate::transport::MqttKokonoeTransport;

/// Default consecutive connection failures before moving to the next broker.
pub const DEFAULT_FAILOVER_AFTER: u32 = crate::DEFAULT_SETTINGS.failover_after as u32;

/// TLS material for brokers configured with TLS on (ADR 0018, Config).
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

#[cfg(test)]
mod tls_debug_tests {
    use super::*;
    #[test]
    fn tls_and_builder_debug_never_expose_certificate_or_private_key_bytes() {
        let cert = b"fixture-client-certificate".to_vec();
        let key = b"fixture-private-key".to_vec();
        let tls =
            TlsOptions::new(b"fixture-ca".to_vec()).with_client_auth(cert.clone(), key.clone());
        let builder = MqttKokonoeTransportBuilder::new("fixture").tls(tls.clone());
        for diagnostic in [format!("{tls:?}"), format!("{builder:?}")] {
            assert!(!diagnostic.contains(&format!("{key:?}")));
            assert!(!diagnostic.contains(&format!("{cert:?}")));
        }
        assert_eq!(tls.client_auth_pem(), Some(&(cert, key)));
    }
}

impl TlsOptions {
    /// Creates TLS options from a PEM-encoded CA certificate (or chain),
    /// used to validate the broker.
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

    /// The client's TLS settings with the crypto provider named here, never the
    /// process default: a build that compiles more than one provider must not
    /// change, or stop, the broker check. Broker certificates are checked by
    /// rustls against the given authorities only.
    pub(crate) fn client_config(&self) -> Result<std::sync::Arc<rustls::ClientConfig>, String> {
        use rustls::pki_types::{CertificateDer, PrivateKeyDer, pem::PemObject};
        let mut roots = rustls::RootCertStore::empty();
        let authorities = CertificateDer::pem_slice_iter(&self.ca_pem)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| "the broker CA file is not PEM certificates".to_owned())?;
        roots.add_parsable_certificates(authorities);
        if roots.is_empty() {
            return Err("the broker CA file holds no usable certificate".into());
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

    /// The connection transport for this material: shared by every MQTT role
    /// (output and source), so both check the broker the same way.
    ///
    /// # Errors
    /// [`TlsMaterialError`] when the authorities, certificate or key are unusable.
    pub fn transport(&self) -> Result<rumqttc::Transport, TlsMaterialError> {
        let config = self.client_config().map_err(TlsMaterialError)?;
        Ok(rumqttc::Transport::Tls(rumqttc::TlsConfiguration::Rustls(
            config,
        )))
    }

    #[cfg(test)]
    pub(crate) fn client_auth_pem(&self) -> Option<&(Vec<u8>, Vec<u8>)> {
        self.client_auth_pem.as_ref()
    }
}

/// TLS material that cannot make a client configuration; the cause names the
/// file role (authorities, certificate, key), never its bytes.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct TlsMaterialError(String);

/// MQTT username and password (ADR 0018, Config). Read from an env var or a
/// file by the caller, never from the config text. `Debug` never shows the
/// password.
#[derive(Clone)]
pub struct Credentials {
    username: kyubi_core::credentials::SecretValue,
    password: kyubi_core::credentials::SecretValue,
}

impl Credentials {
    /// Transferred, bounded provider values; no persistent/plaintext copy.
    pub fn new(
        username: kyubi_core::credentials::SecretValue,
        password: kyubi_core::credentials::SecretValue,
    ) -> Self {
        Self { username, password }
    }

    /// Puts this login on connection options: shared by every MQTT role.
    pub fn apply(&self, options: &mut rumqttc::MqttOptions) {
        options.set_credentials(self.username(), self.password());
    }

    pub(crate) fn username(&self) -> &str {
        self.username.expose()
    }

    pub(crate) fn password(&self) -> &str {
        self.password.expose()
    }
}

impl std::fmt::Debug for Credentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Credentials")
            .field("username", &self.username)
            .field("password", &"<redacted>")
            .finish()
    }
}

/// Builds an [`MqttKokonoeTransport`].
#[derive(Debug, Clone)]
pub struct MqttKokonoeTransportBuilder {
    pub(crate) settings: crate::MqttSettings,
    pub(crate) client_id: String,
    pub(crate) brokers: Vec<BrokerAddr>,
    pub(crate) tls: Option<TlsOptions>,
    pub(crate) keepalive: Duration,
    pub(crate) connect_timeout: Duration,
    pub(crate) failover_after: u32,
    pub(crate) will_retain: bool,
    pub(crate) credentials: Option<Credentials>,
}

impl MqttKokonoeTransportBuilder {
    /// Starts a builder for the given MQTT client id.
    pub fn new(client_id: impl Into<String>) -> Self {
        Self {
            settings: crate::MqttSettings::default(),
            client_id: client_id.into(),
            brokers: Vec::new(),
            tls: None,
            keepalive: Duration::from_secs(crate::DEFAULT_SETTINGS.keepalive_s),
            connect_timeout: Duration::from_millis(crate::DEFAULT_SETTINGS.connect_timeout_ms),
            failover_after: DEFAULT_FAILOVER_AFTER,
            will_retain: true,
            credentials: None,
        }
    }

    /// Capture one declared policy before constructing transport resources.
    pub fn settings(mut self, settings: crate::MqttSettings) -> Self {
        self.keepalive = Duration::from_secs(settings.keepalive_s);
        self.connect_timeout = Duration::from_millis(settings.connect_timeout_ms);
        self.failover_after = settings.failover_after as u32;
        self.settings = settings;
        self
    }

    /// Sets the username and password sent on every connect.
    pub fn credentials(mut self, credentials: Credentials) -> Self {
        self.credentials = Some(credentials);
        self
    }

    /// Appends `-<suffix>` to the client id (one id per face).
    pub fn client_id_suffix(mut self, suffix: &str) -> Self {
        self.client_id = format!("{}-{suffix}", self.client_id);
        self
    }

    /// Appends one broker to the ordered failover list.
    pub fn broker(mut self, broker: BrokerAddr) -> Self {
        self.brokers.push(broker);
        self
    }

    /// Replaces the ordered failover list.
    pub fn brokers(mut self, brokers: impl IntoIterator<Item = BrokerAddr>) -> Self {
        self.brokers = brokers.into_iter().collect();
        self
    }

    /// Sets the TLS material used for brokers configured with TLS on.
    pub fn tls(mut self, tls: TlsOptions) -> Self {
        self.tls = Some(tls);
        self
    }

    /// Sets the MQTT keepalive interval (default 30 s).
    pub fn keepalive(mut self, keepalive: Duration) -> Self {
        self.keepalive = keepalive;
        self
    }

    /// Sets how long to wait for a broker to accept the connection before
    /// trying the next one in the failover list (default 10 s).
    pub fn connect_timeout(mut self, timeout: Duration) -> Self {
        self.connect_timeout = timeout;
        self
    }

    /// Sets after how many consecutive failed connection attempts to one
    /// broker the transport moves to the next in the failover list, both
    /// in `connect` and when reconnecting (default 3, at least 1).
    pub fn failover_after(mut self, attempts: u32) -> Self {
        self.failover_after = attempts;
        self
    }

    /// Whether the will is retained (default true, the JSON `_status`).
    /// The Sparkplug face sets false: its NDEATH is never retained.
    pub fn will_retain(mut self, retain: bool) -> Self {
        self.will_retain = retain;
        self
    }

    /// Builds the transport. Fails if the failover list is empty or
    /// `failover_after` is 0.
    pub fn build(self) -> Result<MqttKokonoeTransport, KokonoeTransportError> {
        self.settings
            .validate()
            .map_err(|_| KokonoeTransportError::InvalidConfig("Invalid MQTT operating policy"))?;
        // MQTT encodes keepalive as whole seconds in an unsigned 16-bit field.
        if self.keepalive.subsec_nanos() != 0 || self.keepalive.as_secs() > u64::from(u16::MAX) {
            return Err(KokonoeTransportError::InvalidConfig(
                "Keepalive must fit whole MQTT wire seconds",
            ));
        }
        if self.connect_timeout.is_zero()
            || std::time::Instant::now()
                .checked_add(self.connect_timeout)
                .is_none()
        {
            return Err(KokonoeTransportError::InvalidConfig(
                "Invalid broker connect deadline",
            ));
        }
        if self.brokers.is_empty() {
            return Err(KokonoeTransportError::NoBrokers);
        }
        if self.failover_after == 0 {
            return Err(KokonoeTransportError::InvalidConfig(
                "failover_after must be at least 1",
            ));
        }
        Ok(MqttKokonoeTransport::from_builder(self))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_an_empty_failover_list() {
        let err = MqttKokonoeTransportBuilder::new("edge-1")
            .build()
            .err()
            .unwrap();
        assert!(matches!(err, KokonoeTransportError::NoBrokers));
    }

    #[test]
    fn rejects_failover_after_zero() {
        let err = MqttKokonoeTransportBuilder::new("edge-1")
            .broker(BrokerAddr::new("localhost", 1883, false).unwrap())
            .failover_after(0)
            .build()
            .err()
            .unwrap();
        assert!(matches!(err, KokonoeTransportError::InvalidConfig(_)));
    }

    #[test]
    fn debug_never_shows_the_password() {
        let b = MqttKokonoeTransportBuilder::new("e").credentials(Credentials::new(
            kyubi_core::credentials::SecretValue::new(
                "kyubi".into(),
                std::num::NonZeroUsize::new(64).unwrap(),
            )
            .unwrap(),
            kyubi_core::credentials::SecretValue::new(
                "s3cret-pw".into(),
                std::num::NonZeroUsize::new(64).unwrap(),
            )
            .unwrap(),
        ));
        let text = format!("{b:?}");
        assert!(!text.contains("private-user-canary"), "{text}");
        assert!(!text.contains("s3cret-pw"), "{text}");
    }

    #[test]
    fn builds_with_at_least_one_broker() {
        let broker = BrokerAddr::new("localhost", 1883, false).unwrap();
        assert!(
            MqttKokonoeTransportBuilder::new("edge-1")
                .broker(broker)
                .build()
                .is_ok()
        );
    }
}
