//! Sparkplug B writes through the gateway's generic [`WriteDriver`] port.
//!
//! One command is one attempt: the value is encoded as the target metric's
//! born datatype into one NCMD (edge node) or DCMD (device) by the shared
//! codec, published once at QoS 1, and the broker's PUBACK is the far side's
//! answer. Policy, approvals, audit, "never twice" and the read-back through the
//! normal reader stay in the gateway. The connection uses the shared protocol
//! layer (TLS, login, reconnect waits). After any doubt the client is dropped,
//! so nothing it queued is ever sent again.
//!
//! Fence (docs/designs/write-ownership.md): with the session-message form the generation,
//! sequence and request travel as three more metrics of the same command message, so the edge
//! node reads them with the value or not at all; its logic applies the value only above the
//! pair it keeps (retentive at the edge node; a node that forgets is unfenced, this package names
//! no restart signal). The broker's PUBACK says only that the message was delivered: a refusal
//! shows in the read-back.
//!
//! Outcomes: `Accepted` on PUBACK; `Uncertain` when the PUBLISH left and no
//! PUBACK came before the deadline or the connection; `NotSent` for a target
//! this driver does not own, a value its datatype cannot hold exactly, no
//! connection (or a reconnect wait not yet over), or a deadline that passed
//! before sending. MQTT 3.1.1 carries no refusal on PUBACK, so `Rejected` is
//! never returned over it.

pub mod package;

use kyubi_command_contract::write::{
    Fencing, Keeps, NativeStatus, NativeWrite, NotSentReason, WriteDriver, WriteOutcome,
};
use kyubi_core::BoxFuture;
use kyubi_protocol::{Credentials, TlsOptions};
use kyubi_retry::{Backoff, Jitter};
use kyubi_sparkplug::{CommandTarget, MetricValue, proto};
use rumqttc::{
    AsyncClient, Event, EventLoop, MqttOptions, Outgoing, Packet, QoS, TlsConfiguration, Transport,
};
use std::collections::HashMap;
use std::time::Duration;
use tokio::time::{Instant, timeout_at};

/// Where and how to connect; every value is the package's setting.
#[derive(Clone)]
pub struct Connection {
    pub host: String,
    pub port: u16,
    /// TLS material; `None` is plain text, which the composition root allows
    /// only where a person said so.
    pub tls: Option<TlsOptions>,
    /// Login resolved by the host's credential provider.
    pub login: Option<Credentials>,
    /// Client id, unique on the broker.
    pub client_id: String,
    /// MQTT keep-alive, whole seconds, at least one.
    pub keep_alive: Duration,
    /// Largest packet read or written.
    pub max_packet_bytes: usize,
    /// First wait after a failed connect.
    pub reconnect_first: Duration,
    /// Longest wait between failed connects.
    pub reconnect_ceiling: Duration,
}

impl std::fmt::Debug for Connection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Connection")
            .field("port", &self.port)
            .field("tls", &self.tls.is_some())
            .field("login", &self.login.is_some())
            .field("client_id", &self.client_id)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ConfigError {
    /// Keep-alive is not whole seconds between 1 and 65535, or the packet bound is 0.
    #[error("keep-alive must be whole seconds (1-65535) and the packet bound above zero")]
    Session,
    /// The adapter id is empty, or two targets share one address.
    #[error("an empty adapter id, or two targets on one address")]
    Targets,
    #[error("the TLS material is not usable")]
    Tls,
}

/// The fence form this package offers.
pub const FORM: &str = "session-message";

/// A point's session-message fence: the metric names the edge node reads, in the same command
/// message as the value, for the generation, the sequence and the request (each a UInt64).
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct FenceMetrics {
    pub generation: String,
    pub sequence: String,
    pub request: String,
}

/// One Sparkplug write driver: the targets it owns, keyed by channel address.
pub struct SparkplugWriteDriver {
    adapter: String,
    connection: Connection,
    options: MqttOptions,
    targets: HashMap<String, CommandTarget>,
    session: Option<(AsyncClient, EventLoop)>,
    backoff: Backoff,
    retry_at: Option<Instant>,
    fences: HashMap<String, FenceMetrics>,
    /// The tags its requests travel as (`None`: no random key; no fenced write goes).
    tags: Option<kyubi_write_process::fence::Tags>,
}

impl std::fmt::Debug for SparkplugWriteDriver {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SparkplugWriteDriver")
            .field("adapter", &self.adapter)
            .field("connection", &self.connection)
            .field("targets", &self.targets.len())
            .field("connected", &self.session.is_some())
            .finish_non_exhaustive()
    }
}

impl SparkplugWriteDriver {
    /// A driver for `adapter`'s channels: each address maps to one metric.
    ///
    /// # Errors
    /// Session values out of range, no adapter id, a repeated address, or
    /// unusable TLS material.
    pub fn new(
        adapter: impl Into<String>,
        connection: Connection,
        targets: impl IntoIterator<Item = (String, CommandTarget)>,
    ) -> Result<Self, ConfigError> {
        let adapter = adapter.into();
        if connection.keep_alive.subsec_nanos() != 0
            || !(1..=u64::from(u16::MAX)).contains(&connection.keep_alive.as_secs())
            || connection.max_packet_bytes == 0
        {
            return Err(ConfigError::Session);
        }
        let mut owned = HashMap::new();
        for (address, target) in targets {
            if owned.insert(address, target).is_some() {
                return Err(ConfigError::Targets);
            }
        }
        if adapter.is_empty() {
            return Err(ConfigError::Targets);
        }
        let mut options = MqttOptions::new(
            connection.client_id.clone(),
            connection.host.clone(),
            connection.port,
        );
        options
            .set_clean_session(true)
            .set_keep_alive(connection.keep_alive)
            .set_max_packet_size(connection.max_packet_bytes, connection.max_packet_bytes)
            .set_inflight(1);
        if let Some(login) = &connection.login {
            options.set_credentials(login.username(), login.password());
        }
        if let Some(tls) = &connection.tls {
            let config = tls.client_config().map_err(|_| ConfigError::Tls)?;
            options.set_transport(Transport::Tls(TlsConfiguration::Rustls(config)));
        }
        Ok(Self {
            adapter,
            backoff: Backoff::doubling(
                connection.reconnect_first,
                connection.reconnect_ceiling.max(connection.reconnect_first),
                Jitter::NONE,
            ),
            connection,
            options,
            targets: owned,
            session: None,
            retry_at: None,
            fences: HashMap::new(),
            tags: kyubi_write_process::fence::Tags::random(),
        })
    }

    /// Fence the target at `address` with the session-message form; the edge node keeps its
    /// pair retentively.
    ///
    /// # Errors
    /// No such target, or a fence metric that repeats the value's name or another's.
    pub fn with_fence(mut self, address: &str, fence: FenceMetrics) -> Result<Self, ConfigError> {
        let target = self.targets.get(address).ok_or(ConfigError::Targets)?;
        let names = [
            &target.metric,
            &fence.generation,
            &fence.sequence,
            &fence.request,
        ];
        if names.iter().any(|n| n.is_empty())
            || (1..names.len()).any(|i| names[..i].contains(&names[i]))
        {
            return Err(ConfigError::Targets);
        }
        self.fences.insert(address.to_owned(), fence);
        Ok(self)
    }

    pub fn connected(&self) -> bool {
        self.session.is_some()
    }

    fn failed_connect(&mut self) {
        self.session = None;
        self.retry_at = Some(Instant::now() + self.backoff.next_delay());
    }

    async fn connect(&mut self, deadline: Instant) -> Result<(), NotSentReason> {
        if self.session.is_some() {
            return Ok(());
        }
        if self.retry_at.is_some_and(|at| Instant::now() < at) {
            return Err(NotSentReason::NotConnected);
        }
        // Room for the one command and its acknowledgement.
        let (client, mut events) = AsyncClient::new(self.options.clone(), 2);
        loop {
            match timeout_at(deadline, events.poll()).await {
                Err(_) => {
                    self.failed_connect();
                    return Err(NotSentReason::DeadlineExpired);
                }
                Ok(Err(_)) => {
                    self.failed_connect();
                    return Err(NotSentReason::NotConnected);
                }
                Ok(Ok(Event::Incoming(Packet::ConnAck(_)))) => {
                    self.backoff.reset();
                    self.retry_at = None;
                    self.session = Some((client, events));
                    return Ok(());
                }
                Ok(Ok(_)) => {}
            }
        }
    }

    async fn once(&mut self, command: &NativeWrite) -> WriteOutcome {
        let deadline = Instant::now() + command.timeout().duration();
        let target = command.target();
        let Some(metric) = (target.adapter == self.adapter)
            .then(|| self.targets.get(target.address.as_str()))
            .flatten()
            .cloned()
        else {
            return WriteOutcome::NotSent(NotSentReason::UnsupportedTarget);
        };
        let Some(value) = metric_value(metric.datatype, command.scalar()) else {
            return WriteOutcome::NotSent(NotSentReason::InvalidValue);
        };
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX));
        let mut message = kyubi_sparkplug::command(&metric, value, now);
        if let Some(fence) = self.fences.get(target.address.as_str()) {
            // The pair and the request in the same message as the value: all or nothing.
            let pair = command.fence();
            let Some(request) = self.tags.as_ref().map(|t| t.tag(command.id().as_str())) else {
                return WriteOutcome::NotSent(NotSentReason::Fenced);
            };
            for (name, number) in [
                (&fence.generation, pair.generation),
                (&fence.sequence, pair.sequence),
                (&fence.request, request),
            ] {
                message.payload.metrics.push(kyubi_sparkplug::Metric {
                    name: Some(name.clone()),
                    alias: None,
                    timestamp: Some(now),
                    datatype: kyubi_sparkplug::DataType::UInt64,
                    is_historical: false,
                    value: Some(MetricValue::Long(number)),
                    properties: Vec::new(),
                });
            }
        }
        let bytes = proto::encode(&message.payload);
        if bytes.len() > self.connection.max_packet_bytes {
            return WriteOutcome::NotSent(NotSentReason::InvalidValue);
        }
        if let Err(reason) = self.connect(deadline).await {
            return WriteOutcome::NotSent(reason);
        }
        let Some((client, events)) = self.session.as_mut() else {
            return WriteOutcome::NotSent(NotSentReason::NotConnected);
        };
        if client
            .try_publish(message.topic, QoS::AtLeastOnce, false, bytes)
            .is_err()
        {
            self.session = None;
            return WriteOutcome::NotSent(NotSentReason::NotConnected);
        }
        let mut sent = None;
        let outcome = loop {
            match timeout_at(deadline, events.poll()).await {
                Ok(Ok(Event::Outgoing(Outgoing::Publish(pkid)))) => sent = Some(pkid),
                Ok(Ok(Event::Incoming(Packet::PubAck(ack)))) if Some(ack.pkid) == sent => {
                    break WriteOutcome::Accepted(NativeStatus::new(0));
                }
                Ok(Ok(_)) => {}
                Err(_) | Ok(Err(_)) if sent.is_some() => break WriteOutcome::Uncertain,
                Err(_) => break WriteOutcome::NotSent(NotSentReason::DeadlineExpired),
                Ok(Err(_)) => break WriteOutcome::NotSent(NotSentReason::NotConnected),
            }
        };
        if !matches!(outcome, WriteOutcome::Accepted(_)) {
            // Dropping the session discards anything it could resend.
            self.session = None;
        }
        outcome
    }
}

impl WriteDriver for SparkplugWriteDriver {
    fn write<'a>(&'a mut self, command: &'a NativeWrite) -> BoxFuture<'a, WriteOutcome> {
        Box::pin(self.once(command))
    }
    fn fencing(&self) -> Fencing {
        // A driver process owns one point; a driver over several is fenced only when all are.
        if !self.fences.is_empty() && self.fences.len() == self.targets.len() {
            Fencing::Fenced {
                form: FORM.into(),
                keeps: Keeps::Retentive,
            }
        } else {
            Fencing::Unfenced {
                reason: "the point's settings name no fence metrics".into(),
            }
        }
    }
}

/// The command's typed value as the metric's Sparkplug type: integers and booleans through
/// the exact integer rules, floats only into a float type that holds them exactly.
fn metric_value(
    datatype: kyubi_sparkplug::DataType,
    value: Option<kyubi_core::ScalarValue>,
) -> Option<MetricValue> {
    use kyubi_core::ScalarValue as S;
    use kyubi_sparkplug::DataType as D;
    match value? {
        S::Signed(v) => MetricValue::integer(datatype, v),
        S::Unsigned(v) if datatype == D::UInt64 => Some(MetricValue::Long(v)),
        S::Unsigned(v) => MetricValue::integer(datatype, i64::try_from(v).ok()?),
        S::Boolean(v) => MetricValue::integer(datatype, i64::from(v)),
        S::Float32(v) if datatype == D::Float => Some(MetricValue::Float(v)),
        S::Float32(v) if datatype == D::Double => Some(MetricValue::Double(f64::from(v))),
        S::Float64(v) if datatype == D::Double => Some(MetricValue::Double(v)),
        #[expect(clippy::cast_possible_truncation, reason = "kept only when exact")]
        S::Float64(v) if datatype == D::Float && f64::from(v as f32) == v => {
            Some(MetricValue::Float(v as f32))
        }
        _ => None,
    }
}

#[cfg(test)]
mod value_tests {
    use super::*;
    use kyubi_core::ScalarValue as S;
    use kyubi_sparkplug::DataType as D;

    #[test]
    fn each_typed_value_goes_out_as_the_metrics_type_or_not_at_all() {
        assert_eq!(
            metric_value(D::Float, Some(S::Float32(21.5))),
            Some(MetricValue::Float(21.5))
        );
        assert_eq!(
            metric_value(D::Double, Some(S::Float32(0.5))),
            Some(MetricValue::Double(0.5))
        );
        assert_eq!(
            metric_value(D::Float, Some(S::Float64(0.5))),
            Some(MetricValue::Float(0.5))
        );
        assert_eq!(metric_value(D::Float, Some(S::Float64(0.1))), None);
        assert_eq!(metric_value(D::Int16, Some(S::Float32(1.0))), None);
        assert_eq!(
            metric_value(D::UInt64, Some(S::Unsigned(u64::MAX))),
            Some(MetricValue::Long(u64::MAX))
        );
        assert_eq!(
            metric_value(D::Boolean, Some(S::Boolean(true))),
            MetricValue::integer(D::Boolean, 1)
        );
        assert_eq!(metric_value(D::Int8, Some(S::Signed(200))), None);
        assert_eq!(metric_value(D::Int16, None), None);
    }
}

#[cfg(test)]
mod tls_tests {
    use super::*;

    /// The plain-text rule sits at the package's open; a TLS connection to a broker off this
    /// computer is decided by its material alone, as before.
    #[test]
    fn a_tls_connection_off_loopback_is_decided_by_its_material() {
        let connection = |tls| Connection {
            host: "broker.plant".into(),
            port: 8883,
            tls,
            login: None,
            client_id: "writer".into(),
            keep_alive: Duration::from_secs(5),
            max_packet_bytes: 1024,
            reconnect_first: Duration::from_millis(100),
            reconnect_ceiling: Duration::from_secs(1),
        };
        assert_eq!(
            SparkplugWriteDriver::new(
                "sparkplug",
                connection(Some(TlsOptions::new(b"not a certificate".to_vec()))),
                [],
            )
            .err(),
            Some(ConfigError::Tls)
        );
    }
}
