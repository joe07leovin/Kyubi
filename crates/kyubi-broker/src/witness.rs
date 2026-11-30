//! The witness package's client of Kyubi's broker (the default witness; audit N02), run by
//! the `kyubi-broker-witness` binary behind the lease frame contract: the lease is a service on the
//! broker's `$kyubi/lease/<name>` topics, its compare-and-swap the broker's own. Each call is
//! one bounded connection: CONNECT over TLS with the box's user and password, a check that
//! the broker says it keeps leases (a plain or third-party MQTT broker is refused, as it has no
//! compare-and-swap), a subscription to the box's own answer topic, one request with a
//! correlation, its answer.

use std::time::Duration;

use rumqttc::v5::mqttbytes::QoS;
use rumqttc::v5::mqttbytes::v5::{Packet, PublishProperties};
use rumqttc::v5::{AsyncClient, Event, MqttOptions};

use kyubi_lease_contract::{Answer, Lease, Pending, Witness, WitnessError};

/// Where the broker is and how this box logs in.
#[derive(Debug, Clone)]
pub struct Settings {
    /// The broker's host.
    pub host: String,
    /// Its port.
    pub port: u16,
    /// The lease's name.
    pub lease: String,
    /// This box's user name (also its name as a holder).
    pub user: String,
    /// Its password, resolved by the caller, never logged.
    pub password: String,
    /// The broker's CA, PEM (TLS); `None` only with `plaintext_fixture`.
    pub ca_pem: Option<Vec<u8>>,
    /// How long one call may take.
    pub call: Duration,
    /// The largest packet read.
    pub max_packet_bytes: usize,
    /// Plain TCP (a test's broker only).
    pub plaintext_fixture: bool,
}

/// The broker witness.
#[derive(Debug)]
pub struct BrokerLease {
    settings: Settings,
    /// Counts this witness's requests: each answer is matched to its own.
    asked: std::sync::atomic::AtomicU64,
}

#[derive(serde::Serialize)]
struct Request<'a> {
    op: &'a str,
    holder: &'a str,
    generation: u64,
    floor: u64,
    ttl_ms: u64,
}

#[derive(serde::Deserialize)]
struct Reply {
    answer: String,
    #[serde(default)]
    holder: String,
    #[serde(default)]
    generation: u64,
    #[serde(default)]
    why: Option<String>,
}

impl BrokerLease {
    /// The witness for these settings.
    ///
    /// # Errors
    /// No TLS outside a fixture, or a name the lease topics cannot carry.
    pub fn new(settings: Settings) -> Result<Self, WitnessError> {
        if settings.ca_pem.is_none() && !settings.plaintext_fixture {
            return Err(WitnessError::Refused(
                "the broker must be reached over TLS".into(),
            ));
        }
        let plain = |s: &str| {
            !s.is_empty()
                && s.len() <= 64
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.')
        };
        if !plain(&settings.lease) || !plain(&settings.user) {
            return Err(WitnessError::Refused(
                "the lease and user names are letters, digits, '-', '_' or '.'".into(),
            ));
        }
        Ok(Self {
            settings,
            asked: std::sync::atomic::AtomicU64::new(0),
        })
    }

    async fn ask(
        &self,
        op: &str,
        generation: u64,
        floor: u64,
        ttl: Duration,
    ) -> Result<Reply, WitnessError> {
        tokio::time::timeout(self.settings.call, self.ask_now(op, generation, floor, ttl))
            .await
            .map_err(|_| WitnessError::Unreachable("the broker did not answer in time".into()))?
    }

    async fn ask_now(
        &self,
        op: &str,
        generation: u64,
        floor: u64,
        ttl: Duration,
    ) -> Result<Reply, WitnessError> {
        let s = &self.settings;
        let mut options = MqttOptions::new(format!("{}-lease", s.user), s.host.clone(), s.port);
        options.set_credentials(s.user.clone(), s.password.clone());
        options.set_keep_alive(Duration::from_secs(5));
        options.set_clean_start(true);
        options.set_max_packet_size(Some(u32::try_from(s.max_packet_bytes).unwrap_or(u32::MAX)));
        if let Some(ca) = &s.ca_pem {
            options.set_transport(rumqttc::Transport::tls_with_config(
                rumqttc::TlsConfiguration::Rustls(tls(ca)?),
            ));
        }
        let (client, mut events) = AsyncClient::new(options, 8);
        let answers = format!("$kyubi/lease/{}/answer/{}", s.lease, s.user);
        let correlation: [u8; 16] = correlation(
            self.asked
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed),
        );
        let unreachable =
            |e: rumqttc::v5::ConnectionError| WitnessError::Unreachable(e.to_string());
        // CONNACK: the broker must say it keeps leases.
        loop {
            if let Event::Incoming(Packet::ConnAck(ack)) =
                events.poll().await.map_err(unreachable)?
            {
                let keeps = ack.properties.as_ref().is_some_and(|p| {
                    p.user_properties
                        .iter()
                        .any(|(k, v)| k == "kyubi-broker" && v == "lease-v1")
                });
                if !keeps {
                    let _ = client.disconnect().await;
                    return Err(WitnessError::Refused(
                        "this broker does not keep leases (a plain MQTT broker has no compare-and-swap): use Kyubi's broker".into(),
                    ));
                }
                break;
            }
        }
        client
            .subscribe(answers.clone(), QoS::AtLeastOnce)
            .await
            .map_err(|e| WitnessError::Unreachable(e.to_string()))?;
        let request = serde_json::to_vec(&Request {
            op,
            holder: &s.user,
            generation,
            floor,
            ttl_ms: u64::try_from(ttl.as_millis()).unwrap_or(u64::MAX),
        })
        .map_err(|e| WitnessError::Contract(e.to_string()))?;
        let mut asked = false;
        loop {
            match events.poll().await.map_err(unreachable)? {
                Event::Incoming(Packet::SubAck(ack)) if !asked => {
                    if ack.return_codes.iter().any(|c| {
                        !matches!(
                            c,
                            rumqttc::v5::mqttbytes::v5::SubscribeReasonCode::Success(_)
                        )
                    }) {
                        let _ = client.disconnect().await;
                        return Err(WitnessError::Refused(format!(
                            "the broker refused this box its answer topic: {:?}",
                            ack.return_codes
                        )));
                    }
                    let properties = PublishProperties {
                        response_topic: Some(answers.clone()),
                        correlation_data: Some(correlation.to_vec().into()),
                        ..Default::default()
                    };
                    client
                        .publish_with_properties(
                            format!("$kyubi/lease/{}/request", s.lease),
                            QoS::AtLeastOnce,
                            false,
                            request.clone(),
                            properties,
                        )
                        .await
                        .map_err(|e| WitnessError::Unreachable(e.to_string()))?;
                    asked = true;
                }
                Event::Incoming(Packet::Publish(p)) if p.topic == answers.as_bytes() => {
                    let ours = p
                        .properties
                        .as_ref()
                        .and_then(|pp| pp.correlation_data.as_ref())
                        .is_some_and(|c| c.as_ref() == correlation);
                    if !ours {
                        continue;
                    }
                    let _ = client.disconnect().await;
                    return serde_json::from_slice::<Reply>(&p.payload)
                        .map_err(|_| WitnessError::Contract("an answer that is not one".into()));
                }
                Event::Incoming(Packet::Disconnect(d)) => {
                    return Err(WitnessError::Refused(format!(
                        "the broker disconnected: {:?} {}",
                        d.reason_code,
                        d.properties
                            .and_then(|p| p.reason_string)
                            .unwrap_or_default()
                    )));
                }
                _ => {}
            }
        }
    }

    fn answer_of(reply: Reply) -> Result<Answer, WitnessError> {
        let lease = Lease {
            holder: reply.holder,
            generation: reply.generation,
        };
        match reply.answer.as_str() {
            "granted" => Ok(Answer::Granted(lease)),
            "held" => Ok(Answer::Held(lease)),
            "refused" => Err(WitnessError::Refused(reply.why.unwrap_or_default())),
            other => Err(WitnessError::Contract(format!("the answer {other:?}"))),
        }
    }
}

/// The client TLS for the broker: its CA only, the ring provider, safe default versions.
fn tls(
    ca: &[u8],
) -> Result<std::sync::Arc<rumqttc::tokio_rustls::rustls::ClientConfig>, WitnessError> {
    use rumqttc::tokio_rustls::rustls;
    let mut roots = rustls::RootCertStore::empty();
    use rustls::pki_types::{CertificateDer, pem::PemObject};
    for certificate in CertificateDer::pem_slice_iter(ca) {
        let certificate =
            certificate.map_err(|e| WitnessError::Refused(format!("the broker's CA: {e}")))?;
        roots
            .add(certificate)
            .map_err(|e| WitnessError::Refused(format!("the broker's CA: {e}")))?;
    }
    if roots.is_empty() {
        return Err(WitnessError::Refused(
            "the broker's CA holds no certificate".into(),
        ));
    }
    let config = rustls::ClientConfig::builder_with_provider(std::sync::Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .map_err(|e| WitnessError::Refused(e.to_string()))?
    .with_root_certificates(roots)
    .with_no_client_auth();
    Ok(std::sync::Arc::new(config))
}

/// Sixteen bytes no other request of this witness (and, by the time and the process, of no
/// other) uses.
fn correlation(n: u64) -> [u8; 16] {
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let mut out = [0u8; 16];
    out[..8].copy_from_slice(&n.to_be_bytes());
    out[8..].copy_from_slice(&(t as u64 ^ u64::from(std::process::id())).to_be_bytes());
    out
}

impl Witness for BrokerLease {
    fn place(&self) -> String {
        format!("{}:{}", self.settings.host, self.settings.port)
    }
    fn read(&self) -> Pending<'_, Option<Lease>> {
        Box::pin(async move {
            let reply = self.ask("read", 0, 0, Duration::ZERO).await?;
            if reply.answer == "none" {
                return Ok(None);
            }
            match Self::answer_of(reply)? {
                Answer::Granted(l) | Answer::Held(l) => Ok(Some(l)),
            }
        })
    }
    fn acquire<'a>(&'a self, _holder: &'a str, ttl: Duration, floor: u64) -> Pending<'a, Answer> {
        Box::pin(async move { Self::answer_of(self.ask("acquire", 0, floor, ttl).await?) })
    }
    fn renew<'a>(
        &'a self,
        _holder: &'a str,
        generation: u64,
        ttl: Duration,
    ) -> Pending<'a, Answer> {
        Box::pin(async move { Self::answer_of(self.ask("renew", generation, 0, ttl).await?) })
    }
}
