//! RabbitMQ destination over AMQP 0-9-1 with publisher confirms. A batch is
//! reported delivered only after the broker confirmed every message of it.
use async_trait::async_trait;
use kyubi_core::{
    Envelope, LogId, Record, SeqId, adapter::*, adapter_sink::*, adapter_versions::*,
    connection_setup::*, credentials::CredentialValues,
};
use kyubi_sink_layout::{Field, Layout, Rules};
use kyubi_sink_process::{Error, server::Backend};
use std::{collections::BTreeMap, time::Duration};
use tokio::time::{Instant, timeout, timeout_at};

/// The AMQP 0-9-1 codec, shared with the RabbitMQ source package.
pub use kyubi_amqp_common::amqp;
mod simulator;
pub use simulator::simulate;

use amqp::{Method, Properties, Value, Wire};
use kyubi_amqp_common::client::{self, CHANNEL, Login, closed, expect};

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

/// An AMQP header table key this package may add: not one of the broker's `x-` keys.
fn header_name(name: &str) -> Result<(), String> {
    if name.len() >= 2 && name[..2].eq_ignore_ascii_case("x-") {
        return Err("x- headers are read by the broker".into());
    }
    Ok(())
}
const LAYOUT_RULES: Rules = Rules {
    allowed: &[
        Field::Log,
        Field::Key,
        Field::Sequence,
        Field::Kind,
        Field::SourceTime,
        Field::ObservedTime,
    ],
    required: &[],
    name: header_name,
};
/// The header layout: the shipped one when `site` is empty, else the site's file.
pub fn layout(site: &str) -> Result<Layout, String> {
    Layout::select(
        include_str!("../../../connectors/native-rabbitmq/layout.toml"),
        site,
        &LAYOUT_RULES,
    )
}
/// Channel identity a destination keys ordering by; the log id for log-wide records.
fn key(log: &LogId, envelope: &Envelope) -> String {
    match envelope.record() {
        Record::RawPayload(value) => value.channel.id().to_string(),
        Record::DataGap(gap) => gap.channel.to_string(),
        _ => log.to_string(),
    }
}
/// The layout's header table for one envelope, in layout order: text as long strings,
/// the sequence and times as signed 64-bit integers; a time the record lacks is left out.
pub fn headers(layout: &Layout, log: &LogId, envelope: &Envelope) -> Vec<(String, Value)> {
    layout
        .outputs()
        .iter()
        .filter_map(|output| {
            let text = |text: String| Value::LongStr(text.into_bytes());
            let value = match output.field {
                Field::Log => text(log.to_string()),
                Field::Key => text(key(log, envelope)),
                Field::Kind => text(kyubi_sink_layout::kind(envelope)),
                Field::Sequence => Value::I64(i64::try_from(envelope.id().get()).ok()?),
                Field::SourceTime | Field::ObservedTime | Field::Evidence => {
                    Value::I64(kyubi_sink_layout::time(output.field, envelope)?)
                }
            };
            Some((output.name.clone(), value))
        })
        .collect()
}

/// Checked destination settings.
#[derive(Clone)]
struct Settings {
    endpoint: String,
    virtual_host: String,
    exchange: String,
    routing_key: String,
    login: Login,
    layout: Layout,
}
fn settings(draft: &SetupDraft) -> Result<Settings, Error> {
    declaration()
        .map_err(Error::Detail)?
        .validate_draft_details(draft)
        .map_err(Error::Detail)?;
    compatibility()
        .map_err(Error::Detail)?
        .check_selection(draft)
        .map_err(Error::Detail)?;
    let value = |name: &str| draft.values.get(name).map(String::as_str).unwrap_or("");
    let endpoint = value("endpoint");
    client::check_endpoint(endpoint).map_err(Error::Detail)?;
    for (name, label) in [
        ("virtual_host", "Virtual host"),
        ("exchange", "Exchange"),
        ("routing_key", "Routing key"),
    ] {
        client::check_name(label, value(name)).map_err(Error::Detail)?;
    }
    if value("virtual_host").is_empty() || value("routing_key").is_empty() {
        return Err(Error::Detail(
            "Virtual host and routing key are required".into(),
        ));
    }
    let login = client::login(
        value("authentication"),
        value("username"),
        value("password"),
    )
    .map_err(Error::Detail)?;
    Ok(Settings {
        endpoint: endpoint.into(),
        virtual_host: value("virtual_host").into(),
        exchange: value("exchange").into(),
        routing_key: value("routing_key").into(),
        login,
        layout: layout(value(kyubi_sink_layout::SETTING)).map_err(Error::Detail)?,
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

/// Destination session state.
#[derive(Default)]
pub struct Native {
    session: Option<Session>,
    opened: Option<(LogId, Settings, CredentialValues)>,
    peers: Vec<PeerVersion>,
}

async fn connect(
    settings: &Settings,
    credentials: &CredentialValues,
    policy: &Policy,
) -> Result<(Session, Option<String>), String> {
    let options = client::Options {
        endpoint: &settings.endpoint,
        virtual_host: &settings.virtual_host,
        login: settings.login,
        frame_bytes: policy.frame_bytes.get(),
        heartbeat_seconds: policy.heartbeat_seconds,
        capabilities: &[
            "publisher_confirms",
            "basic.nack",
            "authentication_failure_close",
        ],
    };
    let client::Connection {
        mut wire,
        frame_max,
        heartbeat,
        version,
    } = client::connect(&options, credentials)
        .await
        .map_err(|e| e.to_string())?;
    wire.send_method(CHANNEL, &Method::ConfirmSelect).await?;
    expect(&mut wire, CHANNEL, |m| matches!(m, Method::ConfirmSelectOk))
        .await
        .map_err(|e| e.to_string())?;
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
        .await
        .map_err(|e| e.to_string())?;
    }
    Ok((
        Session {
            wire,
            frame_max,
            heartbeat,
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
        let properties = Properties {
            content_type: Some("application/octet-stream".into()),
            headers: Some(headers(&settings.layout, log, envelope)),
            raw_headers: None,
            delivery_mode: Some(2),
            message_id: Some(format!("{log_text}:{}", envelope.id().get())),
            timestamp: None,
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
        let expected = settings.login.fields();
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
        if outcome.is_ok() {
            outcome = client::keep_alive(&mut session.wire, session.heartbeat).await;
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
            let _ = timeout(wait, client::close(&mut session.wire)).await;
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
