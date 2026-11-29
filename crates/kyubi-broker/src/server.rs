//! The listener and the sessions: TLS (or a test's plain TCP), MQTT 3.1.1 and 5,
//! authentication, what each user may publish and subscribe to, exact-topic routing at QoS 0
//! and 1, retained states (bounded) and wills, and the bounds (packet size, connections, a
//! flood, a slow reader, keep alive). What it does not support is refused with a reason code
//! (and, in MQTT 5, a reason string).

use std::collections::{BTreeMap, BTreeSet};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::{Semaphore, mpsc, watch};

use crate::codec::{self, Inbound, Outbound, Property, Publish, Reason, Version};
use crate::lease::Leases;
use crate::settings::{Settings, User, allows_filter, allows_topic, matches, topics, valid_filter};

/// What every session shares: who is connected, who subscribed to what, the retained lease
/// states, and the leases.
struct Router {
    sessions: BTreeMap<String, Session>,
    subscriptions: BTreeMap<String, BTreeSet<String>>,
    retained: BTreeMap<String, Publish>,
    /// Payload bytes of the retained states outside the lease topics.
    retained_bytes: usize,
    leases: Leases,
    next_session: u64,
}

struct Session {
    /// Its own number: a newer session under the same client id replaces it.
    number: u64,
    outbox: mpsc::Sender<Outbound>,
    filters: BTreeSet<String>,
}

/// A running broker.
pub struct Broker {
    address: SocketAddr,
    stop: watch::Sender<bool>,
    task: tokio::task::JoinHandle<()>,
}

impl Broker {
    /// Where it listens.
    pub fn address(&self) -> SocketAddr {
        self.address
    }

    /// Stop listening and close every session.
    pub async fn stop(self) {
        let _ = self.stop.send(true);
        let _ = self.task.await;
    }

    /// Start the broker; `resolve` gives a credential reference's value.
    ///
    /// # Errors
    /// Settings it refuses (no TLS outside a fixture, a bad listen address, a user without a
    /// password, a kept generation that cannot be read), or a listener that cannot bind.
    pub async fn start(
        settings: Settings,
        resolve: &dyn Fn(&str) -> Result<String, String>,
    ) -> Result<Self, String> {
        let acceptor = match (&settings.tls, settings.plaintext_fixture) {
            (Some(tls), _) => Some(crate::tls::acceptor(
                tls,
                resolve,
                settings.limits.max_packet_bytes,
            )?),
            (None, true) => None,
            (None, false) => {
                return Err("the broker needs [tls] (plain TCP only for a test's broker)".into());
            }
        };
        let mut users = BTreeMap::new();
        for user in &settings.users {
            if user.name.is_empty() || user.name.contains(['/', '+', '#']) {
                return Err(format!(
                    "the user name {:?} is not one this broker takes",
                    user.name
                ));
            }
            let password = resolve(&user.password)?;
            if password.is_empty() {
                return Err(format!("the user {} has an empty password", user.name));
            }
            users.insert(user.name.clone(), (user.clone(), password));
        }
        let names: Vec<String> = settings.leases.iter().map(|l| l.name.clone()).collect();
        let leases = Leases::open(
            &settings.state_dir.join("leases"),
            &names,
            Duration::from_millis(settings.limits.longest_lease_ms),
        )?;
        let listener = tokio::net::TcpListener::bind(&settings.listen)
            .await
            .map_err(|e| format!("cannot listen on {}: {e}", settings.listen))?;
        let address = listener.local_addr().map_err(|e| e.to_string())?;
        let router = Arc::new(Mutex::new(Router {
            sessions: BTreeMap::new(),
            subscriptions: BTreeMap::new(),
            retained: BTreeMap::new(),
            retained_bytes: 0,
            leases,
            next_session: 0,
        }));
        let (stop, stopped) = watch::channel(false);
        let shared = Arc::new(Shared {
            settings,
            users,
            router,
            slots: Semaphore::new(0),
        });
        shared.slots.add_permits(shared.settings.limits.connections);
        let task = tokio::spawn(accept(listener, acceptor, shared, stopped));
        Ok(Self {
            address,
            stop,
            task,
        })
    }
}

struct Shared {
    settings: Settings,
    users: BTreeMap<String, (User, String)>,
    router: Arc<Mutex<Router>>,
    slots: Semaphore,
}

async fn accept(
    listener: tokio::net::TcpListener,
    acceptor: Option<tokio_rustls::TlsAcceptor>,
    shared: Arc<Shared>,
    mut stopped: watch::Receiver<bool>,
) {
    let mut connections = tokio::task::JoinSet::new();
    loop {
        let accepted = tokio::select! {
            _ = stopped.changed() => break,
            Some(_) = connections.join_next(), if !connections.is_empty() => continue,
            accepted = listener.accept() => accepted,
        };
        let Ok((socket, _)) = accepted else { continue };
        let Ok(permit) = Arc::clone(&shared).slots_owned() else {
            // Full: the connection is closed at once (CONNACK needs a CONNECT first).
            drop(socket);
            continue;
        };
        let shared = shared.clone();
        let acceptor = acceptor.clone();
        let stopped = stopped.clone();
        connections.spawn(async move {
            let _permit = permit;
            let connect = Duration::from_millis(shared.settings.limits.connect_ms);
            match acceptor {
                Some(acceptor) => {
                    if let Ok(Ok(stream)) =
                        tokio::time::timeout(connect, acceptor.accept(socket)).await
                    {
                        serve(stream, shared, stopped).await;
                    }
                }
                None => serve(socket, shared, stopped).await,
            }
        });
    }
    connections.shutdown().await;
}

impl Shared {
    fn slots_owned(self: Arc<Self>) -> Result<OwnedSlot, ()> {
        self.slots
            .try_acquire()
            .map(std::mem::forget)
            .map_err(|_| ())?;
        Ok(OwnedSlot(self))
    }

    fn limits(&self) -> codec::Limits {
        let l = &self.settings.limits;
        codec::Limits {
            max_packet_bytes: l.max_packet_bytes,
            max_properties: l.max_properties,
            max_topic_bytes: l.max_topic_bytes,
            max_filters: l.max_filters,
        }
    }
}

struct OwnedSlot(Arc<Shared>);
impl Drop for OwnedSlot {
    fn drop(&mut self) {
        self.0.slots.add_permits(1);
    }
}

/// Read one packet, within the bounds.
async fn read_packet<R: AsyncRead + Unpin>(
    reader: &mut R,
    buf: &mut Vec<u8>,
    limits: &codec::Limits,
    version: Version,
) -> Result<Option<Inbound>, codec::Refusal> {
    loop {
        if let Some((_, start, total)) = codec::frame(buf, limits)?
            && buf.len() >= total
        {
            let packet: Vec<u8> = buf.drain(..total).collect();
            return codec::decode(&packet, start, limits, version).map(Some);
        }
        let mut chunk = [0u8; 4096];
        let n = reader.read(&mut chunk).await.map_err(|_| codec::Refusal {
            code: 0,
            words: String::new(),
        })?;
        if n == 0 {
            return Ok(None);
        }
        buf.extend_from_slice(&chunk[..n]);
    }
}

async fn send<W: AsyncWrite + Unpin>(writer: &mut W, packet: &Outbound, version: Version) -> bool {
    let bytes = codec::encode(packet, version);
    bytes.is_empty() || (writer.write_all(&bytes).await.is_ok() && writer.flush().await.is_ok())
}

async fn refuse_connect<W: AsyncWrite + Unpin>(
    writer: &mut W,
    code: u8,
    words: &str,
    version: Version,
) {
    let _ = send(
        writer,
        &Outbound::ConnAck {
            session_present: false,
            code,
            properties: vec![Property::ReasonString(words.to_owned())],
        },
        version,
    )
    .await;
}

/// Equal bytes, in a time that does not depend on where they differ.
fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
}

async fn serve<S: AsyncRead + AsyncWrite + Unpin + Send + 'static>(
    stream: S,
    shared: Arc<Shared>,
    mut stopped: watch::Receiver<bool>,
) {
    let limits = shared.limits();
    let (mut reader, mut writer) = tokio::io::split(stream);
    let mut buf = Vec::new();
    let connect = Duration::from_millis(shared.settings.limits.connect_ms);
    // Before CONNECT the version is not known; a refused CONNECT is answered in MQTT 5, whose
    // CONNACK a 3.1.1 client also reads as a refusal (its second byte is not 0).
    let first = match tokio::time::timeout(
        connect,
        read_packet(&mut reader, &mut buf, &limits, Version::V5),
    )
    .await
    {
        Ok(Ok(Some(Inbound::Connect(c)))) => c,
        Ok(Err(refusal)) if refusal.code != 0 => {
            refuse_connect(&mut writer, refusal.code, &refusal.words, Version::V5).await;
            return;
        }
        _ => return,
    };
    let version = first.version;
    if first.will.as_ref().is_some_and(|w| w.qos == 2) {
        refuse_connect(
            &mut writer,
            Reason::QosNotSupported.code(),
            "a will at QoS 2 is not supported by this broker",
            version,
        )
        .await;
        return;
    }
    let user = match (&first.username, &first.password) {
        (Some(name), Some(password)) => match shared.users.get(name) {
            Some((user, kept)) if same(kept.as_bytes(), password) => user.clone(),
            _ => {
                refuse_connect(
                    &mut writer,
                    Reason::BadUserNameOrPassword.code(),
                    "bad user name or password",
                    version,
                )
                .await;
                return;
            }
        },
        _ => {
            refuse_connect(
                &mut writer,
                Reason::BadUserNameOrPassword.code(),
                "a user name and password are required",
                version,
            )
            .await;
            return;
        }
    };
    if first
        .properties
        .iter()
        .any(|p| matches!(p, Property::TopicAlias(_)))
    {
        refuse_connect(
            &mut writer,
            Reason::ProtocolError.code(),
            "a topic alias in CONNECT",
            version,
        )
        .await;
        return;
    }
    let client_id = if first.client_id.is_empty() {
        format!("{}-{}", user.name, std::process::id())
    } else if first.client_id.len() > shared.settings.limits.client_id_bytes {
        // Any UTF-8 identifier the client chose, as MQTT allows; only its length is bounded.
        refuse_connect(
            &mut writer,
            Reason::ClientIdNotValid.code(),
            "the client identifier is not one this broker takes",
            version,
        )
        .await;
        return;
    } else {
        first.client_id.clone()
    };
    let receive_max = first
        .properties
        .iter()
        .find_map(|p| match p {
            Property::ReceiveMaximum(n) => Some(*n),
            _ => None,
        })
        .unwrap_or(u16::MAX)
        .min(shared.settings.limits.inflight)
        .max(1);
    let keep_alive =
        if first.keep_alive == 0 || first.keep_alive > shared.settings.limits.keep_alive_s {
            shared.settings.limits.keep_alive_s
        } else {
            first.keep_alive
        };
    let (outbox, mut outgoing) = mpsc::channel::<Outbound>(shared.settings.limits.outbox);
    let number = {
        let Ok(mut router) = shared.router.lock() else {
            return;
        };
        router.next_session += 1;
        let number = router.next_session;
        // A newer session under the same client id replaces the older one.
        if let Some(old) = router.sessions.remove(&client_id) {
            let _ = old.outbox.try_send(Outbound::Disconnect {
                code: Reason::SessionTakenOver.code(),
                words: Some("another connection took this client identifier".into()),
            });
            for filter in &old.filters {
                if let Some(subs) = router.subscriptions.get_mut(filter) {
                    subs.remove(&client_id);
                }
            }
        }
        router.sessions.insert(
            client_id.clone(),
            Session {
                number,
                outbox: outbox.clone(),
                filters: BTreeSet::new(),
            },
        );
        number
    };
    let mut properties = vec![
        Property::MaximumQos(1),
        Property::RetainAvailable(1),
        Property::WildcardAvailable(0),
        Property::SubscriptionIdsAvailable(0),
        Property::SharedAvailable(0),
        Property::MaximumPacketSize(
            u32::try_from(shared.settings.limits.max_packet_bytes).unwrap_or(u32::MAX),
        ),
        Property::ReceiveMaximum(shared.settings.limits.inflight),
        Property::ServerKeepAlive(keep_alive),
        // Who this is: a witness client refuses a broker that does not say it keeps leases.
        Property::User("kyubi-broker".into(), "lease-v1".into()),
    ];
    if first.client_id.is_empty() {
        properties.push(Property::AssignedClientId(client_id.clone()));
    }
    // The will is published if the session ends without a clean DISCONNECT, and only to a
    // topic its user may publish to.
    let mut will = first.will.clone();
    if !send(
        &mut writer,
        &Outbound::ConnAck {
            session_present: false,
            code: Reason::Success.code(),
            properties,
        },
        version,
    )
    .await
    {
        forget(&shared, &client_id, number);
        return;
    }
    let mut next_id: u16 = 0;
    let mut inflight: BTreeSet<u16> = BTreeSet::new();
    let mut window = (Instant::now(), 0u32);
    let idle = Duration::from_millis(u64::from(keep_alive) * 1500);
    let mut deadline = tokio::time::Instant::now() + idle;
    let end: Option<Outbound> = loop {
        tokio::select! {
            _ = stopped.changed() => break Some(Outbound::Disconnect { code: Reason::ServerBusy.code(), words: Some("the broker is stopping".into()) }),
            () = tokio::time::sleep_until(deadline) => break Some(Outbound::Disconnect { code: Reason::KeepAliveTimeout.code(), words: Some("nothing within one and a half keep alives".into()) }),
            out = outgoing.recv() => {
                let Some(mut out) = out else { break None };
                if let Outbound::Disconnect { .. } = out {
                    let _ = send(&mut writer, &out, version).await;
                    break None;
                }
                if let Outbound::Publish(p) = &mut out && p.qos == 1 {
                    if inflight.len() >= usize::from(receive_max) {
                        break Some(Outbound::Disconnect { code: Reason::QuotaExceeded.code(), words: Some("too many messages not yet acknowledged".into()) });
                    }
                    next_id = next_id.checked_add(1).unwrap_or(1);
                    p.id = Some(next_id);
                    inflight.insert(next_id);
                }
                if !send(&mut writer, &out, version).await { break None; }
            }
            packet = read_packet(&mut reader, &mut buf, &limits, version) => {
                deadline = tokio::time::Instant::now() + idle;
                if window.0.elapsed() >= Duration::from_secs(1) {
                    window = (Instant::now(), 0);
                }
                window.1 += 1;
                if window.1 > shared.settings.limits.packets_per_second {
                    break Some(Outbound::Disconnect { code: Reason::MessageRateTooHigh.code(), words: Some("more packets in a second than this broker takes".into()) });
                }
                match packet {
                    Ok(Some(Inbound::PingReq)) => { if !send(&mut writer, &Outbound::PingResp, version).await { break None; } }
                    // A clean DISCONNECT drops the will; 0x04 (MQTT 5) asks for it to be sent.
                    Ok(Some(Inbound::Disconnect(code))) => { if code != 0x04 { will = None; } break None; }
                    Ok(None) => break None,
                    Ok(Some(Inbound::Connect(_))) => break Some(Outbound::Disconnect { code: Reason::ProtocolError.code(), words: Some("a second CONNECT".into()) }),
                    Ok(Some(Inbound::PubAck(id))) => { inflight.remove(&id); }
                    Ok(Some(Inbound::Subscribe { id, filters })) => {
                        let (codes, words) = subscribe(&shared, &client_id, &user, &filters);
                        if !send(&mut writer, &Outbound::SubAck { id, codes, words }, version).await { break None; }
                    }
                    Ok(Some(Inbound::Unsubscribe { id, filters })) => {
                        let codes = unsubscribe(&shared, &client_id, &filters);
                        if !send(&mut writer, &Outbound::UnsubAck { id, codes }, version).await { break None; }
                    }
                    Ok(Some(Inbound::Publish(p))) => match publish(&shared, &user, p) {
                        Ok(Some(ack)) => { if !send(&mut writer, &ack, version).await { break None; } }
                        Ok(None) => {}
                        Err(disconnect) => break Some(disconnect),
                    },
                    Err(refusal) if refusal.code == 0 => break None,
                    Err(refusal) => break Some(Outbound::Disconnect { code: refusal.code, words: Some(refusal.words) }),
                }
            }
        }
    };
    if let Some(end) = end {
        let _ = send(&mut writer, &end, version).await;
    }
    let _ = writer.shutdown().await;
    forget(&shared, &client_id, number);
    if let Some(will) = will {
        // Published as the user would publish it: the same rights, bounds and retained rule.
        let _ = publish(
            &shared,
            &user,
            Publish {
                topic: will.topic,
                qos: will.qos,
                retain: will.retain,
                dup: false,
                id: None,
                properties: Vec::new(),
                payload: will.payload,
            },
        );
    }
}

fn forget(shared: &Shared, client_id: &str, number: u64) {
    let Ok(mut router) = shared.router.lock() else {
        return;
    };
    if router
        .sessions
        .get(client_id)
        .is_some_and(|s| s.number == number)
        && let Some(session) = router.sessions.remove(client_id)
    {
        for filter in session.filters {
            if let Some(subs) = router.subscriptions.get_mut(&filter) {
                subs.remove(client_id);
            }
        }
    }
}

fn may_subscribe(user: &User, filter: &str) -> bool {
    if topics::is_lease(filter) {
        // A holder reads its own answers and the state of the leases it may hold.
        return user.leases.iter().any(|name| {
            filter == topics::answer(name, &user.name) || filter == topics::state(name)
        });
    }
    allows_filter(&user.subscribe, filter)
}

fn subscribe(
    shared: &Shared,
    client_id: &str,
    user: &User,
    filters: &[(String, u8)],
) -> (Vec<u8>, Option<String>) {
    let mut codes = Vec::new();
    let mut words = None;
    let Ok(mut router) = shared.router.lock() else {
        return (vec![Reason::Unspecified.code(); filters.len()], None);
    };
    let mut retained = Vec::new();
    for (filter, qos) in filters {
        let code = if filter.starts_with("$share/") {
            words = Some("shared subscriptions are not supported by this broker".to_owned());
            Reason::SharedSubscriptionsNotSupported.code()
        } else if !valid_filter(filter) {
            words = Some(format!("{filter} is not a valid topic filter"));
            Reason::TopicFilterInvalid.code()
        } else if !may_subscribe(user, filter) {
            words = Some(format!("{} may not subscribe to {filter}", user.name));
            Reason::NotAuthorized.code()
        } else if router
            .sessions
            .get(client_id)
            .is_some_and(|s| s.filters.len() >= shared.settings.limits.subscriptions)
        {
            words = Some("more subscriptions than this broker keeps for one session".to_owned());
            Reason::QuotaExceeded.code()
        } else {
            router
                .subscriptions
                .entry(filter.clone())
                .or_default()
                .insert(client_id.to_owned());
            if let Some(session) = router.sessions.get_mut(client_id) {
                session.filters.insert(filter.clone());
            }
            // The retained state of every topic the filter matches (bounded by the retained
            // limits): a new subscriber learns the latest of each, wildcards included.
            retained.extend(
                router
                    .retained
                    .iter()
                    .filter(|(topic, _)| matches(filter, topic))
                    .map(|(_, kept)| kept.clone()),
            );
            (*qos).min(1)
        };
        codes.push(code);
    }
    if let Some(session) = router.sessions.get(client_id) {
        for mut kept in retained {
            kept.retain = true;
            let _ = session.outbox.try_send(Outbound::Publish(kept));
        }
    }
    (codes, words)
}

fn unsubscribe(shared: &Shared, client_id: &str, filters: &[String]) -> Vec<u8> {
    let Ok(mut router) = shared.router.lock() else {
        return vec![Reason::Unspecified.code(); filters.len()];
    };
    filters
        .iter()
        .map(|filter| {
            let had = router
                .sessions
                .get_mut(client_id)
                .is_some_and(|s| s.filters.remove(filter));
            if let Some(subs) = router.subscriptions.get_mut(filter) {
                subs.remove(client_id);
            }
            if had { Reason::Success.code() } else { 0x11 }
        })
        .collect()
}

/// Take one PUBLISH: its PUBACK (QoS 1), nothing (QoS 0), or a DISCONNECT with why.
fn publish(shared: &Shared, user: &User, p: Publish) -> Result<Option<Outbound>, Outbound> {
    let ack = |code: u8, words: Option<String>| p.id.map(|id| Outbound::PubAck { id, code, words });
    let refuse = |code: u8, words: &str| -> Result<Option<Outbound>, Outbound> {
        match p.id {
            Some(id) => Ok(Some(Outbound::PubAck {
                id,
                code,
                words: Some(words.to_owned()),
            })),
            None => Err(Outbound::Disconnect {
                code,
                words: Some(words.to_owned()),
            }),
        }
    };
    if p.qos == 2 {
        return Err(Outbound::Disconnect {
            code: Reason::QosNotSupported.code(),
            words: Some("QoS 2 is not supported by this broker".into()),
        });
    }
    if p.properties
        .iter()
        .any(|q| matches!(q, Property::TopicAlias(_)))
    {
        return Err(Outbound::Disconnect {
            code: Reason::TopicAliasInvalid.code(),
            words: Some("topic aliases are not supported by this broker".into()),
        });
    }
    if p.topic.is_empty() || p.topic.contains(['+', '#']) {
        return refuse(
            Reason::TopicNameInvalid.code(),
            "a topic name is not empty and holds no wildcard",
        );
    }
    if let Some(name) = p
        .topic
        .strip_prefix("$kyubi/lease/")
        .and_then(|rest| rest.strip_suffix("/request"))
    {
        return lease_request(shared, user, name, &p).map(|()| ack(Reason::Success.code(), None));
    }
    if topics::is_lease(&p.topic) || p.topic.starts_with('$') {
        return refuse(
            Reason::NotAuthorized.code(),
            "the $ topics are the broker's own",
        );
    }
    if !allows_topic(&user.publish, &p.topic) {
        return refuse(
            Reason::NotAuthorized.code(),
            &format!("{} may not publish to {}", user.name, p.topic),
        );
    }
    if p.retain && !keep_retained(shared, &p) {
        return refuse(
            Reason::QuotaExceeded.code(),
            "more retained states than this broker keeps",
        );
    }
    route(shared, p.clone());
    Ok(ack(Reason::Success.code(), None))
}

/// Keep `p` as its topic's retained state (an empty payload clears it), within the bounds:
/// false when keeping it would pass them. The lease topics' states are the broker's own.
fn keep_retained(shared: &Shared, p: &Publish) -> bool {
    let Ok(mut router) = shared.router.lock() else {
        return false;
    };
    let limits = &shared.settings.limits;
    let before = router.retained.get(&p.topic).map_or(0, |k| k.payload.len());
    if p.payload.is_empty() {
        if router.retained.remove(&p.topic).is_some() {
            router.retained_bytes -= before;
        }
        return true;
    }
    let others = router
        .retained
        .keys()
        .filter(|t| !topics::is_lease(t))
        .count();
    let new_topic = !router.retained.contains_key(&p.topic);
    let bytes = router.retained_bytes - before + p.payload.len();
    if (new_topic && others >= limits.retained_topics) || bytes > limits.retained_bytes {
        return false;
    }
    let mut kept = p.clone();
    kept.id = None;
    kept.dup = false;
    kept.properties.clear();
    router.retained.insert(p.topic.clone(), kept);
    router.retained_bytes = bytes;
    true
}

/// Hand `p` to every session subscribed to its topic; a session whose outbox is full is
/// disconnected (a slow reader never holds the others).
fn route(shared: &Shared, mut p: Publish) {
    let Ok(router) = shared.router.lock() else {
        return;
    };
    // Every session with a filter matching the topic, once each even when several filters match.
    let subscribers: BTreeSet<&String> = router
        .subscriptions
        .iter()
        .filter(|(filter, _)| matches(filter, &p.topic))
        .flat_map(|(_, clients)| clients)
        .collect();
    if subscribers.is_empty() {
        return;
    }
    p.retain = false;
    p.dup = false;
    p.id = None;
    for client in subscribers {
        if let Some(session) = router.sessions.get(client)
            && session
                .outbox
                .try_send(Outbound::Publish(p.clone()))
                .is_err()
        {
            let _ = session.outbox.try_send(Outbound::Disconnect {
                code: Reason::QuotaExceeded.code(),
                words: Some("this session reads more slowly than it is sent to".into()),
            });
        }
    }
}

fn lease_request(shared: &Shared, user: &User, name: &str, p: &Publish) -> Result<(), Outbound> {
    let refused = |words: &str| Outbound::Disconnect {
        code: Reason::NotAuthorized.code(),
        words: Some(words.to_owned()),
    };
    if !user.leases.iter().any(|l| l == name) {
        return Err(refused("this user may not hold that lease"));
    }
    let response = p.properties.iter().find_map(|q| match q {
        Property::ResponseTopic(t) => Some(t.clone()),
        _ => None,
    });
    let correlation = p.properties.iter().find_map(|q| match q {
        Property::CorrelationData(d) => Some(d.clone()),
        _ => None,
    });
    // Answered on the asker's own answer topic only: never into another box's.
    if response.as_deref() != Some(topics::answer(name, &user.name).as_str()) {
        return Err(refused(
            "a lease request names its own answer topic as its response topic",
        ));
    }
    let (reply, state) = {
        let Ok(mut router) = shared.router.lock() else {
            return Err(Outbound::Disconnect {
                code: Reason::Unspecified.code(),
                words: None,
            });
        };
        if !router.leases.has(name) {
            return Err(refused("this broker keeps no lease of that name"));
        }
        let (reply, state) = router.leases.handle(name, &user.name, &p.payload);
        if let Some(state) = &state {
            let kept = Publish {
                topic: topics::state(name),
                qos: 1,
                retain: true,
                dup: false,
                id: None,
                properties: Vec::new(),
                payload: serde_json::to_vec(state).unwrap_or_default(),
            };
            router.retained.insert(kept.topic.clone(), kept);
        }
        (reply, state)
    };
    let mut properties = Vec::new();
    if let Some(c) = correlation {
        properties.push(Property::CorrelationData(c));
    }
    route(
        shared,
        Publish {
            topic: topics::answer(name, &user.name),
            qos: 1,
            retain: false,
            dup: false,
            id: None,
            properties,
            payload: serde_json::to_vec(&reply).unwrap_or_default(),
        },
    );
    if let Some(state) = state {
        route(
            shared,
            Publish {
                topic: topics::state(name),
                qos: 1,
                retain: false,
                dup: false,
                id: None,
                properties: Vec::new(),
                payload: serde_json::to_vec(&state).unwrap_or_default(),
            },
        );
    }
    Ok(())
}
