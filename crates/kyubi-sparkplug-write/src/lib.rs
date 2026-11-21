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
//! Outcomes: `Accepted` on PUBACK; `Uncertain` when the PUBLISH left and no
//! PUBACK came before the deadline or the connection; `NotSent` for a target
//! this driver does not own, a value its datatype cannot hold exactly, no
//! connection (or a reconnect wait not yet over), or a deadline that passed
//! before sending. MQTT 3.1.1 carries no refusal on PUBACK, so `Rejected` is
//! never returned over it.

pub mod package;

use kyubi_command::{NativeStatus, NativeWrite, NotSentReason, WriteDriver, WriteOutcome};
use kyubi_core::BoxFuture;
use kyubi_core::retry::{Backoff, Jitter};
use kyubi_protocol::{Credentials, TlsOptions};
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
    /// Broker host.
    pub host: String,
    /// Broker port.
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

/// A refused driver configuration.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ConfigError {
    /// Keep-alive is not whole seconds between 1 and 65535, or the packet bound is 0.
    #[error("keep-alive must be whole seconds (1-65535) and the packet bound above zero")]
    Session,
    /// The adapter id is empty, or two targets share one address.
    #[error("an empty adapter id, or two targets on one address")]
    Targets,
    /// TLS material is not usable.
    #[error("the TLS material is not usable")]
    Tls,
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
        })
    }

    /// Whether a session is open now.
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
        let Some(value) = MetricValue::integer(metric.datatype, i64::from(command.value())) else {
            return WriteOutcome::NotSent(NotSentReason::InvalidValue);
        };
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX));
        let message = kyubi_sparkplug::command(&metric, value, now);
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
}
