//! Kokonoe's broker-facing seam (ADR 0014, ADR 0018): a thin, MQTT-agnostic
//! port. The topic tree, payload encoding and offset tracking (later M6
//! steps) depend only on this port and hold no MQTT type, so a different
//! broker becomes a second adapter behind it, not a rewrite.

use std::fmt;

use kyubi_core::error::ValueError;

/// One broker in the adapter's ordered failover list (ADR 0018, Config).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrokerAddr {
    host: String,
    port: u16,
    tls: bool,
}

impl BrokerAddr {
    /// Creates a broker address. Fails if `host` is empty.
    pub fn new(host: impl Into<String>, port: u16, tls: bool) -> Result<Self, ValueError> {
        let host = host.into();
        if host.is_empty() {
            return Err(ValueError::EmptyText {
                kind: "broker host",
            });
        }
        Ok(Self { host, port, tls })
    }

    /// The broker's hostname or IP address.
    pub fn host(&self) -> &str {
        &self.host
    }

    /// The broker's TCP port.
    pub fn port(&self) -> u16 {
        self.port
    }

    /// Whether to connect to this broker over TLS.
    pub fn tls(&self) -> bool {
        self.tls
    }
}

impl fmt::Display for BrokerAddr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.host, self.port)?;
        if self.tls {
            write!(f, " (tls)")?;
        }
        Ok(())
    }
}

/// Names one QoS 1 publish until its `PUBACK` (M6 step 4). Assigned by the
/// adapter in publish order; it holds no MQTT packet id, so the driver
/// correlates acknowledgements without an MQTT type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PublishToken(pub u64);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_empty_host() {
        assert_eq!(
            BrokerAddr::new("", 1883, false).unwrap_err(),
            ValueError::EmptyText {
                kind: "broker host"
            }
        );
    }

    #[test]
    fn accepts_a_non_empty_host() {
        let addr = BrokerAddr::new("mqtt.example", 1883, false).unwrap();
        assert_eq!(addr.host(), "mqtt.example");
        assert_eq!(addr.port(), 1883);
        assert!(!addr.tls());
    }

    #[test]
    fn displays_host_port_and_tls() {
        let addr = BrokerAddr::new("mqtt.example", 8883, true).unwrap();
        assert_eq!(addr.to_string(), "mqtt.example:8883 (tls)");

        let addr = BrokerAddr::new("mqtt.example", 1883, false).unwrap();
        assert_eq!(addr.to_string(), "mqtt.example:1883");
    }
}
