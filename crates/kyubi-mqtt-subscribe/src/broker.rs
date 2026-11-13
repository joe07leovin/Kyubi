//! Loopback MQTT 3.1.1 broker fixture: CONNECT, SUBSCRIBE (granted QoS 0),
//! PUBLISH routing with retained messages and wills, PING and DISCONNECT.
//! It is a controlled test peer, never a production broker.
use bytes::BytesMut;
use rumqttc::{
    ConnAck, ConnectReturnCode, LastWill, Packet, PubAck, Publish, QoS, SubAck,
    SubscribeReasonCode, matches,
};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::mpsc,
};

/// Fixture behaviour, supplied by each package's policy data.
#[derive(Clone)]
pub struct Options {
    /// Largest packet read or written.
    pub max_packet_bytes: usize,
    /// Queued outgoing packets per client; a full queue disconnects that client.
    pub queue: usize,
    /// When set, only this user name and password are accepted.
    pub login: Option<(String, String)>,
}

struct Client {
    filters: Vec<String>,
    outgoing: mpsc::Sender<Packet>,
}

#[derive(Default)]
struct Hub {
    next: u64,
    clients: BTreeMap<u64, Client>,
    retained: BTreeMap<String, Publish>,
}

type Shared = Arc<Mutex<Hub>>;

fn route(hub: &Shared, publish: &Publish) {
    let Ok(mut hub) = hub.lock() else {
        return;
    };
    if publish.retain {
        if publish.payload.is_empty() {
            hub.retained.remove(&publish.topic);
        } else {
            let mut stored = publish.clone();
            stored.qos = QoS::AtMostOnce;
            stored.pkid = 0;
            stored.dup = false;
            hub.retained.insert(publish.topic.clone(), stored);
        }
    }
    let mut delivered = publish.clone();
    delivered.qos = QoS::AtMostOnce;
    delivered.pkid = 0;
    delivered.dup = false;
    delivered.retain = false;
    // QoS 0 delivery: a subscriber whose queue is full loses its connection,
    // so the loss is visible to it rather than silent.
    hub.clients.retain(|_, client| {
        !client
            .filters
            .iter()
            .any(|filter| matches(&publish.topic, filter))
            || client
                .outgoing
                .try_send(Packet::Publish(delivered.clone()))
                .is_ok()
    });
}

/// Accept clients until the listener fails. Loopback addresses only.
pub async fn serve(listener: TcpListener, options: Options) -> Result<(), String> {
    if !listener
        .local_addr()
        .map_err(|e| e.to_string())?
        .ip()
        .is_loopback()
    {
        return Err("MQTT broker fixture requires loopback".into());
    }
    let hub = Shared::default();
    loop {
        let (socket, _) = listener.accept().await.map_err(|e| e.to_string())?;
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
    let (will, login) = (connect.last_will, connect.login);
    let accepted = options.login.as_ref().is_none_or(|(user, password)| {
        login
            .as_ref()
            .is_some_and(|login| login.validate(user, password))
    });
    let (outgoing, mut queue) = mpsc::channel::<Packet>(options.queue.max(1));
    let id = {
        let Ok(mut state) = hub.lock() else {
            return;
        };
        state.next += 1;
        state.next
    };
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
    if let Ok(mut state) = hub.lock() {
        state.clients.insert(
            id,
            Client {
                filters: Vec::new(),
                outgoing: outgoing.clone(),
            },
        );
    }
    let clean = run(&mut reader, &mut buffer, limit, &hub, id, &outgoing).await;
    if let Ok(mut state) = hub.lock() {
        state.clients.remove(&id);
    }
    if !clean && let Some(will) = will {
        route(&hub, &will_message(will));
    }
    drop(outgoing);
    writing.abort();
}

fn will_message(will: LastWill) -> Publish {
    let mut publish = Publish::from_bytes(will.topic, will.qos, will.message);
    publish.retain = will.retain;
    publish
}

/// Serve one connected client; true means an orderly DISCONNECT.
async fn run(
    reader: &mut tokio::net::tcp::OwnedReadHalf,
    buffer: &mut BytesMut,
    limit: usize,
    hub: &Shared,
    id: u64,
    outgoing: &mpsc::Sender<Packet>,
) -> bool {
    while let Some(packet) = read(reader, buffer, limit).await {
        let reply = match packet {
            Packet::Subscribe(subscribe) => {
                let filters: Vec<String> =
                    subscribe.filters.iter().map(|f| f.path.clone()).collect();
                let retained: Vec<Publish> = {
                    let Ok(mut state) = hub.lock() else {
                        return false;
                    };
                    if let Some(client) = state.clients.get_mut(&id) {
                        client.filters.extend(filters.iter().cloned());
                    }
                    state
                        .retained
                        .values()
                        .filter(|p| filters.iter().any(|f| matches(&p.topic, f)))
                        .cloned()
                        .collect()
                };
                let ack = SubAck::new(
                    subscribe.pkid,
                    filters
                        .iter()
                        .map(|_| SubscribeReasonCode::Success(QoS::AtMostOnce))
                        .collect(),
                );
                if outgoing.send(Packet::SubAck(ack)).await.is_err() {
                    return false;
                }
                for publish in retained {
                    if outgoing.send(Packet::Publish(publish)).await.is_err() {
                        return false;
                    }
                }
                None
            }
            Packet::Publish(publish) => {
                let ack = (publish.qos != QoS::AtMostOnce)
                    .then(|| Packet::PubAck(PubAck::new(publish.pkid)));
                route(hub, &publish);
                ack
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
