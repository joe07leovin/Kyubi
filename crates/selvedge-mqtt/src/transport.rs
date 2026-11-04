//! The `WeftTransport` implementation over `rumqttc` (ADR 0018).

use selvedge_core::operations::{LinkState, PublishObserver};
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;
use std::time::Instant;

use async_trait::async_trait;
use rumqttc::{
    AsyncClient, Event, EventLoop, Incoming, LastWill, MqttOptions, Outgoing, QoS,
    TlsConfiguration, Transport,
};
use selvedge_core::{BrokerAddr, PublishToken, WeftTransport, WeftTransportError};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio::time::timeout;

use crate::builder::{MqttWeftTransportBuilder, TlsOptions};

/// How long the driver waits before polling again after the connection
/// drops; `rumqttc` reconnects on the next poll and resends what is pending.
const RECONNECT_DELAY: Duration = Duration::from_secs(1);
/// How long `disconnect` waits for the DISCONNECT packet to be written.
const DISCONNECT_FLUSH: Duration = Duration::from_secs(2);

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
    correlator: PkidCorrelator,
    session_present: Option<bool>,
    /// Index in the failover list of the broker last connected to.
    broker: Option<usize>,
    observer: Option<Arc<dyn PublishObserver>>,
    sent: HashMap<PublishToken, Instant>,
}

type SharedState = Arc<Mutex<Shared>>;

fn lock(shared: &SharedState) -> std::sync::MutexGuard<'_, Shared> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

/// MQTT adapter for [`WeftTransport`] (ADR 0014, ADR 0018).
///
/// Built with [`MqttWeftTransportBuilder`]. `connect` tries each broker in
/// the configured failover list in order, over TLS where the broker calls
/// for it, moving to the next broker after `failover_after` consecutive
/// failures, and keeps the connection alive with a background task once one
/// accepts; that task rotates through the list the same way when
/// reconnecting.
pub struct MqttWeftTransport {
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
    acks: Option<mpsc::UnboundedReceiver<PublishToken>>,
    sessions: Option<mpsc::UnboundedReceiver<bool>>,
    next_token: u64,
}

impl MqttWeftTransport {
    /// Adds optional nonblocking session/PUBACK measurements; no payloads or credentials leave the adapter.
    pub fn with_observer(self, observer: Arc<dyn PublishObserver>) -> Self {
        lock(&self.shared).observer = Some(observer);
        self
    }

    pub(crate) fn from_builder(builder: MqttWeftTransportBuilder) -> Self {
        Self {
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
            sessions: None,
            next_token: 0,
        }
    }

    /// Whether `connect` has established a session.
    pub fn is_connected(&self) -> bool {
        self.client.is_some()
    }

    /// The broker last connected to, if any.
    pub fn connected_broker(&self) -> Option<&BrokerAddr> {
        lock(&self.shared).broker.and_then(|i| self.brokers.get(i))
    }

    fn mqtt_options(&self, broker: &BrokerAddr) -> Result<MqttOptions, WeftTransportError> {
        let mut options = MqttOptions::new(self.client_id.clone(), broker.host(), broker.port());
        options.set_keep_alive(self.keepalive);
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
                WeftTransportError::Tls(
                    format!("broker {broker} is configured for TLS but no TLS material is set")
                        .into(),
                )
            })?;
            options.set_transport(Transport::Tls(TlsConfiguration::Simple {
                ca: tls.ca_pem().to_vec(),
                alpn: None,
                client_auth: tls.client_auth_pem().cloned(),
            }));
        }

        Ok(options)
    }
}

#[async_trait]
impl WeftTransport for MqttWeftTransport {
    async fn connect(&mut self) -> Result<(), WeftTransportError> {
        if let Some(observer) = &lock(&self.shared).observer {
            observer.link(LinkState::Connecting);
        }
        if self.brokers.is_empty() {
            return Err(WeftTransportError::NoBrokers);
        }

        // Every usable broker, in failover order starting at `current`.
        let n = self.brokers.len();
        let mut candidates = Vec::with_capacity(n);
        for step in 0..n {
            let index = (self.current + step) % n;
            let broker = &self.brokers[index];
            match self.mqtt_options(broker) {
                Ok(options) => candidates.push((index, options)),
                Err(err) => tracing::warn!(%broker, error = %err, "skipping broker"),
            }
        }

        for at in 0..candidates.len() {
            let (index, options) = candidates[at].clone();
            let broker = &self.brokers[index];
            for attempt in 1..=self.failover_after {
                let (client, mut eventloop) = AsyncClient::new(options.clone(), 64);
                match timeout(self.connect_timeout, eventloop.poll()).await {
                    Ok(Ok(Event::Incoming(Incoming::ConnAck(ack)))) => {
                        tracing::info!(%broker, session_present = ack.session_present, "weft transport connected");
                        if let Some(observer) = &lock(&self.shared).observer {
                            observer.broker(broker);
                            observer.link(LinkState::Up);
                        }
                        self.current = index;
                        let observer = lock(&self.shared).observer.clone();
                        self.shared = SharedState::default();
                        lock(&self.shared).observer = observer;
                        {
                            let mut shared = lock(&self.shared);
                            shared.session_present = Some(ack.session_present);
                            if let Some(observer) = &shared.observer {
                                observer.link(LinkState::Up);
                            }
                            shared.broker = Some(index);
                        }
                        let (tx, rx) = mpsc::unbounded_channel();
                        let (stx, srx) = mpsc::unbounded_channel();
                        let _ = stx.send(ack.session_present);
                        self.client = Some(client);
                        self.acks = Some(rx);
                        self.sessions = Some(srx);
                        self.driver = Some(spawn_driver(
                            eventloop,
                            self.shared.clone(),
                            tx,
                            stx,
                            Failover {
                                candidates,
                                at,
                                after: self.failover_after,
                            },
                        ));
                        return Ok(());
                    }
                    Ok(Ok(other)) => {
                        tracing::warn!(%broker, attempt, event = ?other, "unexpected first event");
                    }
                    Ok(Err(err)) => {
                        tracing::warn!(%broker, attempt, error = %err, "broker refused connection");
                    }
                    Err(_elapsed) => {
                        tracing::warn!(%broker, attempt, "broker connect timed out");
                    }
                }
            }
            tracing::warn!(%broker, attempts = self.failover_after, "moving to the next broker");
        }

        if let Some(observer) = &lock(&self.shared).observer {
            observer.link(LinkState::Down);
        }
        Err(WeftTransportError::AllBrokersUnreachable)
    }

    fn set_will(&mut self, topic: &str, payload: Vec<u8>) {
        self.will = Some((topic.to_owned(), payload));
    }

    fn try_next_session(&mut self) -> Option<bool> {
        self.sessions.as_mut()?.try_recv().ok()
    }

    async fn disconnect(&mut self) -> Result<(), WeftTransportError> {
        {
            let mut shared = lock(&self.shared);
            shared.sent.clear();
            if let Some(observer) = &shared.observer {
                observer.link(LinkState::Closed);
            }
        }
        self.acks = None;
        self.sessions = None;
        if let Some(client) = self.client.take() {
            client
                .disconnect()
                .await
                .map_err(|err| WeftTransportError::Disconnect(Box::new(err)))?;
        }
        if let Some(mut driver) = self.driver.take() {
            // `client.disconnect()` only queues the request: the driver must
            // poll once more to write DISCONNECT. Aborting at once could drop
            // the socket first, and the broker would then fire the will.
            if timeout(DISCONNECT_FLUSH, &mut driver).await.is_err() {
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
    ) -> Result<PublishToken, WeftTransportError> {
        let client = self
            .client
            .as_ref()
            .ok_or(WeftTransportError::NotConnected)?;
        let token = PublishToken(self.next_token);
        self.next_token += 1;
        // Queue the token before the request reaches the event loop, so the
        // driver always finds it when the pkid is assigned.
        {
            let mut shared = lock(&self.shared);
            // Observation storage has its own hard cap; dropped timing never blocks publication.
            if shared.observer.is_some() && shared.sent.len() < 8192 {
                shared.sent.insert(token, Instant::now());
            }
            shared.correlator.queued(token);
        }
        if let Err(err) = client
            .publish(topic, QoS::AtLeastOnce, retain, payload)
            .await
        {
            let mut shared = lock(&self.shared);
            shared.sent.remove(&token);
            shared.correlator.unqueued(token);
            return Err(WeftTransportError::Publish(Box::new(err)));
        }
        Ok(token)
    }

    fn try_next_ack(&mut self) -> Option<PublishToken> {
        self.acks.as_mut()?.try_recv().ok()
    }

    async fn next_ack(&mut self) -> Option<PublishToken> {
        self.acks.as_mut()?.recv().await
    }

    fn session_present(&self) -> Option<bool> {
        lock(&self.shared).session_present
    }
}

/// The driver's failover state: usable brokers in order, the one in use,
/// and the consecutive failures before moving on.
impl Drop for MqttWeftTransport {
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
/// token and each `CONNACK`'s `session_present`. The ack channel is
/// unbounded but holds at most the publisher's in-flight window.
fn spawn_driver(
    mut eventloop: EventLoop,
    shared: SharedState,
    acks: mpsc::UnboundedSender<PublishToken>,
    sessions: mpsc::UnboundedSender<bool>,
    mut failover: Failover,
) -> JoinHandle<()> {
    tokio::spawn(async move {
        let mut failures = 0u32;
        loop {
            match eventloop.poll().await {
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
                        let _ = acks.send(token);
                    }
                }
                Ok(Event::Incoming(Incoming::ConnAck(ack))) => {
                    failures = 0;
                    tracing::info!(
                        session_present = ack.session_present,
                        "weft transport reconnected"
                    );
                    let mut shared = lock(&shared);
                    shared.session_present = Some(ack.session_present);
                    if let Some(observer) = &shared.observer {
                        let (host, port) = eventloop.mqtt_options.broker_address();
                        let tls = matches!(eventloop.mqtt_options.transport(), Transport::Tls(_));
                        if let Ok(broker) = BrokerAddr::new(host, port, tls) {
                            observer.broker(&broker);
                        }
                        observer.link(LinkState::Up);
                    }
                    shared.broker = Some(failover.candidates[failover.at].0);
                    if !ack.session_present {
                        // A new session: `rumqttc` drops what was pending, so
                        // those tokens are never acknowledged. The publisher
                        // republishes them after its ack timeout.
                        shared.correlator = PkidCorrelator::default();
                        shared.sent.clear();
                    }
                    let _ = sessions.send(ack.session_present);
                }
                Ok(_) => {}
                Err(err) => {
                    if let Some(observer) = &lock(&shared).observer {
                        observer.link(LinkState::Down);
                    }
                    failures += 1;
                    tracing::warn!(error = %err, failures, "weft transport connection lost, reconnecting");
                    if failures >= failover.after && failover.candidates.len() > 1 {
                        failover.at = (failover.at + 1) % failover.candidates.len();
                        eventloop.mqtt_options = failover.candidates[failover.at].1.clone();
                        failures = 0;
                        tracing::warn!(
                            broker = failover.candidates[failover.at].0,
                            "weft transport moving to the next broker"
                        );
                    }
                    tokio::time::sleep(RECONNECT_DELAY).await;
                }
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;

    use selvedge_core::BrokerAddr;

    use super::*;
    use crate::builder::MqttWeftTransportBuilder;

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
    async fn publish_before_connect_is_refused() {
        let mut transport = MqttWeftTransportBuilder::new("edge-1")
            .broker(BrokerAddr::new("127.0.0.1", 1, false).unwrap())
            .build()
            .unwrap();
        let err = transport.publish("t", vec![], true).await.unwrap_err();
        assert!(matches!(err, WeftTransportError::NotConnected));
        assert_eq!(transport.session_present(), None);
        assert_eq!(transport.try_next_ack(), None);
    }

    #[tokio::test]
    async fn connect_fails_with_tls_configured_broker_but_no_tls_material() {
        let broker = BrokerAddr::new("localhost", 8883, true).unwrap();
        let mut transport = MqttWeftTransportBuilder::new("edge-1")
            .broker(broker)
            .connect_timeout(Duration::from_millis(200))
            .build()
            .unwrap();

        let err = transport.connect().await.unwrap_err();
        assert!(matches!(err, WeftTransportError::AllBrokersUnreachable));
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

        let mut transport = MqttWeftTransportBuilder::new("edge-1")
            .broker(BrokerAddr::new("127.0.0.1", down_port, false).unwrap())
            .broker(BrokerAddr::new("127.0.0.1", also_down_port, false).unwrap())
            .connect_timeout(Duration::from_millis(500))
            .build()
            .unwrap();

        let err = transport.connect().await.unwrap_err();
        assert!(matches!(err, WeftTransportError::AllBrokersUnreachable));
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

        let mut transport = MqttWeftTransportBuilder::new("edge-1")
            .broker(BrokerAddr::new(addr.ip().to_string(), addr.port(), false).unwrap())
            .connect_timeout(Duration::from_secs(2))
            .build()
            .unwrap();

        transport.connect().await.unwrap();
        assert!(transport.is_connected());

        transport.disconnect().await.unwrap();
        assert!(!transport.is_connected());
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
        let mut transport = MqttWeftTransportBuilder::new("edge-1")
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
        let mut transport = MqttWeftTransportBuilder::new("edge-1")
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

        let mut transport = MqttWeftTransportBuilder::new("edge-1")
            .broker(BrokerAddr::new(addr.ip().to_string(), addr.port(), false).unwrap())
            .connect_timeout(Duration::from_secs(2))
            .build()
            .unwrap();
        transport.set_will("weft-meta/e/_status", b"offline".to_vec());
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
        let mut transport = MqttWeftTransportBuilder::new("edge-1")
            .broker(BrokerAddr::new("127.0.0.1", port, false).unwrap())
            .build()
            .unwrap();
        transport.set_will("weft-meta/e/_status", b"offline".to_vec());
        transport.connect().await.unwrap();
        let bytes = connect.await.unwrap();
        // Fixed header (1 byte + 1-byte length here), "\0\x04MQTT", level, flags.
        let flags = bytes[2 + 7];
        assert_eq!(flags & 0b0000_0100, 0b100, "will flag");
        assert_eq!((flags >> 3) & 0b11, 1, "will QoS 1");
        assert_eq!(flags & 0b0010_0000, 0b10_0000, "will retain");
        assert!(bytes.windows(19).any(|w| w == b"weft-meta/e/_status"));
        // The first connect's session is reported once.
        assert_eq!(transport.try_next_session(), Some(true));
        assert_eq!(transport.try_next_session(), None);
        transport.disconnect().await.unwrap();
    }
    #[derive(Debug, Default)]
    struct Observed(std::sync::Mutex<(Vec<LinkState>, Vec<Duration>)>);
    impl selvedge_core::operations::LinkObserver for Observed {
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
        let mut transport = MqttWeftTransportBuilder::new("observed")
            .broker(BrokerAddr::new("127.0.0.1", port, false).unwrap())
            .build()
            .unwrap()
            .with_observer(observed.clone());
        transport.connect().await.unwrap();
        assert!(observed.0.lock().unwrap().1.is_empty());
        let token = transport
            .publish("weft/test", vec![1], false)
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
