//! One read-only MQTT 3.1.1 subscription. TLS and logins come from the shared protocol
//! layer (`TlsOptions`, `Credentials`). Nothing is published: QoS 1 deliveries
//! are acknowledged by hand, and only once Kyubi has sealed what they carried.
use kyubi_protocol::{Credentials, TlsOptions};
use rumqttc::{
    AsyncClient, ConnectReturnCode, ConnectionError, Event, EventLoop, MqttOptions, Packet,
    Publish, QoS, StateError, SubscribeFilter, SubscribeReasonCode, TlsConfiguration, Transport,
};
use std::{collections::VecDeque, time::Duration};
use tokio::time::{Instant, timeout_at};

/// Exact broker endpoint and bounded session parameters, all from package data.
#[derive(Clone)]
pub struct Endpoint {
    /// Broker host name or address.
    pub host: String,
    /// Broker TCP port.
    pub port: u16,
    /// TLS material; `None` is plain text (refused off loopback unless a person allowed it).
    pub tls: Option<TlsOptions>,
    /// Unique per run; two clients with one id knock each other off the broker.
    pub client_id: String,
    /// Keep-alive interval; whole seconds, at least one.
    pub keep_alive: Duration,
    /// User name (with any virtual-host prefix) and password, resolved by the host.
    pub login: Option<Credentials>,
    /// Largest accepted incoming packet.
    pub max_packet_bytes: usize,
    /// Deadline for TCP connect, CONNACK and SUBACK.
    pub connect_timeout: Duration,
    /// Requested subscription QoS (0 or 1).
    pub qos: QoS,
    /// Start a clean session.
    pub clean_session: bool,
    /// Most deliveries waiting for an acknowledgement.
    pub inflight: u16,
}

impl std::fmt::Debug for Endpoint {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Endpoint")
            .field("port", &self.port)
            .field("tls", &self.tls.is_some())
            .field("client_id", &self.client_id)
            .field("login", &self.login.is_some())
            .finish_non_exhaustive()
    }
}

/// Fixed failure classes; broker text and credentials stay inside the package.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    /// The broker could not be reached in time.
    Unreachable,
    /// The broker refused this client's credentials or authorization.
    Authentication,
    /// The broker refused the connection.
    Refused,
    /// The broker answered a subscription with a failure code.
    SubscriptionRefused,
    /// The broker closed the connection instead of answering a subscription.
    SubscriptionClosed,
    /// TLS material is unusable.
    Tls,
    /// An established connection was lost.
    Lost,
    /// The broker sent a packet over the size bound; the client closes the connection
    /// without reading its payload.
    Oversized,
}

/// Acknowledges one QoS 1 delivery; a QoS 0 delivery needs none.
#[derive(Clone)]
pub struct Acker(AsyncClient);
impl std::fmt::Debug for Acker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Acker")
    }
}
impl Acker {
    /// Queue the PUBACK; it leaves on the next poll. A closed session drops it and the
    /// broker redelivers.
    pub fn ack(&self, publish: &Publish) {
        if publish.qos != QoS::AtMostOnce {
            let _ = self.0.try_ack(publish);
        }
    }
}

/// One subscribed session.
pub struct Subscription {
    client: AsyncClient,
    events: EventLoop,
    early: VecDeque<Publish>,
    granted: Vec<Option<QoS>>,
    /// Filters still waiting for the broker's UNSUBACK, once asked to stop.
    unsubscribing: Option<usize>,
}

impl std::fmt::Debug for Subscription {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Subscription")
            .field("granted", &self.granted)
            .finish_non_exhaustive()
    }
}

fn classify(error: &ConnectionError) -> Failure {
    match error {
        ConnectionError::ConnectionRefused(
            ConnectReturnCode::BadUserNamePassword | ConnectReturnCode::NotAuthorized,
        ) => Failure::Authentication,
        ConnectionError::ConnectionRefused(_) | ConnectionError::NotConnAck(_) => Failure::Refused,
        ConnectionError::MqttState(StateError::Deserialization(_)) => Failure::Refused,
        ConnectionError::Tls(_) => Failure::Tls,
        _ => Failure::Unreachable,
    }
}

impl Subscription {
    /// Connect and subscribe every filter. Returns once the broker granted each one.
    /// # Errors
    /// Invalid filters, unreachable or refusing broker, refused subscription.
    pub async fn open(endpoint: &Endpoint, filters: &[String]) -> Result<Self, Failure> {
        if filters.is_empty()
            || filters.iter().any(|f| !rumqttc::valid_filter(f))
            || endpoint.keep_alive < Duration::from_secs(1)
            || endpoint.max_packet_bytes == 0
            || endpoint.inflight == 0
        {
            return Err(Failure::Refused);
        }
        let mut options = MqttOptions::new(
            endpoint.client_id.clone(),
            endpoint.host.clone(),
            endpoint.port,
        );
        options
            .set_clean_session(endpoint.clean_session)
            .set_keep_alive(endpoint.keep_alive)
            .set_max_packet_size(endpoint.max_packet_bytes, endpoint.max_packet_bytes)
            .set_manual_acks(true)
            .set_inflight(endpoint.inflight);
        if let Some(login) = &endpoint.login {
            options.set_credentials(login.username(), login.password());
        }
        if let Some(tls) = &endpoint.tls {
            let config = tls.client_config().map_err(|cause| {
                eprintln!("TLS settings refused: {cause}");
                Failure::Tls
            })?;
            options.set_transport(Transport::Tls(TlsConfiguration::Rustls(config)));
        }
        // Room for one acknowledgement per delivery in flight, plus the subscription.
        let (client, mut events) = AsyncClient::new(options, usize::from(endpoint.inflight) + 1);
        client
            .try_subscribe_many(
                filters
                    .iter()
                    .map(|f| SubscribeFilter::new(f.clone(), endpoint.qos)),
            )
            .map_err(|_| Failure::Refused)?;
        let deadline = Instant::now() + endpoint.connect_timeout;
        let mut early = VecDeque::new();
        let mut connected = false;
        loop {
            match timeout_at(deadline, events.poll()).await {
                Err(_) => {
                    eprintln!(
                        "no answer from the broker {}:{} within {} ms",
                        endpoint.host,
                        endpoint.port,
                        endpoint.connect_timeout.as_millis()
                    );
                    return Err(Failure::Unreachable);
                }
                Ok(Err(error)) if connected => {
                    eprintln!("the broker closed the subscription: {error}");
                    return Err(Failure::SubscriptionClosed);
                }
                Ok(Err(error)) => {
                    eprintln!(
                        "cannot connect to the broker {}:{}: {error}",
                        endpoint.host, endpoint.port
                    );
                    return Err(classify(&error));
                }
                Ok(Ok(Event::Incoming(Packet::ConnAck(_)))) => connected = true,
                Ok(Ok(Event::Incoming(Packet::SubAck(ack)))) => {
                    if ack.return_codes.len() != filters.len() {
                        return Err(Failure::Refused);
                    }
                    let granted = ack
                        .return_codes
                        .iter()
                        .map(|code| match code {
                            SubscribeReasonCode::Success(q) => Some(*q),
                            SubscribeReasonCode::Failure => None,
                        })
                        .collect::<Vec<_>>();
                    if granted.iter().any(Option::is_none) {
                        return Err(Failure::SubscriptionRefused);
                    }
                    return Ok(Self {
                        client,
                        events,
                        early,
                        granted,
                        unsubscribing: None,
                    });
                }
                Ok(Ok(Event::Incoming(Packet::Publish(publish)))) => early.push_back(publish),
                Ok(Ok(_)) => {}
            }
        }
    }

    /// QoS the broker granted per filter, in filter order.
    pub fn granted(&self) -> &[Option<QoS>] {
        &self.granted
    }

    /// Hand-acknowledgement for deliveries of this session.
    pub fn acker(&self) -> Acker {
        Acker(self.client.clone())
    }

    /// Next message before `until`; `None` means the deadline passed quietly.
    /// Keep-alive pings and queued acknowledgements leave while polling.
    /// # Errors
    /// The connection was lost.
    pub async fn next(&mut self, until: Instant) -> Result<Option<Publish>, Failure> {
        if let Some(publish) = self.early.pop_front() {
            return Ok(Some(publish));
        }
        loop {
            match timeout_at(until, self.events.poll()).await {
                Err(_) => return Ok(None),
                Ok(Err(ConnectionError::MqttState(StateError::Deserialization(
                    rumqttc::Error::PayloadSizeLimitExceeded(_),
                )))) => return Err(Failure::Oversized),
                Ok(Err(_)) => return Err(Failure::Lost),
                Ok(Ok(Event::Incoming(Packet::Publish(publish)))) => return Ok(Some(publish)),
                Ok(Ok(Event::Incoming(Packet::UnsubAck(_)))) => {
                    if let Some(waiting) = self.unsubscribing.as_mut() {
                        *waiting = waiting.saturating_sub(1);
                    }
                    if self.quiet() {
                        return Ok(None);
                    }
                }
                Ok(Ok(_)) => {}
            }
        }
    }

    /// Ask the broker to stop sending on `filters`; what it already sent still
    /// arrives through [`Self::next`]. False when the request queue is full now.
    pub fn unsubscribe(&mut self, filters: &[String]) -> bool {
        if self.unsubscribing.is_some() {
            return true;
        }
        if filters
            .iter()
            .all(|filter| self.client.try_unsubscribe(filter.clone()).is_ok())
        {
            self.unsubscribing = Some(filters.len());
            true
        } else {
            false
        }
    }

    /// The broker confirmed it sends nothing more.
    pub fn quiet(&self) -> bool {
        self.unsubscribing == Some(0)
    }

    /// Send queued acknowledgements and a DISCONNECT, briefly.
    pub async fn close(mut self, wait: Duration) {
        let _ = self.client.try_disconnect();
        let until = Instant::now() + wait;
        while let Ok(Ok(_)) = timeout_at(until, self.events.poll()).await {}
    }
}
