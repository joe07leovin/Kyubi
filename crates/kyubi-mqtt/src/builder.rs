//! Builder for [`MqttKokonoeTransport`] (Design principles: Builder for config).

use std::time::Duration;

use crate::{BrokerAddr, KokonoeTransportError};
pub use kyubi_protocol::{Credentials, TlsOptions};

use crate::transport::MqttKokonoeTransport;

/// Default consecutive connection failures before moving to the next broker.
pub const DEFAULT_FAILOVER_AFTER: u32 = crate::DEFAULT_SETTINGS.failover_after as u32;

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
    fn debug_never_shows_certificate_or_key_bytes() {
        let key = b"fixture-private-key".to_vec();
        let tls = TlsOptions::new(b"fixture-ca".to_vec())
            .with_client_auth(b"fixture-client-certificate".to_vec(), key.clone());
        let text = format!("{:?}", MqttKokonoeTransportBuilder::new("e").tls(tls));
        assert!(!text.contains(&format!("{key:?}")), "{text}");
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
