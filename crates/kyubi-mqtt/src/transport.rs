//! The `KokonoeTransport` implementation over `rumqttc` (ADR 0018).

use kyubi_adapter_contract::operations::{LinkState, PublishObserver};
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;
use std::time::Instant;

use crate::{BrokerAddr, KokonoeTransport, KokonoeTransportError, PublishToken};
use async_trait::async_trait;
use rumqttc::{
    AsyncClient, Event, EventLoop, Incoming, LastWill, MqttOptions, Outgoing, QoS,
    TlsConfiguration, Transport,
};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio::time::timeout;

use crate::builder::{MqttKokonoeTransportBuilder, TlsOptions};

/// Maps MQTT packet ids to [`PublishToken`]s (M6 step 4).
///
/// `AsyncClient::publish` returns no packet id. The event loop assigns ids
/// in request order and reports each as `Outgoing::Publish(pkid)`, so the
/// n-th new pkid belongs to the n-th queued token. A pkid already mapped is
/// a resend after reconnect and keeps its token; a `PUBACK` releases it.
#[derive(Debug, Default)]
pub(crate) struct PkidCorrelator {
    queued: VecDeque<PublishToken>,
    by_pkid: HashMap<u16, PublishToken>,
}

impl PkidCorrelator {
    /// A publish with `token` was handed to the client.
    pub(crate) fn queued(&mut self, token: PublishToken) {
        self.queued.push_back(token);
    }

    /// The client refused the publish with `token` before sending it.
    pub(crate) fn unqueued(&mut self, token: PublishToken) {
        if self.queued.back() == Some(&token) {
            self.queued.pop_back();
        }
    }

    /// The event loop wrote a QoS 1 publish with `pkid`.
    pub(crate) fn outgoing(&mut self, pkid: u16) {
        if pkid == 0 || self.by_pkid.contains_key(&pkid) {
            return;
        }
        if let Some(token) = self.queued.pop_front() {
            self.by_pkid.insert(pkid, token);
        }
    }

    /// The broker acknowledged `pkid`.
    pub(crate) fn puback(&mut self, pkid: u16) -> Option<PublishToken> {
        self.by_pkid.remove(&pkid)
    }
}

/// State shared between the transport and its driver task.
#[derive(Debug, Default)]
struct Shared {
    failure: Option<String>,
    correlator: PkidCorrelator,
    session_present: Option<bool>,
    pending_session: Option<bool>,
    outstanding: usize,
    /// Index in the failover list of the broker last connected to.
    broker: Option<usize>,
    observer: Option<Arc<dyn PublishObserver>>,
    sent: HashMap<PublishToken, Instant>,
    /// Publications received on the subscribed filters, bounded.
    inbound: Option<mpsc::Sender<(String, Vec<u8>)>>,
    /// Received publications dropped because the inbound queue was full.
    inbound_dropped: u64,
}

type SharedState = Arc<Mutex<Shared>>;

fn lock(shared: &SharedState) -> std::sync::MutexGuard<'_, Shared> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Releases an unaccepted handoff when its future is cancelled.
struct PublishReservation {
    shared: SharedState,
    token: PublishToken,
    accepted: bool,
}
impl Drop for PublishReservation {
    fn drop(&mut self) {
        if !self.accepted {
            let mut shared = lock(&self.shared);
            shared.sent.remove(&self.token);
            shared.correlator.unqueued(self.token);
            shared.outstanding -= 1;
        }
    }
}

/// MQTT adapter for [`KokonoeTransport`] (ADR 0014, ADR 0018).
///
/// Built with [`MqttKokonoeTransportBuilder`]. `connect` tries each broker in
/// the configured failover list in order, over TLS where the broker calls
/// for it, moving to the next broker after `failover_after` consecutive
/// failures, and keeps the connection alive with a background task once one
/// accepts; that task rotates through the list the same way when
/// reconnecting.
pub struct MqttKokonoeTransport {
    settings: crate::MqttSettings,
    client_id: String,
    brokers: Vec<BrokerAddr>,
    tls: Option<TlsOptions>,
    keepalive: Duration,
    connect_timeout: Duration,
    failover_after: u32,
    will: Option<(String, Vec<u8>)>,
    will_retain: bool,
    credentials: Option<crate::builder::Credentials>,
    /// Index of the broker to try first.
    current: usize,
    client: Option<AsyncClient>,
    driver: Option<JoinHandle<()>>,
    shared: SharedState,
    acks: Option<mpsc::Receiver<PublishToken>>,
    next_token: u64,
    subscriptions: Vec<String>,
    inbound: Option<mpsc::Receiver<(String, Vec<u8>)>>,
}

impl MqttKokonoeTransport {
    /// Adds optional nonblocking session/PUBACK measurements; no payloads or credentials leave the adapter.
    pub fn with_observer(self, observer: Arc<dyn PublishObserver>) -> Self {
        lock(&self.shared).observer = Some(observer);
        self
    }

    pub(crate) fn from_builder(builder: MqttKokonoeTransportBuilder) -> Self {
        Self {
            settings: builder.settings,
            client_id: builder.client_id,
            brokers: builder.brokers,
            tls: builder.tls,
            keepalive: builder.keepalive,
            connect_timeout: builder.connect_timeout,
            failover_after: builder.failover_after,
            will: None,
            will_retain: builder.will_retain,
            credentials: builder.credentials,
            current: 0,
            client: None,
            driver: None,
            shared: SharedState::default(),
            acks: None,
            next_token: 0,
            subscriptions: Vec::new(),
            inbound: None,
        }
    }

    /// Whether `connect` has established a session.
    pub fn is_connected(&self) -> bool {
        self.client.is_some()
            && self
                .driver
                .as_ref()
                .is_some_and(|driver| !driver.is_finished())
    }

    /// The broker last connected to, if any.
    pub fn connected_broker(&self) -> Option<&BrokerAddr> {
        lock(&self.shared).broker.and_then(|i| self.brokers.get(i))
    }

    fn mqtt_options(&self, broker: &BrokerAddr) -> Result<MqttOptions, KokonoeTransportError> {
        let mut options = MqttOptions::new(self.client_id.clone(), broker.host(), broker.port());
        options.set_keep_alive(self.keepalive);
        options.set_clean_session(self.settings.clean_session);
        options.set_inflight(u16::try_from(self.settings.inflight_limit).map_err(|_| {
            KokonoeTransportError::InvalidConfig("MQTT in-flight limit exceeds packet ID space")
        })?);
        options.set_max_packet_size(
            usize::try_from(self.settings.incoming_packet_bytes).map_err(|_| {
                KokonoeTransportError::InvalidConfig(
                    "Incoming MQTT budget exceeds platform capacity",
                )
            })?,
            usize::try_from(self.settings.outgoing_packet_bytes).map_err(|_| {
                KokonoeTransportError::InvalidConfig(
                    "Outgoing MQTT budget exceeds platform capacity",
                )
            })?,
        );
        options.set_pending_throttle(Duration::from_millis(self.settings.pending_throttle_ms));
        if let Some(c) = &self.credentials {
            options.set_credentials(c.username(), c.password());
        }
        if let Some((topic, payload)) = &self.will {
            options.set_last_will(LastWill::new(
                topic.clone(),
                payload.clone(),
                QoS::AtLeastOnce,
                self.will_retain,
            ));
        }

        if broker.tls() {
            let tls = self.tls.as_ref().ok_or_else(|| {
                KokonoeTransportError::Tls(
                    format!("broker {broker} is configured for TLS but no TLS material is set")
                        .into(),
                )
            })?;
            let config = tls
                .client_config()
                .map_err(|cause| KokonoeTransportError::Tls(cause.into()))?;
            options.set_transport(Transport::Tls(TlsConfiguration::Rustls(config)));
        }

        Ok(options)
    }
}

#[async_trait]
impl KokonoeTransport for MqttKokonoeTransport {
    fn failure_reason(&self) -> Option<String> {
        lock(&self.shared).failure.clone()
    }
    async fn connect(&mut self) -> Result<(), KokonoeTransportError> {
        if self.is_connected() {
            return Ok(());
        }
        if let Some(driver) = self.driver.take() {
            driver.abort();
        }
        self.client = None;
        self.acks = None;
        {
            let mut shared = lock(&self.shared);
            shared.correlator = PkidCorrelator::default();
            shared.outstanding = 0;
            shared.sent.clear();
            shared.pending_session = None;
        }

        if let Some(observer) = &lock(&self.shared).observer {
            observer.link(LinkState::Connecting);
        }
        if self.brokers.is_empty() {
            return Err(KokonoeTransportError::NoBrokers);
        }

        // Every usable broker, in failover order starting at `current`.
        let n = self.brokers.len();
        let mut candidates = Vec::with_capacity(n);
        let mut cause = None;
        for step in 0..n {
            let index = (self.current + step) % n;
            let broker = &self.brokers[index];
            match self.mqtt_options(broker) {
                Ok(options) => candidates.push((index, options)),
                Err(err) => {
                    cause = Some(format!("{broker}: {err}"));
                    tracing::warn!(%broker, error = %err, "skipping broker");
                }
            }
        }

        for at in 0..candidates.len() {
            let (index, options) = candidates[at].clone();
            let broker = &self.brokers[index];
            for attempt in 1..=self.failover_after {
                let (client, mut eventloop) = AsyncClient::new(
                    options.clone(),
                    usize::try_from(self.settings.request_capacity).map_err(|_| {
                        KokonoeTransportError::InvalidConfig(
                            "MQTT request budget exceeds platform capacity",
                        )
                    })?,
                );
                eventloop
                    .network_options
                    .set_connection_timeout(self.settings.network_timeout_s);
                eventloop
                    .network_options
                    .set_tcp_nodelay(self.settings.tcp_nodelay);
                if self.settings.tcp_send_buffer_bytes != 0 {
                    eventloop.network_options.set_tcp_send_buffer_size(
                        u32::try_from(self.settings.tcp_send_buffer_bytes).map_err(|_| {
                            KokonoeTransportError::InvalidConfig(
                                "TCP send buffer exceeds platform capacity",
                            )
                        })?,
                    );
                }
                if self.settings.tcp_recv_buffer_bytes != 0 {
                    eventloop.network_options.set_tcp_recv_buffer_size(
                        u32::try_from(self.settings.tcp_recv_buffer_bytes).map_err(|_| {
                            KokonoeTransportError::InvalidConfig(
                                "TCP receive buffer exceeds platform capacity",
                            )
                        })?,
                    );
                }
                match timeout(self.connect_timeout, eventloop.poll()).await {
                    Ok(Ok(Event::Incoming(Incoming::ConnAck(ack)))) => {
                        tracing::info!(%broker, session_present = ack.session_present, "kokonoe transport connected");
                        if let Some(observer) = &lock(&self.shared).observer {
                            observer.broker(&broker.to_string());
                            observer.link(LinkState::Up);
                        }
                        self.current = index;
                        let observer = lock(&self.shared).observer.clone();
                        self.shared = SharedState::default();
                        lock(&self.shared).observer = observer;
                        {
                            let mut shared = lock(&self.shared);
                            shared.failure = None;
                            shared.session_present = Some(ack.session_present);
                            shared.pending_session =
                                Some(shared.pending_session.unwrap_or(true) && ack.session_present);
                            if let Some(observer) = &shared.observer {
                                observer.link(LinkState::Up);
                            }
                            shared.broker = Some(index);
                        }
                        let (tx, rx) = mpsc::channel(self.settings.ack_capacity as usize);
                        lock(&self.shared).pending_session = Some(ack.session_present);
                        // Received publications share the request handoff's bound.
                        let (inbound_tx, inbound_rx) =
                            mpsc::channel(self.settings.request_capacity as usize);
                        lock(&self.shared).inbound =
                            (!self.subscriptions.is_empty()).then_some(inbound_tx);
                        self.inbound = Some(inbound_rx);
                        for filter in &self.subscriptions {
                            if let Err(err) = client.try_subscribe(filter.clone(), QoS::AtLeastOnce)
                            {
                                tracing::warn!(error = %err, "kokonoe transport could not subscribe");
                                return Err(KokonoeTransportError::Connection(format!(
                                    "{broker}: subscribe refused"
                                )));
                            }
                        }
                        self.client = Some(client);
                        self.acks = Some(rx);
                        self.driver = Some(spawn_driver(
                            eventloop,
                            self.shared.clone(),
                            tx,
                            self.settings,
                            Failover {
                                candidates,
                                at,
                                after: self.failover_after,
                            },
                        ));
                        return Ok(());
                    }
                    Ok(Ok(other)) => {
                        cause = Some(format!("{broker}: unexpected initial broker response"));
                        tracing::warn!(%broker, attempt, event = ?other, "unexpected first event");
                    }
                    Ok(Err(err)) => {
                        cause = Some(format!("{broker}: {err}"));
                        tracing::warn!(%broker, attempt, error = %err, "broker refused connection");
                    }
                    Err(_elapsed) => {
                        cause = Some(format!("{broker}: connection deadline elapsed"));
                        tracing::warn!(%broker, attempt, "broker connect timed out");
                    }
                }
            }
            tracing::warn!(%broker, attempts = self.failover_after, "moving to the next broker");
        }

        if let Some(observer) = &lock(&self.shared).observer {
            observer.link(LinkState::Down);
        }
        Err(cause.map_or(
            KokonoeTransportError::AllBrokersUnreachable,
            KokonoeTransportError::Connection,
        ))
    }

    fn set_will(&mut self, topic: &str, payload: Vec<u8>) {
        self.will = Some((topic.to_owned(), payload));
    }

    fn set_subscriptions(&mut self, filters: Vec<String>) {
        self.subscriptions = filters;
    }

    fn try_next_message(&mut self) -> Option<(String, Vec<u8>)> {
        self.inbound.as_mut()?.try_recv().ok()
    }

    fn try_next_session(&mut self) -> Option<bool> {
        lock(&self.shared).pending_session.take()
    }

    async fn disconnect(&mut self) -> Result<(), KokonoeTransportError> {
        {
            let mut shared = lock(&self.shared);
            shared.sent.clear();
            if let Some(observer) = &shared.observer {
                observer.link(LinkState::Closed);
            }
        }
        self.acks = None;
        {
            let mut shared = lock(&self.shared);
            shared.pending_session = None;
            shared.correlator = PkidCorrelator::default();
            shared.outstanding = 0;
        }
        if let Some(client) = self.client.take() {
            client
                .disconnect()
                .await
                .map_err(|err| KokonoeTransportError::Disconnect(Box::new(err)))?;
        }
        if let Some(mut driver) = self.driver.take() {
            // `client.disconnect()` only queues the request: the driver must
            // poll once more to write DISCONNECT. Aborting at once could drop
            // the socket first, and the broker would then fire the will.
            if timeout(
                Duration::from_millis(self.settings.disconnect_flush_ms),
                &mut driver,
            )
            .await
            .is_err()
            {
                driver.abort();
            }
        }
        Ok(())
    }

    async fn publish(
        &mut self,
        topic: &str,
        payload: Vec<u8>,
        retain: bool,
    ) -> Result<PublishToken, KokonoeTransportError> {
        let client = self
            .client
            .as_ref()
            .ok_or(KokonoeTransportError::NotConnected)?;
        let token = PublishToken(self.next_token);
        self.next_token =
            self.next_token
                .checked_add(1)
                .ok_or(KokonoeTransportError::InvalidConfig(
                    "Publish token space exhausted; recreate transport",
                ))?;
        if !rumqttc::valid_topic(topic) {
            return Err(KokonoeTransportError::InvalidConfig(
                "Invalid MQTT publish topic",
            ));
        }
        let deadline = Instant::now()
            .checked_add(Duration::from_millis(self.settings.ack_timeout_ms))
            .ok_or(KokonoeTransportError::InvalidConfig(
                "Invalid MQTT request deadline",
            ))?;
        let mut payload = payload;
        loop {
            if Instant::now() >= deadline {
                return Err(KokonoeTransportError::Publish(Box::new(
                    std::io::Error::new(
                        std::io::ErrorKind::WouldBlock,
                        "MQTT request capacity deadline reached; retry without advancing delivery",
                    ),
                )));
            }
            {
                let mut shared = lock(&self.shared);
                if shared.outstanding >= self.settings.ack_capacity as usize {
                    return Err(KokonoeTransportError::Publish(Box::new(
                        std::io::Error::new(
                            std::io::ErrorKind::WouldBlock,
                            "MQTT acknowledgement budget exhausted; consume acknowledgements before publishing",
                        ),
                    )));
                }
                shared.outstanding += 1;
                // Observation storage has its own hard cap; dropped timing never blocks publication.
                if shared.observer.is_some()
                    && shared.sent.len()
                        < usize::try_from(self.settings.measurement_capacity).map_err(|_| {
                            KokonoeTransportError::InvalidConfig(
                                "MQTT measurement budget exceeds platform capacity",
                            )
                        })?
                {
                    shared.sent.insert(token, Instant::now());
                }
                shared.correlator.queued(token);
            }
            let mut reservation = PublishReservation {
                shared: self.shared.clone(),
                token,
                accepted: false,
            };
            match client.try_publish(topic, QoS::AtLeastOnce, retain, payload) {
                Ok(()) => {
                    reservation.accepted = true;
                    return Ok(token);
                }
                Err(error) => {
                    drop(reservation);
                    if self
                        .driver
                        .as_ref()
                        .is_none_or(|driver| driver.is_finished())
                    {
                        return Err(KokonoeTransportError::Publish(Box::new(error)));
                    }
                    let rumqttc::ClientError::TryRequest(rumqttc::Request::Publish(request)) =
                        error
                    else {
                        return Err(KokonoeTransportError::Publish(Box::new(error)));
                    };
                    payload = request.payload.to_vec();
                    let left = deadline.saturating_duration_since(Instant::now());
                    // Wait only while no request was accepted. Cancellation cannot
                    // detach a pending SDK send from its correlation token.
                    tokio::time::sleep(left.min(Duration::from_millis(self.settings.poll_ms)))
                        .await;
                }
            }
        }
    }

    fn try_next_ack(&mut self) -> Option<PublishToken> {
        let token = self.acks.as_mut()?.try_recv().ok()?;
        lock(&self.shared).outstanding -= 1;
        Some(token)
    }

    async fn next_ack(&mut self) -> Option<PublishToken> {
        let token = self.acks.as_mut()?.recv().await?;
        lock(&self.shared).outstanding -= 1;
        Some(token)
    }

    fn session_present(&self) -> Option<bool> {
        lock(&self.shared).session_present
    }
}

/// The driver's failover state: usable brokers in order, the one in use,
/// and the consecutive failures before moving on.
impl Drop for MqttKokonoeTransport {
    fn drop(&mut self) {
        if let Some(driver) = self.driver.take() {
            driver.abort();
        }
        if self.client.is_some()
            && let Some(observer) = &lock(&self.shared).observer
        {
            observer.link(LinkState::Closed);
        }
    }
}

struct Failover {
    candidates: Vec<(usize, MqttOptions)>,
    at: usize,
    after: u32,
}

/// Keeps polling the event loop until the DISCONNECT is written (or `disconnect`
/// aborts this task):
/// pings, acknowledgements, and reconnects after a drop (`rumqttc` resends
/// unacknowledged publishes with their pkids). After `after` consecutive
/// failures it moves to the next broker. Forwards each `PUBACK` as its
/// token through the admitted acknowledgement budget. Session notifications
/// coalesce into one obligation; a lost session remains visible until consumed.
fn spawn_driver(
    mut eventloop: EventLoop,
    shared: SharedState,
    acks: mpsc::Sender<PublishToken>,
    settings: crate::MqttSettings,
    mut failover: Failover,
) -> JoinHandle<()> {
    tokio::spawn(async move {
        let mut failures = 0u32;
        // The shared reconnect waits; the declared policy is one constant wait.
        let delay = Duration::from_millis(settings.reconnect_delay_ms);
        let mut backoff = kyubi_retry::Backoff::doubling(delay, delay, kyubi_retry::Jitter::NONE);
        loop {
            // rumqttc clears pending retransmissions AND requests drained by clean()
            // when the broker has no session. Requests admitted while reconnecting
            // remain in the request channel and must keep their FIFO tokens.
            let pending_publishes = eventloop
                .pending
                .iter()
                .filter(|request| matches!(request, rumqttc::Request::Publish(_)))
                .count();
            // A failed network flush can leave valid SDK events buffered while
            // network=None. Correlate the old epoch before a new CONNACK can
            // discard its pending packets and introduce new-session tokens.
            let event = match eventloop.state.events.pop_front() {
                Some(buffered) => Ok(buffered),
                None => eventloop.poll().await,
            };
            match event {
                Ok(Event::Outgoing(Outgoing::Disconnect)) => return,
                Ok(Event::Outgoing(Outgoing::Publish(pkid))) => {
                    lock(&shared).correlator.outgoing(pkid);
                }
                Ok(Event::Incoming(Incoming::PubAck(ack))) => {
                    let (token, measurement, observer) = {
                        let mut shared = lock(&shared);
                        let token = shared.correlator.puback(ack.pkid);
                        let measurement = token
                            .and_then(|token| shared.sent.remove(&token))
                            .map(|at| at.elapsed());
                        (token, measurement, shared.observer.clone())
                    };
                    if let (Some(elapsed), Some(observer)) = (measurement, observer) {
                        observer.acknowledged(elapsed);
                    }
                    if let Some(token) = token {
                        match acks.try_send(token) {
                            Ok(()) | Err(mpsc::error::TrySendError::Closed(_)) => {}
                            Err(mpsc::error::TrySendError::Full(_)) => {
                                // Reservations include acknowledgements awaiting consumption.
                                tracing::error!(
                                    "MQTT acknowledgement budget invariant failed; replay from persisted position required"
                                );
                                return;
                            }
                        }
                    }
                }
                Ok(Event::Incoming(Incoming::Publish(publish))) => {
                    let mut shared = lock(&shared);
                    if let Some(inbound) = &shared.inbound {
                        let message = (publish.topic.clone(), publish.payload.to_vec());
                        if let Err(mpsc::error::TrySendError::Full(_)) = inbound.try_send(message) {
                            shared.inbound_dropped += 1;
                            if shared.inbound_dropped.is_power_of_two() {
                                tracing::warn!(
                                    dropped = shared.inbound_dropped,
                                    "kokonoe transport inbound queue full; received messages dropped"
                                );
                            }
                        }
                    }
                }
                Ok(Event::Incoming(Incoming::ConnAck(ack))) => {
                    failures = 0;
                    backoff.reset();
                    tracing::info!(
                        session_present = ack.session_present,
                        "kokonoe transport reconnected"
                    );
                    let mut shared = lock(&shared);
                    shared.session_present = Some(ack.session_present);
                    shared.pending_session =
                        Some(shared.pending_session.unwrap_or(true) && ack.session_present);
                    if let Some(observer) = &shared.observer {
                        let (host, port) = eventloop.mqtt_options.broker_address();
                        let tls = matches!(eventloop.mqtt_options.transport(), Transport::Tls(_));
                        if let Ok(broker) = BrokerAddr::new(host, port, tls) {
                            observer.broker(&broker.to_string());
                        }
                        observer.link(LinkState::Up);
                    }
                    shared.broker = Some(failover.candidates[failover.at].0);
                    if !ack.session_present {
                        let mut abandoned = shared
                            .correlator
                            .by_pkid
                            .drain()
                            .map(|(_, token)| token)
                            .collect::<Vec<_>>();
                        let queued_discarded = pending_publishes.saturating_sub(abandoned.len());
                        abandoned.extend(
                            (0..queued_discarded)
                                .filter_map(|_| shared.correlator.queued.pop_front()),
                        );
                        shared.outstanding = shared.outstanding.saturating_sub(abandoned.len());
                        for token in abandoned {
                            shared.sent.remove(&token);
                        }
                    }
                }
                Ok(_) => {}
                Err(err) => {
                    lock(&shared).failure = Some(err.to_string());
                    if let Some(observer) = &lock(&shared).observer {
                        observer.link(LinkState::Down);
                    }
                    failures = failures.saturating_add(1);
                    tracing::warn!(error = %err, failures, "kokonoe transport connection lost, reconnecting");
                    if failures >= failover.after && failover.candidates.len() > 1 {
                        failover.at = (failover.at + 1) % failover.candidates.len();
                        eventloop.mqtt_options = failover.candidates[failover.at].1.clone();
                        failures = 0;
                        tracing::warn!(
                            broker = failover.candidates[failover.at].0,
                            "kokonoe transport moving to the next broker"
                        );
                    }
                    tokio::time::sleep(backoff.next_delay()).await;
                }
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;

    use crate::BrokerAddr;

    use super::*;
    use crate::builder::MqttKokonoeTransportBuilder;

    #[test]
    fn correlator_maps_new_pkids_to_tokens_in_publish_order() {
        let mut c = PkidCorrelator::default();
        c.queued(PublishToken(10));
        c.queued(PublishToken(11));
        c.outgoing(7);
        c.outgoing(8);
        // Acks may arrive in any order.
        assert_eq!(c.puback(8), Some(PublishToken(11)));
        assert_eq!(c.puback(7), Some(PublishToken(10)));
        assert_eq!(c.puback(7), None, "an ack is delivered once");
    }

    #[test]
    fn correlator_keeps_the_token_of_a_resent_pkid() {
        let mut c = PkidCorrelator::default();
        c.queued(PublishToken(1));
        c.queued(PublishToken(2));
        c.outgoing(1);
        // Reconnect: pkid 1 is resent, then the next new publish goes out.
        c.outgoing(1);
        c.outgoing(2);
        assert_eq!(c.puback(1), Some(PublishToken(1)));
        assert_eq!(c.puback(2), Some(PublishToken(2)));
    }

    #[test]
    fn correlator_drops_a_refused_publish_and_reuses_released_pkids() {
        let mut c = PkidCorrelator::default();
        c.queued(PublishToken(1));
        c.unqueued(PublishToken(1));
        c.queued(PublishToken(2));
        c.outgoing(5);
        assert_eq!(c.puback(5), Some(PublishToken(2)));
        c.queued(PublishToken(3));
        c.outgoing(5);
        assert_eq!(c.puback(5), Some(PublishToken(3)));
    }

    #[tokio::test]
    async fn admitted_budget_rejects_without_handoff_and_cancel_releases_reservation() {
        let mut transport = MqttKokonoeTransportBuilder::new("budget-test")
            .settings(crate::MqttSettings {
                window: 1,
                ack_capacity: 1,
                request_capacity: 1,
                ..Default::default()
            })
            .broker(BrokerAddr::new("127.0.0.1", 1, false).unwrap())
            .build()
            .unwrap();
        let (client, _loop) = AsyncClient::new(MqttOptions::new("fixture", "127.0.0.1", 1), 1);
        transport.client = Some(client.clone());
        transport.driver = Some(tokio::spawn(std::future::pending::<()>()));
        client
            .publish("occupied", QoS::AtLeastOnce, false, vec![])
            .await
            .unwrap();
        assert!(
            timeout(
                Duration::from_millis(20),
                transport.publish("cancelled", vec![], false)
            )
            .await
            .is_err()
        );
        assert_eq!(lock(&transport.shared).outstanding, 0);
        assert!(lock(&transport.shared).correlator.queued.is_empty());
        // Free the fixture's handoff; enqueue one accepted publication.
        drop(_loop);
        transport.driver.take().unwrap().abort();
        transport.client = Some(AsyncClient::new(MqttOptions::new("fixture", "127.0.0.1", 1), 1).0);
        assert!(transport.publish("closed", vec![], false).await.is_err());
        assert_eq!(lock(&transport.shared).outstanding, 0);
        let (client, _loop) = AsyncClient::new(MqttOptions::new("fixture", "127.0.0.1", 1), 1);
        transport.client = Some(client);
        transport.publish("one", vec![], false).await.unwrap();
        assert!(transport.publish("refused", vec![], false).await.is_err());
        let shared = lock(&transport.shared);
        assert_eq!(shared.outstanding, 1);
        assert_eq!(shared.correlator.queued.len(), 1);
    }

    #[tokio::test]
    async fn cancellation_after_client_capacity_opens_cannot_leave_an_untracked_request() {
        let mut transport = MqttKokonoeTransportBuilder::new("cancel-handoff")
            .broker(BrokerAddr::new("127.0.0.1", 1, false).unwrap())
            .build()
            .unwrap();
        let (client, mut eventloop) =
            AsyncClient::new(MqttOptions::new("fixture", "127.0.0.1", 1), 1);
        client
            .publish("occupied", QoS::AtLeastOnce, false, vec![])
            .await
            .unwrap();
        transport.client = Some(client);
        transport.driver = Some(tokio::spawn(std::future::pending::<()>()));
        let mut request = Box::pin(transport.publish("cancelled", vec![], false));
        std::future::poll_fn(|cx| {
            assert!(std::future::Future::poll(request.as_mut(), cx).is_pending());
            std::task::Poll::Ready(())
        })
        .await;
        // The real pinned SDK drains the request channel on a network error.
        // Capacity can accept a blocked send before its caller is polled again.
        eventloop.clean();
        eventloop.clean(); // A second drain accepts a blocked sender without polling its caller.
        drop(request);
        assert!(
            eventloop.pending.iter().all(|request| !matches!(request,
            rumqttc::Request::Publish(publish) if publish.topic == "cancelled")),
            "cancelled handoff was accepted without a surviving correlation token"
        );
        assert_eq!(lock(&transport.shared).outstanding, 0);
        assert!(lock(&transport.shared).correlator.queued.is_empty());
    }

    #[tokio::test]
    async fn a_request_queue_smaller_than_the_window_drains_without_an_async_send_hook() {
        let (port, connect) = responder(false).await;
        let mut transport = MqttKokonoeTransportBuilder::new("small-request-queue")
            .settings(crate::MqttSettings {
                window: 3,
                ack_capacity: 3,
                request_capacity: 1,
                poll_ms: 2,
                ..Default::default()
            })
            .broker(BrokerAddr::new("127.0.0.1", port, false).unwrap())
            .build()
            .unwrap();
        transport.connect().await.unwrap();
        connect.await.unwrap();
        timeout(Duration::from_secs(1), async {
            for _ in 0..3 {
                transport.publish("test", vec![1], false).await.unwrap();
            }
        })
        .await
        .unwrap();
        assert_eq!(lock(&transport.shared).outstanding, 3);
        assert!(
            transport
                .publish("over-budget", vec![], false)
                .await
                .is_err()
        );
        transport.disconnect().await.unwrap();
    }

    #[tokio::test]
    async fn buffered_sdk_acknowledgements_are_correlated_before_reconnecting() {
        let options = MqttOptions::new("buffered-ack", "127.0.0.1", dead_port());
        let mut eventloop = EventLoop::new(options.clone(), 1);
        // A flush/read error may leave already-produced SDK events buffered
        // while clean() has set network=None. Consume these in the old epoch.
        eventloop
            .state
            .events
            .push_back(Event::Outgoing(Outgoing::Publish(7)));
        eventloop
            .state
            .events
            .push_back(Event::Incoming(Incoming::PubAck(rumqttc::PubAck::new(7))));
        let shared = SharedState::default();
        lock(&shared).correlator.queued(PublishToken(4));
        lock(&shared).outstanding = 1;
        let (acks, mut received) = mpsc::channel(1);
        let driver = spawn_driver(
            eventloop,
            shared.clone(),
            acks,
            Default::default(),
            Failover {
                candidates: vec![(0, options)],
                at: 0,
                after: 1,
            },
        );
        let ack = timeout(Duration::from_millis(200), received.recv()).await;
        driver.abort();
        assert_eq!(
            ack.unwrap(),
            Some(PublishToken(4)),
            "buffered events must not wait for a new CONNACK or consume tokens from the new session"
        );
        assert!(lock(&shared).correlator.queued.is_empty());
        assert!(lock(&shared).correlator.by_pkid.is_empty());
    }

    #[tokio::test]
    async fn repeated_live_connect_keeps_one_driver_and_one_broker_session() {
        let (port, connect) = responder(false).await;
        let mut transport = MqttKokonoeTransportBuilder::new("single-driver")
            .broker(BrokerAddr::new("127.0.0.1", port, false).unwrap())
            .build()
            .unwrap();
        transport.connect().await.unwrap();
        connect.await.unwrap();
        let driver = transport.driver.as_ref().unwrap().id();
        timeout(Duration::from_millis(100), transport.connect())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(transport.driver.as_ref().unwrap().id(), driver);
        transport.disconnect().await.unwrap();
        assert!(!transport.is_connected());
    }

    #[tokio::test]
    async fn publish_before_connect_is_refused() {
        let mut transport = MqttKokonoeTransportBuilder::new("edge-1")
            .broker(BrokerAddr::new("127.0.0.1", 1, false).unwrap())
            .build()
            .unwrap();
        let err = transport.publish("t", vec![], true).await.unwrap_err();
        assert!(matches!(err, KokonoeTransportError::NotConnected));
        assert_eq!(transport.session_present(), None);
        assert_eq!(transport.try_next_ack(), None);
    }

    #[tokio::test]
    async fn connect_fails_with_tls_configured_broker_but_no_tls_material() {
        let broker = BrokerAddr::new("localhost", 8883, true).unwrap();
        let mut transport = MqttKokonoeTransportBuilder::new("edge-1")
            .broker(broker)
            .connect_timeout(Duration::from_millis(200))
            .build()
            .unwrap();

        let err = transport.connect().await.unwrap_err();
        assert!(matches!(err, KokonoeTransportError::Connection(_)));
        assert!(!transport.is_connected());
    }

    #[tokio::test]
    async fn connect_fails_over_to_the_next_broker_after_a_refused_connection() {
        // A bound-then-dropped listener's port refuses connections immediately,
        // simulating a broker that is down.
        let down = TcpListener::bind("127.0.0.1:0").unwrap();
        let down_port = down.local_addr().unwrap().port();
        drop(down);

        // Nothing listens on this second port either, so the whole list is
        // unreachable, but both are tried (exercises the failover loop).
        let also_down = TcpListener::bind("127.0.0.1:0").unwrap();
        let also_down_port = also_down.local_addr().unwrap().port();
        drop(also_down);

        let mut transport = MqttKokonoeTransportBuilder::new("edge-1")
            .broker(BrokerAddr::new("127.0.0.1", down_port, false).unwrap())
            .broker(BrokerAddr::new("127.0.0.1", also_down_port, false).unwrap())
            .connect_timeout(Duration::from_millis(500))
            .build()
            .unwrap();

        let err = transport.connect().await.unwrap_err();
        assert!(matches!(err, KokonoeTransportError::Connection(_)));
        assert!(!transport.is_connected());
    }

    #[tokio::test]
    async fn connect_succeeds_against_a_minimal_connack_responder() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        listener.set_nonblocking(true).unwrap();
        let listener = tokio::net::TcpListener::from_std(listener).unwrap();

        tokio::spawn(async move {
            if let Ok((mut socket, _)) = listener.accept().await {
                use tokio::io::{AsyncReadExt, AsyncWriteExt};
                let mut buf = [0u8; 256];
                // Read (and discard) the CONNECT packet, then reply CONNACK
                // (accepted, no session present): fixed header 0x20 0x02,
                // then flags 0x00 and return code 0x00.
                let _ = socket.read(&mut buf).await;
                let _ = socket.write_all(&[0x20, 0x02, 0x00, 0x00]).await;
                // Keep the socket open so the driver task has something to poll.
                let mut sink = [0u8; 64];
                loop {
                    match socket.read(&mut sink).await {
                        Ok(0) | Err(_) => break,
                        Ok(_) => {}
                    }
                }
            }
        });

        let mut transport = MqttKokonoeTransportBuilder::new("edge-1")
            .broker(BrokerAddr::new(addr.ip().to_string(), addr.port(), false).unwrap())
            .connect_timeout(Duration::from_secs(2))
            .build()
            .unwrap();

        transport.connect().await.unwrap();
        assert!(transport.is_connected());

        transport.disconnect().await.unwrap();
        assert!(!transport.is_connected());
    }

    /// A broker that accepts, reads what the client sends (CONNECT, then the
    /// SUBSCRIBEs), then sends `count` QoS 0 publications on `topic`.
    async fn commanding(
        count: usize,
        topic: &'static str,
    ) -> (u16, tokio::sync::mpsc::Receiver<Vec<u8>>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let (tx, rx) = tokio::sync::mpsc::channel(16);
        tokio::spawn(async move {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            let mut buf = vec![0u8; 512];
            let _ = socket.read(&mut buf).await;
            let _ = socket.write_all(&[0x20, 0x02, 0x00, 0x00]).await;
            // The subscriptions follow the CONNACK.
            let mut seen = Vec::new();
            while !seen.windows(topic.len()).any(|w| w == topic.as_bytes()) {
                let n = socket.read(&mut buf).await.unwrap_or(0);
                if n == 0 {
                    return;
                }
                seen.extend_from_slice(&buf[..n]);
            }
            let _ = tx.send(seen).await;
            let payload = b"rebirth";
            let mut publish = vec![0x30, u8::try_from(2 + topic.len() + payload.len()).unwrap()];
            publish.extend_from_slice(&u16::try_from(topic.len()).unwrap().to_be_bytes());
            publish.extend_from_slice(topic.as_bytes());
            publish.extend_from_slice(payload);
            for _ in 0..count {
                if socket.write_all(&publish).await.is_err() {
                    return;
                }
            }
            let mut sink = [0u8; 64];
            while let Ok(n) = socket.read(&mut sink).await {
                if n == 0 {
                    break;
                }
            }
        });
        (port, rx)
    }

    #[tokio::test]
    async fn subscriptions_are_made_on_connect_and_received_messages_are_bounded() {
        let topic = "spBv1.0/g/NCMD/n";
        let (port, mut subscribed) = commanding(500, topic).await;
        let mut transport = MqttKokonoeTransportBuilder::new("edge-1")
            .broker(BrokerAddr::new("127.0.0.1", port, false).unwrap())
            .connect_timeout(Duration::from_secs(2))
            .build()
            .unwrap();
        assert!(transport.try_next_message().is_none());
        transport.set_subscriptions(vec![topic.into()]);
        transport.connect().await.unwrap();
        let sent = timeout(Duration::from_secs(2), subscribed.recv())
            .await
            .unwrap()
            .unwrap();
        assert!(sent.contains(&0x82), "a SUBSCRIBE packet was sent");
        // A flood of 500 is held to the request budget; nothing blocks or crashes.
        tokio::time::sleep(Duration::from_millis(300)).await;
        let mut got = 0;
        while let Some((t, payload)) = transport.try_next_message() {
            assert_eq!(
                (t.as_str(), payload.as_slice()),
                (topic, b"rebirth".as_slice())
            );
            got += 1;
        }
        let budget = usize::try_from(crate::DEFAULT_SETTINGS.request_capacity).unwrap();
        assert!(
            (1..=budget).contains(&got),
            "{got} of 500 kept, budget {budget}"
        );
        assert!(lock(&transport.shared).inbound_dropped > 0);
        transport.disconnect().await.unwrap();
    }

    /// Accepts one connection, sends the CONNECT bytes back on the channel,
    /// replies CONNACK with `session_present`, then holds the socket open.
    async fn responder(session_present: bool) -> (u16, tokio::sync::oneshot::Receiver<Vec<u8>>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let (tx, rx) = tokio::sync::oneshot::channel();
        tokio::spawn(async move {
            if let Ok((mut socket, _)) = listener.accept().await {
                let mut buf = vec![0u8; 512];
                let n = socket.read(&mut buf).await.unwrap_or(0);
                buf.truncate(n);
                let _ = tx.send(buf);
                let _ = socket
                    .write_all(&[0x20, 0x02, u8::from(session_present), 0x00])
                    .await;
                let mut sink = [0u8; 64];
                while let Ok(n) = socket.read(&mut sink).await {
                    if n == 0 {
                        break;
                    }
                }
            }
        });
        (port, rx)
    }

    fn dead_port() -> u16 {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    }

    #[tokio::test]
    async fn rotates_to_the_next_broker_after_n_consecutive_failures() {
        let dead = dead_port();
        let (live, _connect) = responder(false).await;
        let second = BrokerAddr::new("127.0.0.1", live, false).unwrap();
        let mut transport = MqttKokonoeTransportBuilder::new("edge-1")
            .broker(BrokerAddr::new("127.0.0.1", dead, false).unwrap())
            .broker(second.clone())
            .failover_after(2)
            .connect_timeout(Duration::from_secs(2))
            .build()
            .unwrap();
        transport.connect().await.unwrap();
        assert_eq!(transport.connected_broker(), Some(&second));
        transport.disconnect().await.unwrap();
    }

    /// A broker that accepts one connection, replies CONNACK, then on `kill`
    /// drops the socket and stops listening (the broker "goes away").
    async fn mortal_broker() -> (u16, tokio::sync::oneshot::Sender<()>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let (kill, killed) = tokio::sync::oneshot::channel();
        tokio::spawn(async move {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            let mut buf = vec![0u8; 512];
            let _ = socket.read(&mut buf).await;
            let _ = socket.write_all(&[0x20, 0x02, 0x01, 0x00]).await;
            let _ = killed.await;
            drop(socket);
            drop(listener);
        });
        (port, kill)
    }

    #[tokio::test]
    async fn reconnects_to_the_next_broker_when_the_connected_one_goes_away() {
        let wait = Duration::from_secs(15);
        let (a_port, kill_a) = mortal_broker().await;
        let (b_port, b_connect) = responder(false).await;
        let a = BrokerAddr::new("127.0.0.1", a_port, false).unwrap();
        let b = BrokerAddr::new("127.0.0.1", b_port, false).unwrap();
        let mut transport = MqttKokonoeTransportBuilder::new("edge-1")
            .broker(a.clone())
            .broker(b.clone())
            .failover_after(2)
            .connect_timeout(Duration::from_secs(2))
            .build()
            .unwrap();
        transport.connect().await.unwrap();
        assert_eq!(transport.connected_broker(), Some(&a));
        assert_eq!(transport.try_next_session(), Some(true));

        // A goes away; the driver fails twice against A, then rotates to B.
        kill_a.send(()).unwrap();
        timeout(wait, b_connect).await.unwrap().unwrap();
        // B's CONNACK is on its way: yield until the driver has reported it.
        let session = timeout(wait, async {
            loop {
                if let Some(present) = transport.try_next_session() {
                    break present;
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        assert!(!session, "B has no session of ours");
        assert_eq!(transport.connected_broker(), Some(&b));
        assert_eq!(transport.session_present(), Some(false));
        assert!(transport.publish("t", vec![], false).await.is_ok());
        transport.disconnect().await.unwrap();
    }

    #[tokio::test]
    async fn a_clean_disconnect_sends_disconnect_so_the_broker_drops_the_will() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        listener.set_nonblocking(true).unwrap();
        let listener = tokio::net::TcpListener::from_std(listener).unwrap();
        let (seen, got) = tokio::sync::oneshot::channel::<bool>();
        tokio::spawn(async move {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            let mut buf = [0u8; 256];
            let _ = socket.read(&mut buf).await;
            let _ = socket.write_all(&[0x20, 0x02, 0x00, 0x00]).await;
            // DISCONNECT is the two bytes 0xE0 0x00; EOF without it is unclean.
            let mut clean = false;
            let mut sink = [0u8; 64];
            while let Ok(n) = socket.read(&mut sink).await {
                if n == 0 {
                    break;
                }
                if sink[..n].windows(2).any(|w| w == [0xE0, 0x00]) {
                    clean = true;
                }
            }
            let _ = seen.send(clean);
        });

        let mut transport = MqttKokonoeTransportBuilder::new("edge-1")
            .broker(BrokerAddr::new(addr.ip().to_string(), addr.port(), false).unwrap())
            .connect_timeout(Duration::from_secs(2))
            .build()
            .unwrap();
        transport.set_will("kokonoe-meta/e/_status", b"offline".to_vec());
        transport.connect().await.unwrap();
        transport.disconnect().await.unwrap();
        let clean = timeout(Duration::from_secs(5), got).await.unwrap().unwrap();
        assert!(
            clean,
            "the broker must see DISCONNECT before the socket closes"
        );
    }

    #[tokio::test]
    async fn the_will_is_registered_retained_at_qos_1_on_connect() {
        let (port, connect) = responder(true).await;
        let mut transport = MqttKokonoeTransportBuilder::new("edge-1")
            .broker(BrokerAddr::new("127.0.0.1", port, false).unwrap())
            .build()
            .unwrap();
        transport.set_will("kokonoe-meta/e/_status", b"offline".to_vec());
        transport.connect().await.unwrap();
        let bytes = connect.await.unwrap();
        // Fixed header (1 byte + 1-byte length here), "\0\x04MQTT", level, flags.
        let flags = bytes[2 + 7];
        assert_eq!(flags & 0b0000_0100, 0b100, "will flag");
        assert_eq!((flags >> 3) & 0b11, 1, "will QoS 1");
        assert_eq!(flags & 0b0010_0000, 0b10_0000, "will retain");
        assert!(
            bytes
                .windows(b"kokonoe-meta/e/_status".len())
                .any(|w| w == b"kokonoe-meta/e/_status")
        );
        // The first connect's session is reported once.
        assert_eq!(transport.try_next_session(), Some(true));
        assert_eq!(transport.try_next_session(), None);
        transport.disconnect().await.unwrap();
    }
    #[derive(Debug, Default)]
    struct Observed(std::sync::Mutex<(Vec<LinkState>, Vec<Duration>)>);
    impl kyubi_adapter_contract::operations::LinkObserver for Observed {
        fn link(&self, state: LinkState) {
            self.0.lock().unwrap().0.push(state);
        }
    }
    impl PublishObserver for Observed {
        fn acknowledged(&self, elapsed: Duration) {
            self.0.lock().unwrap().1.push(elapsed);
        }
    }
    #[tokio::test]
    async fn observer_measures_correlated_puback_and_survives_initial_shared_state_reset() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        async fn packet(socket: &mut tokio::net::TcpStream) -> (u8, Vec<u8>) {
            let header = socket.read_u8().await.unwrap();
            let mut length = 0usize;
            let mut multiplier = 1;
            loop {
                let b = socket.read_u8().await.unwrap();
                length += usize::from(b & 127) * multiplier;
                if b & 128 == 0 {
                    break;
                }
                multiplier *= 128;
                assert!(multiplier <= 128 * 128 * 128);
            }
            assert!(length <= 1024);
            let mut body = vec![0; length];
            socket.read_exact(&mut body).await.unwrap();
            (header, body)
        }
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            assert_eq!(packet(&mut socket).await.0, 0x10);
            socket.write_all(&[0x20, 2, 0, 0]).await.unwrap();
            let (header, body) = packet(&mut socket).await;
            assert_eq!(header & 0xf0, 0x30);
            let topic = usize::from(u16::from_be_bytes([body[0], body[1]]));
            let id = &body[2 + topic..4 + topic];
            tokio::time::sleep(Duration::from_millis(10)).await;
            socket.write_all(&[0x40, 2, id[0], id[1]]).await.unwrap();
            assert_eq!(packet(&mut socket).await.0, 0xe0);
        });
        let observed = Arc::new(Observed::default());
        let mut transport = MqttKokonoeTransportBuilder::new("observed")
            .broker(BrokerAddr::new("127.0.0.1", port, false).unwrap())
            .build()
            .unwrap()
            .with_observer(observed.clone());
        transport.connect().await.unwrap();
        assert!(observed.0.lock().unwrap().1.is_empty());
        let token = transport
            .publish("kokonoe/test", vec![1], false)
            .await
            .unwrap();
        assert_eq!(
            tokio::time::timeout(Duration::from_secs(2), transport.next_ack())
                .await
                .unwrap(),
            Some(token)
        );
        {
            let sample = observed.0.lock().unwrap();
            assert!(sample.0.contains(&LinkState::Up));
            assert_eq!(sample.1.len(), 1);
            assert!(sample.1[0] >= Duration::from_millis(10));
        }
        transport.disconnect().await.unwrap();
        server.await.unwrap();
        assert_eq!(
            observed.0.lock().unwrap().0.last(),
            Some(&LinkState::Closed)
        );
    }
}
