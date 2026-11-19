//! RabbitMQ destination over AMQP 0-9-1 with publisher confirms. A batch is
//! reported delivered only after the broker confirmed every message of it.
use async_trait::async_trait;
use kyubi_core::{
    Envelope, LogId, Record, SeqId, adapter::*, adapter_sink::*, adapter_versions::*,
    connection_setup::*, credentials::CredentialValues,
};
use kyubi_sink_process::{Error, server::Backend};
use std::{collections::BTreeMap, time::Duration};
use tokio::{
    net::TcpStream,
    time::{Instant, timeout, timeout_at},
};

pub mod amqp;
mod simulator;
pub use simulator::simulate;

use amqp::{Close, Method, Properties, Value, Wire};

/// Connection budgets and simulator settings from the adjacent policy file.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    /// Simulator/server worker threads.
    pub runtime_threads: std::num::NonZeroUsize,
    /// Package-owned protocol namespace.
    pub namespace: String,
    /// Largest AMQP frame accepted or sent, including framing.
    pub frame_bytes: std::num::NonZeroUsize,
    /// Connect, login and channel setup deadline in milliseconds.
    pub timeout_ms: std::num::NonZeroU64,
    /// Heartbeat seconds offered to the server; 0 disables heartbeats.
    pub heartbeat_seconds: u16,
    /// How long close waits for the server's close-ok, in milliseconds.
    pub close_ms: std::num::NonZeroU64,
    /// Version the simulator announces.
    pub fixture_version: String,
    /// A version the package must refuse.
    pub unsupported_version: String,
    /// Routing key the simulator routes to its queue.
    pub simulator_routing_key: String,
    /// Routing key whose messages the simulator refuses with basic.nack.
    pub simulator_refuse_key: String,
}
/// Package connection policy.
pub fn policy() -> Result<Policy, String> {
    toml::from_str(include_str!(
        "../../../connectors/native-rabbitmq/policy.toml"
    ))
    .map_err(|e| e.to_string())
}
/// Package-owned destination budgets.
pub fn delivery() -> Result<DeliveryPolicy, String> {
    toml::from_str(include_str!(
        "../../../connectors/native-rabbitmq/delivery.toml"
    ))
    .map_err(|e| e.to_string())
}
/// Far-side declarations and served representations.
pub fn compatibility() -> Result<Compatibility, String> {
    toml::from_str(include_str!(
        "../../../connectors/native-rabbitmq/versions.toml"
    ))
    .map_err(|e| e.to_string())
}
/// Setup descriptor; protocol level and payload shape choices come from compatibility data.
pub fn declaration() -> Result<SetupAdapter, String> {
    Ok(compatibility()?.setup(
        toml::from_str(include_str!(
            "../../../connectors/native-rabbitmq/setup.toml"
        ))
        .map_err(|e| format!("{e}"))?,
    ))
}
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct CredentialMetadata {
    credentials: Vec<kyubi_core::credentials::CredentialDeclaration>,
}
fn credentials() -> Result<Vec<kyubi_core::credentials::CredentialDeclaration>, String> {
    toml::from_str::<CredentialMetadata>(include_str!(
        "../../../connectors/native-rabbitmq/credentials.toml"
    ))
    .map(|metadata| metadata.credentials)
    .map_err(|e| e.to_string())
}
/// The standard inventory/manifest builder.
pub fn manifest(path: String, sha256: String, bytes: u64) -> Result<AdapterManifest, String> {
    kyubi_sink_process::package::manifest(
        kyubi_sink_process::package::NativeArtifact {
            file: PackageFile {
                path,
                sha256,
                bytes,
            },
            version: env!("CARGO_PKG_VERSION").into(),
        },
        declaration()?,
        delivery()?,
        toml::from_str(include_str!(
            "../../../connectors/native-rabbitmq/rating.toml"
        ))
        .map_err(|e| format!("{e}"))?,
        credentials()?,
        vec![policy()?.namespace],
        compatibility()?,
    )
}

/// How the package logs in.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Login {
    Password,
    Anonymous,
}
/// Checked destination settings.
#[derive(Clone)]
struct Settings {
    endpoint: String,
    virtual_host: String,
    exchange: String,
    routing_key: String,
    login: Login,
}
fn settings(draft: &SetupDraft) -> Result<Settings, Error> {
    declaration()
        .map_err(Error::Detail)?
        .validate_draft_details(draft)
        .map_err(|e| Error::Detail(e.to_string()))?;
    compatibility()
        .map_err(Error::Detail)?
        .check_selection(draft)
        .map_err(|e| Error::Detail(e.to_string()))?;
    let value = |name: &str| draft.values.get(name).map(String::as_str).unwrap_or("");
    let endpoint = value("endpoint");
    let port = endpoint
        .rsplit_once(':')
        .filter(|(host, _)| !host.is_empty())
        .and_then(|(_, port)| port.parse::<u16>().ok())
        .filter(|port| *port != 0);
    if port.is_none()
        || endpoint.contains(['@', '/', '\\'])
        || endpoint.chars().any(char::is_whitespace)
    {
        return Err(Error::Detail(
            "Broker address must be host:port without credentials or a path".into(),
        ));
    }
    for (name, label) in [
        ("virtual_host", "Virtual host"),
        ("exchange", "Exchange"),
        ("routing_key", "Routing key"),
    ] {
        if value(name).len() > 255 || value(name).chars().any(char::is_control) {
            return Err(Error::Detail(format!(
                "{label} must be at most 255 bytes of text"
            )));
        }
    }
    if value("virtual_host").is_empty() || value("routing_key").is_empty() {
        return Err(Error::Detail(
            "Virtual host and routing key are required".into(),
        ));
    }
    let login = match value("authentication") {
        "password" => {
            if value("username").is_empty() || value("password").is_empty() {
                return Err(Error::Detail(
                    "Password login needs username and password references".into(),
                ));
            }
            Login::Password
        }
        "anonymous" => {
            if !value("username").is_empty() || !value("password").is_empty() {
                return Err(Error::Detail(
                    "Anonymous login takes no username or password references".into(),
                ));
            }
            Login::Anonymous
        }
        _ => return Err(Error::Detail("Unknown login choice".into())),
    };
    Ok(Settings {
        endpoint: endpoint.into(),
        virtual_host: value("virtual_host").into(),
        exchange: value("exchange").into(),
        routing_key: value("routing_key").into(),
        login,
    })
}

/// One open AMQP connection with a confirm-mode channel 1.
struct Session {
    wire: Wire,
    frame_max: usize,
    heartbeat: Duration,
    next_tag: u64,
    max_body: usize,
    /// False while a batch is in progress or after any failure; such a session is never reused.
    healthy: bool,
}
const CHANNEL: u16 = 1;

/// Destination session state.
#[derive(Default)]
pub struct Native {
    session: Option<Session>,
    opened: Option<(LogId, Settings, CredentialValues)>,
    peers: Vec<PeerVersion>,
}

fn closed(scope: &str, close: &Close) -> String {
    format!("RabbitMQ closed the {scope}: {close}")
}

/// Wait for one reply on `channel`, failing on a server close.
async fn expect(
    wire: &mut Wire,
    channel: u16,
    wanted: impl Fn(&Method) -> bool,
) -> Result<Method, String> {
    loop {
        let frame = wire.next_significant().await?;
        let method = amqp::method_of(&frame)?;
        match &method {
            Method::ConnectionClose(close) => {
                let _ = wire.send_method(0, &Method::ConnectionCloseOk).await;
                return Err(closed("connection", close));
            }
            Method::ChannelClose(close) => {
                let _ = wire
                    .send_method(frame.channel, &Method::ChannelCloseOk)
                    .await;
                return Err(closed("channel", close));
            }
            Method::ConnectionBlocked(_) | Method::ConnectionUnblocked => continue,
            _ if frame.channel == channel && wanted(&method) => return Ok(method),
            other => return Err(format!("unexpected AMQP reply {other:?}")),
        }
    }
}

async fn connect(
    settings: &Settings,
    credentials: &CredentialValues,
    policy: &Policy,
) -> Result<(Session, Option<String>), String> {
    let socket = TcpStream::connect(settings.endpoint.as_str())
        .await
        .map_err(|e| format!("cannot reach {}: {e}", settings.endpoint))?;
    socket.set_nodelay(true).map_err(|e| e.to_string())?;
    let mut wire = Wire::new(socket, policy.frame_bytes.get());
    wire.send(&amqp::PROTOCOL_HEADER).await?;
    let start = amqp::method_of(&wire.next_significant().await?)?;
    let Method::ConnectionStart {
        major: 0,
        minor: 9,
        properties,
        mechanisms,
        ..
    } = start
    else {
        return Err("server did not start an AMQP 0-9-1 connection".into());
    };
    let version = amqp::text(&properties, "version");
    let (mechanism, response) = match settings.login {
        Login::Password => {
            let get = |field: &str| {
                credentials
                    .get(field)
                    .map(|v| v.expose().to_owned())
                    .ok_or_else(|| format!("missing {field} credential"))
            };
            let mut response = vec![0];
            response.extend_from_slice(get("username")?.as_bytes());
            response.push(0);
            response.extend_from_slice(get("password")?.as_bytes());
            ("PLAIN", response)
        }
        Login::Anonymous => ("ANONYMOUS", Vec::new()),
    };
    if !mechanisms.split(' ').any(|offered| offered == mechanism) {
        return Err(format!(
            "server does not offer SASL {mechanism} login (offers: {mechanisms})"
        ));
    }
    let capabilities = [
        "publisher_confirms",
        "basic.nack",
        "authentication_failure_close",
    ]
    .into_iter()
    .map(|name| (name.to_owned(), Value::Bool(true)))
    .collect();
    let client = vec![
        ("product".into(), Value::LongStr(b"Kyubi".to_vec())),
        (
            "version".into(),
            Value::LongStr(env!("CARGO_PKG_VERSION").as_bytes().to_vec()),
        ),
        ("capabilities".into(), Value::Table(capabilities)),
    ];
    wire.send_method(
        0,
        &Method::ConnectionStartOk {
            properties: client,
            mechanism: mechanism.into(),
            response,
            locale: "en_US".into(),
        },
    )
    .await?;
    let tune = expect(&mut wire, 0, |m| {
        matches!(m, Method::ConnectionTune { .. } | Method::ConnectionSecure)
    })
    .await
    .map_err(|e| format!("login with SASL {mechanism} was refused: {e}"))?;
    let Method::ConnectionTune {
        frame_max,
        heartbeat,
        ..
    } = tune
    else {
        return Err("server asked for a SASL challenge this package does not answer".into());
    };
    let ours = policy.frame_bytes.get();
    let frame_max = match frame_max as usize {
        0 => ours,
        theirs => theirs.min(ours),
    };
    if frame_max < amqp::MIN_FRAME {
        return Err(format!(
            "server frame_max {frame_max} is below the AMQP minimum"
        ));
    }
    let heartbeat = match (policy.heartbeat_seconds, heartbeat) {
        (0, _) => 0,
        (ours, 0) => ours,
        (ours, theirs) => ours.min(theirs),
    };
    wire.set_limit(frame_max);
    wire.send_method(
        0,
        &Method::ConnectionTuneOk {
            channel_max: 1,
            frame_max: u32::try_from(frame_max).map_err(|_| "frame_max too large")?,
            heartbeat,
        },
    )
    .await?;
    wire.send_method(
        0,
        &Method::ConnectionOpen {
            vhost: settings.virtual_host.clone(),
        },
    )
    .await?;
    expect(&mut wire, 0, |m| matches!(m, Method::ConnectionOpenOk)).await?;
    wire.send_method(CHANNEL, &Method::ChannelOpen).await?;
    expect(&mut wire, CHANNEL, |m| matches!(m, Method::ChannelOpenOk)).await?;
    wire.send_method(CHANNEL, &Method::ConfirmSelect).await?;
    expect(&mut wire, CHANNEL, |m| matches!(m, Method::ConfirmSelectOk)).await?;
    if !settings.exchange.is_empty() {
        wire.send_method(
            CHANNEL,
            &Method::ExchangeDeclare {
                exchange: settings.exchange.clone(),
                kind: "direct".into(),
                passive: true,
                durable: false,
            },
        )
        .await?;
        expect(&mut wire, CHANNEL, |m| {
            matches!(m, Method::ExchangeDeclareOk)
        })
        .await?;
    }
    Ok((
        Session {
            wire,
            frame_max,
            heartbeat: Duration::from_secs(heartbeat.into()),
            next_tag: 1,
            max_body: delivery()?.request_bytes.get(),
            healthy: true,
        },
        version,
    ))
}

impl Native {
    async fn reconnect(&mut self) -> Result<(), Error> {
        self.session = None;
        let (_, settings, credentials) = self.opened.as_ref().ok_or(Error::Protocol)?;
        let policy = policy().map_err(Error::Detail)?;
        let (session, version) = timeout(
            Duration::from_millis(policy.timeout_ms.get()),
            connect(settings, credentials, &policy),
        )
        .await
        .map_err(|_| Error::Timeout)?
        .map_err(|e| Error::destination(e, credentials))?;
        self.peers = vec![PeerVersion {
            label: compatibility().map_err(Error::Detail)?.speaks[0]
                .label
                .clone(),
            version,
        }];
        self.session = Some(session);
        Ok(())
    }
}

/// Publish one batch and wait for every confirm.
async fn publish(
    session: &mut Session,
    settings: &Settings,
    log: &LogId,
    envelopes: &[Envelope],
    in_flight: usize,
) -> Result<(), String> {
    // Unconfirmed delivery tags and the sequence each one carries.
    let mut pending: BTreeMap<u64, u64> = BTreeMap::new();
    let method = Method::BasicPublish {
        exchange: settings.exchange.clone(),
        routing_key: settings.routing_key.clone(),
        mandatory: true,
    };
    let log_text = log.to_string();
    for envelope in envelopes {
        while pending.len() >= in_flight {
            settle(session, &mut pending).await?;
        }
        let key = match envelope.record() {
            Record::RawPayload(value) => value.channel.id().to_string(),
            Record::DataGap(gap) => gap.channel.to_string(),
            _ => log_text.clone(),
        };
        let properties = Properties {
            content_type: Some("application/octet-stream".into()),
            headers: Some(vec![
                (
                    "kyubi-log".into(),
                    Value::LongStr(log_text.as_bytes().to_vec()),
                ),
                ("kyubi-key".into(), Value::LongStr(key.into_bytes())),
            ]),
            delivery_mode: Some(2),
            message_id: Some(format!("{log_text}:{}", envelope.id().get())),
        };
        let mut out = Vec::new();
        amqp::content_frames(
            &mut out,
            CHANNEL,
            &method,
            &properties,
            &envelope.to_bytes(),
            session.frame_max,
        )?;
        session.wire.send(&out).await?;
        pending.insert(session.next_tag, envelope.id().get());
        session.next_tag += 1;
    }
    while !pending.is_empty() {
        settle(session, &mut pending).await?;
    }
    Ok(())
}

/// Read one significant frame and apply it to the unconfirmed set.
async fn settle(session: &mut Session, pending: &mut BTreeMap<u64, u64>) -> Result<(), String> {
    let wire = &mut session.wire;
    let frame = wire.next_significant().await?;
    let method = amqp::method_of(&frame)?;
    match method {
        Method::BasicAck {
            delivery_tag,
            multiple,
        } if frame.channel == CHANNEL => {
            if multiple {
                pending.retain(|tag, _| *tag > delivery_tag);
            } else {
                pending.remove(&delivery_tag);
            }
            Ok(())
        }
        Method::BasicNack { delivery_tag, .. } if frame.channel == CHANNEL => {
            let sequence = pending
                .get(&delivery_tag)
                .map_or_else(|| "a message".into(), |s| format!("sequence {s}"));
            Err(format!("RabbitMQ refused {sequence} (basic.nack)"))
        }
        Method::BasicReturn {
            reply, routing_key, ..
        } if frame.channel == CHANNEL => {
            let (properties, _) = wire.content(CHANNEL, session.max_body).await?;
            let message = properties.message_id.unwrap_or_default();
            Err(format!(
                "RabbitMQ returned message {message} as unroutable (routing key {routing_key}): {reply}"
            ))
        }
        Method::ConnectionClose(close) => {
            let _ = wire.send_method(0, &Method::ConnectionCloseOk).await;
            Err(closed("connection", &close))
        }
        Method::ChannelClose(close) => {
            let _ = wire
                .send_method(frame.channel, &Method::ChannelCloseOk)
                .await;
            Err(closed("channel", &close))
        }
        Method::ConnectionBlocked(_) | Method::ConnectionUnblocked => Ok(()),
        other => Err(format!("unexpected AMQP frame while confirming: {other:?}")),
    }
}

#[async_trait]
impl Backend for Native {
    fn peer_versions(&self) -> Vec<PeerVersion> {
        self.peers.clone()
    }
    async fn validate(&mut self, draft: SetupDraft) -> Result<(), Error> {
        settings(&draft).map(|_| ())
    }
    async fn open(
        &mut self,
        log: LogId,
        draft: SetupDraft,
        _: Vec<MappingRow>,
        credentials: CredentialValues,
    ) -> Result<(), Error> {
        let settings = settings(&draft)?;
        let expected: &[&str] = match settings.login {
            Login::Password => &["password", "username"],
            Login::Anonymous => &[],
        };
        if !credentials
            .keys()
            .map(String::as_str)
            .eq(expected.iter().copied())
        {
            return Err(Error::Protocol);
        }
        self.opened = Some((log, settings, credentials));
        self.reconnect().await
    }
    async fn deliver(&mut self, envelopes: Vec<Envelope>) -> Result<SeqId, Error> {
        let through = envelopes.last().ok_or(Error::Protocol)?.id();
        if !self.session.as_ref().is_some_and(|s| s.healthy) {
            self.reconnect().await?;
        }
        let policy = delivery().map_err(Error::Detail)?;
        // Leave half of the host's exchange deadline for reporting the cause.
        let deadline =
            Instant::now() + Duration::from_millis(policy.ack_timeout_ms.get().div_ceil(2));
        let (log, settings, credentials) = self.opened.as_ref().ok_or(Error::Protocol)?;
        let session = self.session.as_mut().ok_or(Error::Io)?;
        session.healthy = false;
        let result = timeout_at(
            deadline,
            publish(session, settings, log, &envelopes, policy.in_flight.get()),
        )
        .await;
        match result {
            Ok(Ok(())) => {
                session.healthy = true;
                Ok(through)
            }
            Ok(Err(cause)) => {
                self.session = None;
                Err(Error::destination(cause, credentials))
            }
            Err(_) => {
                self.session = None;
                Err(Error::Timeout)
            }
        }
    }
    async fn maintain(&mut self) -> Result<(), Error> {
        let Some(session) = self.session.as_mut().filter(|s| s.healthy) else {
            return Ok(());
        };
        let credentials = self.opened.as_ref().map(|(_, _, c)| c);
        let fail = |cause: String| match credentials {
            Some(credentials) => Error::destination(cause, credentials),
            None => Error::Detail(cause),
        };
        let mut outcome = Ok(());
        loop {
            match session.wire.ready() {
                Ok(None) => break,
                Ok(Some(frame)) if frame.kind == amqp::HEARTBEAT => {}
                Ok(Some(frame)) => {
                    match amqp::method_of(&frame) {
                        Ok(Method::ConnectionBlocked(_) | Method::ConnectionUnblocked) => {}
                        Ok(Method::ConnectionClose(close)) => {
                            let _ = session
                                .wire
                                .send_method(0, &Method::ConnectionCloseOk)
                                .await;
                            outcome = Err(closed("connection", &close));
                        }
                        Ok(Method::ChannelClose(close)) => {
                            let _ = session
                                .wire
                                .send_method(frame.channel, &Method::ChannelCloseOk)
                                .await;
                            outcome = Err(closed("channel", &close));
                        }
                        Ok(other) => outcome = Err(format!("unexpected idle AMQP frame {other:?}")),
                        Err(e) => outcome = Err(e),
                    }
                    if outcome.is_err() {
                        break;
                    }
                }
                Err(e) => {
                    outcome = Err(e);
                    break;
                }
            }
        }
        if outcome.is_ok() && !session.heartbeat.is_zero() {
            if session.wire.last_read.elapsed() > session.heartbeat * 2 {
                outcome = Err("RabbitMQ missed two heartbeats".into());
            } else if session.wire.last_write.elapsed() >= session.heartbeat / 2 {
                let mut out = Vec::new();
                amqp::frame(&mut out, amqp::HEARTBEAT, 0, &[]).map_err(Error::Detail)?;
                outcome = session.wire.send(&out).await;
            }
        }
        outcome.map_err(|cause| {
            let error = fail(cause);
            self.session = None;
            error
        })
    }
    async fn close(&mut self) -> Result<(), Error> {
        if let Some(mut session) = self.session.take().filter(|s| s.healthy) {
            let wait = Duration::from_millis(policy().map_err(Error::Detail)?.close_ms.get());
            let _ = timeout(wait, async {
                session
                    .wire
                    .send_method(
                        0,
                        &Method::ConnectionClose(Close {
                            code: 200,
                            text: "Goodbye".into(),
                            class: 0,
                            method: 0,
                        }),
                    )
                    .await?;
                loop {
                    let frame = session.wire.next_significant().await?;
                    if frame.channel == 0
                        && amqp::method_of(&frame).is_ok_and(|m| m == Method::ConnectionCloseOk)
                    {
                        return Ok::<_, String>(());
                    }
                }
            })
            .await;
        }
        self.opened = None;
        Ok(())
    }
}

/// Standard private server, or this package's loopback simulator.
pub async fn run(args: &[String]) -> Result<(), String> {
    if args.first().is_some_and(|arg| arg == "--simulate") {
        let listener =
            tokio::net::TcpListener::bind(args.get(1).ok_or("Missing simulator endpoint")?)
                .await
                .map_err(|e| e.to_string())?;
        let receipts = std::path::PathBuf::from(args.get(2).ok_or("Missing receipts path")?);
        println!(
            "READY {}",
            listener.local_addr().map_err(|e| e.to_string())?
        );
        return simulate(
            listener,
            receipts,
            std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true)),
            policy()?.fixture_version,
        )
        .await;
    }
    if !args.is_empty() {
        return Err("Unexpected package arguments".into());
    }
    kyubi_sink_process::server::serve(
        tokio::io::stdin(),
        tokio::io::stdout(),
        &mut Native::default(),
        delivery()?,
    )
    .await
    .map_err(|e| e.to_string())
}
