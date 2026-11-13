//! One read-only MQTT 3.1.1 subscription session for the subscribe-in packages.
//! Subscriptions are QoS 0 and acknowledgements are manual and never sent: the
//! source contract has no "sealed" confirmation, so nothing is acknowledged to
//! the broker. A lost connection is returned once; reconnecting is the caller's
//! explicit decision. The broker fixture and publisher are for tests and smoke.
use rumqttc::{
    AsyncClient, ConnectReturnCode, ConnectionError, Event, EventLoop, MqttOptions, Packet,
    Publish, QoS, StateError, SubscribeFilter, SubscribeReasonCode,
};
use std::{collections::VecDeque, time::Duration};
use tokio::time::{Instant, timeout_at};

pub mod broker;
pub mod publisher;
pub mod source;

pub use rumqttc::{LastWill, valid_filter, valid_topic};

/// Exact broker endpoint and bounded session parameters, all from package data.
#[derive(Clone)]
pub struct Endpoint {
    /// Broker host name or address.
    pub host: String,
    /// Broker TCP port.
    pub port: u16,
    /// MQTT client identifier; a broker disconnects an older session with the same id.
    pub client_id: String,
    /// Keep-alive interval; whole seconds, at least one.
    pub keep_alive: Duration,
    /// Optional user name and password, resolved by the host from references.
    pub login: Option<(String, String)>,
    /// Largest accepted incoming and outgoing packet.
    pub max_packet_bytes: usize,
    /// Deadline for TCP connect, CONNACK and SUBACK.
    pub connect_timeout: Duration,
}

/// Fixed failure classes; broker text and credentials stay inside the package.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    /// The broker could not be reached in time.
    Unreachable,
    /// The broker refused this client's credentials or authorization.
    Authentication,
    /// The broker refused the connection or a subscription for another reason.
    Refused,
    /// An established connection was lost.
    Lost,
}

/// One clean, read-only session subscribed at QoS 0.
pub struct Subscription {
    _client: AsyncClient,
    events: EventLoop,
    early: VecDeque<Publish>,
}

fn classify(error: &ConnectionError) -> Failure {
    match error {
        ConnectionError::ConnectionRefused(
            ConnectReturnCode::BadUserNamePassword | ConnectReturnCode::NotAuthorized,
        ) => Failure::Authentication,
        ConnectionError::ConnectionRefused(_) | ConnectionError::NotConnAck(_) => Failure::Refused,
        ConnectionError::MqttState(StateError::Deserialization(_)) => Failure::Refused,
        _ => Failure::Unreachable,
    }
}

impl Subscription {
    /// Connect with a clean session and subscribe every filter at QoS 0.
    /// Returns only after the broker granted every subscription.
    pub async fn open(endpoint: &Endpoint, filters: &[String]) -> Result<Self, Failure> {
        if filters.is_empty()
            || filters.iter().any(|filter| !valid_filter(filter))
            || endpoint.keep_alive < Duration::from_secs(1)
            || endpoint.max_packet_bytes == 0
        {
            return Err(Failure::Refused);
        }
        let mut options = MqttOptions::new(
            endpoint.client_id.clone(),
            endpoint.host.clone(),
            endpoint.port,
        );
        options
            .set_clean_session(true)
            .set_keep_alive(endpoint.keep_alive)
            .set_max_packet_size(endpoint.max_packet_bytes, endpoint.max_packet_bytes)
            // Never acknowledge: QoS 0 has no acknowledgement, and manual mode
            // keeps a broker that ignores the granted QoS from receiving one.
            .set_manual_acks(true)
            .set_request_channel_capacity(1);
        if let Some((user, password)) = &endpoint.login {
            options.set_credentials(user.clone(), password.clone());
        }
        let (client, mut events) = AsyncClient::new(options, 1);
        client
            .try_subscribe_many(
                filters
                    .iter()
                    .map(|filter| SubscribeFilter::new(filter.clone(), QoS::AtMostOnce)),
            )
            .map_err(|_| Failure::Refused)?;
        let deadline = Instant::now() + endpoint.connect_timeout;
        let mut early = VecDeque::new();
        loop {
            match timeout_at(deadline, events.poll()).await {
                Err(_) => return Err(Failure::Unreachable),
                Ok(Err(error)) => return Err(classify(&error)),
                Ok(Ok(Event::Incoming(Packet::SubAck(ack)))) => {
                    if ack.return_codes.len() != filters.len()
                        || ack
                            .return_codes
                            .iter()
                            .any(|code| matches!(code, SubscribeReasonCode::Failure))
                    {
                        return Err(Failure::Refused);
                    }
                    return Ok(Self {
                        _client: client,
                        events,
                        early,
                    });
                }
                Ok(Ok(Event::Incoming(Packet::Publish(publish)))) => early.push_back(publish),
                Ok(Ok(_)) => {}
            }
        }
    }

    /// Next message before `until`; `None` means the deadline passed quietly.
    /// Keep-alive pings are sent while polling, so poll within the keep-alive.
    pub async fn next(&mut self, until: Instant) -> Result<Option<Publish>, Failure> {
        if let Some(publish) = self.early.pop_front() {
            return Ok(Some(publish));
        }
        loop {
            match timeout_at(until, self.events.poll()).await {
                Err(_) => return Ok(None),
                Ok(Err(_)) => return Err(Failure::Lost),
                Ok(Ok(Event::Incoming(Packet::Publish(publish)))) => return Ok(Some(publish)),
                Ok(Ok(_)) => {}
            }
        }
    }
}
