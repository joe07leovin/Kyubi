//! Loopback MQTT 3.1.1 broker fixture: a controlled far side for tests, the package
//! simulator and replay. It grants QoS up to a configured ceiling, can refuse chosen
//! filters (with a failure code or by closing the connection), can require a login,
//! can drop retained messages, and counts what each client sends. Never a product broker.
use bytes::BytesMut;
use rumqttc::{
    ConnAck, ConnectReturnCode, Packet, PubAck, Publish, QoS, SubAck, SubscribeReasonCode, matches,
};
use std::{
    collections::BTreeMap,
    net::SocketAddr,
    sync::{Arc, Mutex},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::{Notify, mpsc},
    task::JoinHandle,
};

/// Far-side behaviour, as seen on field brokers.
#[derive(Clone, Debug)]
pub struct Options {
    /// Largest packet read or written.
    pub max_packet_bytes: usize,
    /// Queued outgoing packets per client; a full queue disconnects that client.
    pub queue: usize,
    /// When set, only this user name and password are accepted.
    pub login: Option<(String, String)>,
    /// Highest QoS granted to a subscription (a QoS 2 request is downgraded).
    pub max_qos: QoS,
    /// Filters this broker refuses.
    pub refuse: Vec<String>,
    /// A refused subscription closes the connection instead of returning a failure code.
    pub close_on_refusal: bool,
    /// Whether retained messages are kept for later subscribers.
    pub keep_retained: bool,
}
impl Options {
    /// Plain anonymous broker granting QoS 1.
    pub fn new(max_packet_bytes: usize, queue: usize) -> Self {
        Self {
            max_packet_bytes,
            queue,
            login: None,
            max_qos: QoS::AtLeastOnce,
            refuse: Vec::new(),
            close_on_refusal: false,
            keep_retained: true,
        }
    }
}

/// What one client id sent and received.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ClientStats {
    /// Successful connections.
    pub connects: u64,
    /// PUBLISH packets the client sent.
    pub publishes_sent: u64,
    /// PUBLISH packets delivered to the client.
    pub delivered: u64,
    /// PUBACK packets the client sent for QoS 1 deliveries.
    pub acks_sent: u64,
    /// SUBSCRIBE filters the client asked for.
    pub filters: Vec<String>,
}

struct Client {
    id: String,
    filters: Vec<(String, QoS)>,
    outgoing: mpsc::Sender<Packet>,
    next_pkid: u16,
    kill: Arc<Notify>,
}

#[derive(Default)]
struct Hub {
    next: u64,
    clients: BTreeMap<u64, Client>,
    retained: BTreeMap<String, Publish>,
    stats: BTreeMap<String, ClientStats>,
}

type Shared = Arc<Mutex<Hub>>;

fn lock(hub: &Shared) -> std::sync::MutexGuard<'_, Hub> {
    hub.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn lower(a: QoS, b: QoS) -> QoS {
    if (a as u8) <= (b as u8) { a } else { b }
}

fn route(hub: &Shared, publish: &Publish, keep_retained: bool) {
    let mut hub = lock(hub);
    if publish.retain && keep_retained {
        if publish.payload.is_empty() {
            hub.retained.remove(&publish.topic);
        } else {
            let mut stored = publish.clone();
            stored.pkid = 0;
            stored.dup = false;
            hub.retained.insert(publish.topic.clone(), stored);
        }
    }
    let Hub { clients, stats, .. } = &mut *hub;
    // A subscriber whose queue is full loses its connection: the loss is visible to it.
    clients.retain(|_, client| {
        let Some(granted) = client
            .filters
            .iter()
            .filter(|(f, _)| matches(&publish.topic, f))
            .map(|(_, q)| *q)
            .max_by_key(|q| *q as u8)
        else {
            return true;
        };
        let mut delivered = publish.clone();
        delivered.qos = lower(granted, publish.qos);
        delivered.dup = false;
        delivered.retain = false;
        delivered.pkid = 0;
        if delivered.qos != QoS::AtMostOnce {
            client.next_pkid = client.next_pkid.checked_add(1).unwrap_or(1);
            delivered.pkid = client.next_pkid;
        }
        let sent = client.outgoing.try_send(Packet::Publish(delivered)).is_ok();
        if sent {
            stats.entry(client.id.clone()).or_default().delivered += 1;
        } else {
            client.kill.notify_one();
        }
        sent
    });
}

/// A running loopback broker.
pub struct Broker {
    address: SocketAddr,
    hub: Shared,
    accept: JoinHandle<()>,
}

impl std::fmt::Debug for Broker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Broker")
            .field("address", &self.address)
            .finish_non_exhaustive()
    }
}

impl Broker {
    /// Listen on `address` (loopback only; port 0 picks one).
    /// # Errors
    /// The address is not loopback or cannot be bound.
    pub async fn start(address: SocketAddr, options: Options) -> Result<Self, String> {
        if !address.ip().is_loopback() {
            return Err("The MQTT broker fixture requires a loopback address".into());
        }
        // Address reuse lets a restarted fixture take its old port while closed
        // connections still linger on it.
        let socket = if address.is_ipv4() {
            tokio::net::TcpSocket::new_v4()
        } else {
            tokio::net::TcpSocket::new_v6()
        }
        .map_err(|e| e.to_string())?;
        socket.set_reuseaddr(true).map_err(|e| e.to_string())?;
        socket.bind(address).map_err(|e| e.to_string())?;
        let listener: TcpListener = socket.listen(1024).map_err(|e| e.to_string())?;
        let address = listener.local_addr().map_err(|e| e.to_string())?;
        let hub = Shared::default();
        let accept = tokio::spawn(serve(listener, hub.clone(), options));
        Ok(Self {
            address,
            hub,
            accept,
        })
    }
    /// The bound address.
    pub fn address(&self) -> SocketAddr {
        self.address
    }
    /// What each client id did so far.
    pub fn stats(&self) -> BTreeMap<String, ClientStats> {
        lock(&self.hub).stats.clone()
    }
    /// Drop every connected client without a DISCONNECT (a client kicked off).
    pub fn kick_all(&self) {
        let mut hub = lock(&self.hub);
        for client in hub.clients.values() {
            client.kill.notify_one();
        }
        hub.clients.clear();
    }
    /// Stop accepting and drop every client (a broker restart begins here).
    pub async fn stop(self) {
        let Self { accept, hub, .. } = self;
        accept.abort();
        let _ = accept.await;
        let mut hub = lock(&hub);
        for client in hub.clients.values() {
            client.kill.notify_one();
        }
        hub.clients.clear();
    }
}

async fn serve(listener: TcpListener, hub: Shared, options: Options) {
    loop {
        let Ok((socket, _)) = listener.accept().await else {
            return;
        };
        tokio::spawn(session(socket, hub.clone(), options.clone()));
    }
}

async fn read(
    socket: &mut tokio::net::tcp::OwnedReadHalf,
    buffer: &mut BytesMut,
    limit: usize,
) -> Option<Packet> {
    loop {
        match Packet::read(buffer, limit) {
            Ok(packet) => return Some(packet),
            Err(rumqttc::Error::InsufficientBytes(_)) => {}
            Err(_) => return None,
        }
        if buffer.len() > limit {
            return None;
        }
        match socket.read_buf(buffer).await {
            Ok(0) | Err(_) => return None,
            Ok(_) => {}
        }
    }
}

async fn session(socket: TcpStream, hub: Shared, options: Options) {
    let (mut reader, mut writer) = socket.into_split();
    let mut buffer = BytesMut::new();
    let limit = options.max_packet_bytes;
    let Some(Packet::Connect(connect)) = read(&mut reader, &mut buffer, limit).await else {
        return;
    };
    let accepted = options.login.as_ref().is_none_or(|(user, password)| {
        connect
            .login
            .as_ref()
            .is_some_and(|l| &l.username == user && &l.password == password)
    });
    let (outgoing, mut queue) = mpsc::channel::<Packet>(options.queue.max(1));
    let writing = tokio::spawn(async move {
        let mut bytes = BytesMut::new();
        while let Some(packet) = queue.recv().await {
            bytes.clear();
            if packet.write(&mut bytes, limit).is_err() || writer.write_all(&bytes).await.is_err() {
                break;
            }
            if matches!(packet, Packet::ConnAck(ref ack) if ack.code != ConnectReturnCode::Success)
            {
                break;
            }
        }
        let _ = writer.shutdown().await;
    });
    let code = if accepted {
        ConnectReturnCode::Success
    } else {
        ConnectReturnCode::BadUserNamePassword
    };
    if outgoing
        .send(Packet::ConnAck(ConnAck::new(code, false)))
        .await
        .is_err()
        || !accepted
    {
        drop(outgoing);
        let _ = writing.await;
        return;
    }
    let kill = Arc::new(Notify::new());
    let id = {
        let mut state = lock(&hub);
        state.next += 1;
        let id = state.next;
        // A second client with the same id knocks the first one off.
        let same = state
            .clients
            .iter()
            .filter(|(_, c)| c.id == connect.client_id)
            .map(|(k, _)| *k)
            .collect::<Vec<_>>();
        for key in same {
            if let Some(old) = state.clients.remove(&key) {
                old.kill.notify_one();
            }
        }
        state.clients.insert(
            id,
            Client {
                id: connect.client_id.clone(),
                filters: Vec::new(),
                outgoing: outgoing.clone(),
                next_pkid: 0,
                kill: kill.clone(),
            },
        );
        state
            .stats
            .entry(connect.client_id.clone())
            .or_default()
            .connects += 1;
        id
    };
    let clean = tokio::select! {
        clean = run(&mut reader, &mut buffer, &hub, id, &connect.client_id, &outgoing, &options) => clean,
        () = kill.notified() => false,
    };
    lock(&hub).clients.remove(&id);
    if !clean && let Some(will) = connect.last_will {
        let mut publish = Publish::from_bytes(will.topic, will.qos, will.message);
        publish.retain = will.retain;
        route(&hub, &publish, options.keep_retained);
    }
    drop(outgoing);
    writing.abort();
}

/// Serve one connected client; true means an orderly DISCONNECT.
async fn run(
    reader: &mut tokio::net::tcp::OwnedReadHalf,
    buffer: &mut BytesMut,
    hub: &Shared,
    id: u64,
    client: &str,
    outgoing: &mpsc::Sender<Packet>,
    options: &Options,
) -> bool {
    while let Some(packet) = read(reader, buffer, options.max_packet_bytes).await {
        let reply = match packet {
            Packet::Subscribe(subscribe) => {
                let mut codes = Vec::new();
                let mut granted = Vec::new();
                let mut refused = false;
                for filter in &subscribe.filters {
                    lock(hub)
                        .stats
                        .entry(client.to_owned())
                        .or_default()
                        .filters
                        .push(filter.path.clone());
                    if options.refuse.contains(&filter.path) {
                        refused = true;
                        codes.push(SubscribeReasonCode::Failure);
                    } else {
                        let qos = lower(filter.qos, options.max_qos);
                        codes.push(SubscribeReasonCode::Success(qos));
                        granted.push((filter.path.clone(), qos));
                    }
                }
                if refused && options.close_on_refusal {
                    return false;
                }
                let retained: Vec<Publish> = {
                    let mut state = lock(hub);
                    if let Some(c) = state.clients.get_mut(&id) {
                        c.filters.extend(granted.iter().cloned());
                    }
                    state
                        .retained
                        .values()
                        .filter(|p| granted.iter().any(|(f, _)| matches(&p.topic, f)))
                        .cloned()
                        .collect()
                };
                if outgoing
                    .send(Packet::SubAck(SubAck::new(subscribe.pkid, codes)))
                    .await
                    .is_err()
                {
                    return false;
                }
                for mut publish in retained {
                    // Retained deliveries keep the retain flag, at QoS 0.
                    publish.qos = QoS::AtMostOnce;
                    if outgoing.send(Packet::Publish(publish)).await.is_err() {
                        return false;
                    }
                }
                None
            }
            Packet::Publish(publish) => {
                lock(hub)
                    .stats
                    .entry(client.to_owned())
                    .or_default()
                    .publishes_sent += 1;
                let ack = (publish.qos != QoS::AtMostOnce)
                    .then(|| Packet::PubAck(PubAck::new(publish.pkid)));
                route(hub, &publish, options.keep_retained);
                ack
            }
            Packet::PubAck(_) => {
                lock(hub)
                    .stats
                    .entry(client.to_owned())
                    .or_default()
                    .acks_sent += 1;
                None
            }
            Packet::Unsubscribe(unsubscribe) => {
                if let Some(c) = lock(hub).clients.get_mut(&id) {
                    c.filters
                        .retain(|(filter, _)| !unsubscribe.topics.contains(filter));
                }
                Some(Packet::UnsubAck(rumqttc::UnsubAck::new(unsubscribe.pkid)))
            }
            Packet::PingReq => Some(Packet::PingResp),
            Packet::Disconnect => return true,
            _ => None,
        };
        if let Some(reply) = reply
            && outgoing.send(reply).await.is_err()
        {
            return false;
        }
    }
    false
}
