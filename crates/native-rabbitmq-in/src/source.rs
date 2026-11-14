//! Source-v4 dispatch: settings, queue admission, streaming reads with
//! acknowledgement after durable sealing, and setup.
//!
//! Acknowledgement rule: only the exact sealed-through receipt permits basic.ack.
//! A synchronous AMQP barrier witnesses broker processing before the next boundary.
//! Delivery tags never cross connections; verified WAL message identities reconcile
//! already sealed redeliveries after a lost receipt.
//! When a connection ends, the broker requeues every unacknowledged delivery
//! and hands it out again flagged as redelivered: the source may repeat after
//! a crash or reconnect, it never skips. The broker holds the read position,
//! so no local position file is kept.
//!
//! A repeat can also arrive as a new delivery that is not flagged: a RabbitMQ
//! Shovel publishes a message again after a broken link when the confirm of
//! the first copy was lost. In `record` payload mode every reading carries the
//! queue, the message-id and the exact header table, so such a repeat is
//! recognisable by queue and message-id (and byte-identical unless a hop
//! stamped a new header value, such as the shovel's `x-shovelled-timestamp`).
use crate::{
    Policy,
    amqp::{self, Frame, Method, Properties},
};
use async_trait::async_trait;
use base64::Engine as _;
use kyubi_amqp_common::client::{self, CHANNEL, Failure, Kind, Login};
use kyubi_core::{
    GapCause, QualityClass,
    adapter_source::*,
    adapter_versions::PeerVersion,
    connection_setup::{SetupDraft, SetupReport},
    credentials::CredentialValues,
    operations::LinkState,
};
use kyubi_source_process::server::{Backend, EventsBudget, RequestContext};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::time::{Instant, timeout, timeout_at};

/// Protocol-native status of a reading the broker delivered before (the
/// basic.deliver redelivered flag): a possible repeat of an earlier reading.
pub const REDELIVERED: u32 = 1;
/// Encodings an operator may declare for a queue channel.
const ENCODINGS: [&str; 3] = ["bytes", "utf8", "json"];
/// Client capabilities: the broker tells this consumer when its queue is deleted.
const CAPABILITIES: [&str; 2] = ["consumer_cancel_notify", "authentication_failure_close"];

/// What one reading carries.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Payload {
    /// The exact message body only (no identity, no headers).
    Value,
    /// One JSON object per message: queue, message-id, timestamp, headers, body.
    Record,
}

/// Validated connection settings.
struct Settings {
    endpoint: String,
    virtual_host: String,
    login: Login,
    payload: Payload,
}
fn settings(draft: &SetupDraft) -> Result<Settings, SourceFailure> {
    crate::declaration()
        .map_err(|_| SourceFailure::Configuration)?
        .validate_draft_details(draft)
        .map_err(|_| SourceFailure::Configuration)?;
    let value = |key: &str| draft.values.get(key).map(String::as_str).unwrap_or("");
    let refuse = |_| SourceFailure::Configuration;
    client::check_endpoint(value("endpoint")).map_err(refuse)?;
    client::check_name("Virtual host", value("virtual_host")).map_err(refuse)?;
    if value("virtual_host").is_empty() {
        return Err(SourceFailure::Configuration);
    }
    let login = client::login(
        value("authentication"),
        value("username"),
        value("password"),
    )
    .map_err(refuse)?;
    let payload = match value("payload") {
        "value" => Payload::Value,
        "record" => Payload::Record,
        _ => return Err(SourceFailure::Configuration),
    };
    Ok(Settings {
        endpoint: value("endpoint").into(),
        virtual_host: value("virtual_host").into(),
        login,
        payload,
    })
}
/// One message as a reading in `record` payload mode. The field order is fixed
/// and nothing delivery-specific (tag, redelivered flag) is in it, so the same
/// message delivered again gives the same bytes; the redelivered flag is the
/// reading's status instead.
#[derive(serde::Serialize)]
struct RecordJson<'a> {
    queue: &'a str,
    message_id: Option<&'a str>,
    timestamp: Option<u64>,
    /// The exact header field table, base64; never interpreted, so a header of
    /// any type is carried.
    headers: Option<String>,
    body: String,
}
fn record_json(queue: &str, properties: &Properties, body: &[u8]) -> Option<Vec<u8>> {
    let encode = |bytes: &[u8]| base64::engine::general_purpose::STANDARD.encode(bytes);
    serde_json::to_vec(&RecordJson {
        queue,
        message_id: properties.message_id.as_deref(),
        timestamp: properties.timestamp,
        headers: properties.raw_headers.as_deref().map(encode),
        body: encode(body),
    })
    .ok()
}
/// A queue name RabbitMQ accepts: 1 to 255 bytes of text.
fn queue_name(queue: &str) -> bool {
    !queue.is_empty() && client::check_name("Queue", queue).is_ok()
}
fn admit_channels(
    policy: &Policy,
    payload: Payload,
    channels: &[WireChannel],
) -> Result<(), SourceFailure> {
    let mut seen = BTreeSet::new();
    for c in channels {
        let encoding = match payload {
            Payload::Record => c.encoding == "json",
            Payload::Value => ENCODINGS.contains(&c.encoding.as_str()),
        };
        if c.protocol.namespace != policy.namespace
            || !queue_name(&c.address)
            || !encoding
            || !c.settings.is_empty()
            || !seen.insert(c.address.as_str())
        {
            return Err(SourceFailure::Configuration);
        }
    }
    Ok(())
}
fn wall_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_millis()).ok())
        .unwrap_or(0)
}
fn policy() -> Result<Policy, SourceFailure> {
    crate::policy().map_err(|_| SourceFailure::Configuration)
}
fn refused(failure: &Failure) -> SourceFailure {
    match failure.kind {
        Kind::Authentication => SourceFailure::Authentication,
        Kind::Configuration => SourceFailure::Configuration,
        Kind::Unreachable | Kind::Lost => SourceFailure::Unreachable,
    }
}

/// (connection generation, delivery tag)
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
struct Identity {
    queue: String,
    id: String,
    content: String,
}
#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Checkpoint {
    sequence: u64,
    messages: BTreeSet<Identity>,
}
type Tag = (u64, u64);
/// One event waiting for the host, with the delivery it answers for.
struct Pending {
    event: WireEvent,
    tag: Option<Tag>,
}

/// One open connection consuming every selected queue on channel 1.
struct Link {
    wire: amqp::Wire,
    heartbeat: Duration,
    generation: u64,
    /// Consumer tag to selected channel index.
    consumers: BTreeMap<String, usize>,
}

struct Active {
    policy: Policy,
    settings: Settings,
    credentials: CredentialValues,
    channels: Vec<WireChannel>,
    link: Option<Link>,
    /// Generation of the newest connection attempt.
    generation: u64,
    version: Option<String>,
    retry: Instant,
    pending: VecDeque<Pending>,
    /// Last delivery handed to the host by the previous Read; acknowledged only after sealing.
    handed: Option<Tag>,
    offered: Option<String>,
    checkpoint: Checkpoint,
    identities: BTreeMap<Tag, Identity>,
    needs_barrier: bool,
    last_seen: Vec<i64>,
    stopping: bool,
    finished: bool,
    issue: Option<SourceFailure>,
}
impl Active {
    fn timeout(&self) -> Duration {
        Duration::from_millis(self.policy.timeout_ms.get())
    }
    fn push(&mut self, event: WireEvent, tag: Option<Tag>) {
        self.pending.push_back(Pending { event, tag });
    }
    fn gap(&self, index: usize, cause: GapCause) -> WireEvent {
        WireEvent::Gap {
            channel: self.channels[index].clone(),
            cause: cause.code(),
            last_seen_ms: self.last_seen[index],
            detected_at_ms: wall_ms(),
        }
    }
    /// Connection loss: one source-wide report per lost connection or failed attempt.
    /// Unacknowledged deliveries return from the broker, flagged redelivered.
    fn lost(&mut self) {
        self.link = None;
        self.push(
            WireEvent::Loss {
                cause: GapCause::Disconnected.code(),
            },
            None,
        );
        self.retry = Instant::now() + Duration::from_millis(self.policy.retry_ms.get());
        if self.stopping {
            self.finished = true;
        }
    }
    /// The declared encoding when the payload fits it, else bytes; never coerced.
    /// In `record` mode the payload is the message's JSON object.
    fn reading(
        &mut self,
        index: usize,
        properties: Properties,
        body: Vec<u8>,
        redelivered: bool,
        tag: Tag,
    ) {
        let payload = match self.settings.payload {
            Payload::Value => Some(body),
            Payload::Record => record_json(&self.channels[index].address, &properties, &body),
        };
        let Some(payload) = payload.filter(|p| p.len() <= self.policy.max_value_bytes.get()) else {
            let gap = self.gap(index, GapCause::EncodeFailure);
            self.push(gap, Some(tag));
            return;
        };
        let selected = self.channels[index].clone();
        let fits = match selected.encoding.as_str() {
            "utf8" => std::str::from_utf8(&payload).is_ok(),
            "json" => serde_json::from_slice::<serde::de::IgnoredAny>(&payload).is_ok(),
            _ => true,
        };
        let mut channel = selected.clone();
        if !fits {
            channel.encoding = "bytes".into();
        }
        self.last_seen[index] = wall_ms();
        let source_time_ms = properties
            .timestamp
            .and_then(|seconds| i64::try_from(seconds).ok())
            .and_then(|seconds| seconds.checked_mul(1000));
        self.push(
            WireEvent::Reading {
                selected,
                sample: WireSample {
                    channel,
                    payload,
                    source_time_ms,
                    quality: Some(QualityClass::Good.code()),
                    status: redelivered.then_some(REDELIVERED),
                },
            },
            Some(tag),
        );
    }
    /// Apply one incoming frame: deliveries and cancels become events; any other
    /// method is returned to the caller.
    async fn accept(&mut self, link: &mut Link, frame: Frame) -> Result<Option<Method>, Failure> {
        let method = amqp::method_of(&frame)?;
        if let Some(failure) = client::refusal(&mut link.wire, frame.channel, &method).await {
            return Err(failure);
        }
        match method {
            Method::BasicDeliver {
                tag,
                delivery_tag,
                redelivered,
                ..
            } => {
                let content = timeout(
                    self.timeout(),
                    link.wire
                        .content(frame.channel, self.policy.max_body_bytes.get()),
                )
                .await
                .map_err(|_| "AMQP message content did not arrive in time".to_owned())??;
                let index = *link
                    .consumers
                    .get(&tag)
                    .ok_or_else(|| format!("delivery for unknown consumer {tag}"))?;
                let (properties, body) = content;
                // After a terminal delivery fault, leave this and later tags at the broker.
                // Otherwise a later multiple-ACK could accidentally cover the bad message.
                if self.issue.is_some() {
                    return Ok(None);
                }
                let Some(id) = properties.message_id.as_ref().filter(|id| !id.is_empty()) else {
                    self.issue = Some(SourceFailure::Configuration);
                    self.finished = true;
                    self.stopping = true;
                    self.push(
                        WireEvent::Loss {
                            cause: GapCause::EncodeFailure.code(),
                        },
                        None,
                    );
                    return Ok(None);
                };
                let identity = Identity {
                    queue: self.channels[index].address.clone(),
                    id: id.clone(),
                    content: Sha256::digest(
                        record_json(&self.channels[index].address, &properties, &body)
                            .ok_or_else(|| "Cannot capture AMQP replay identity".to_owned())?,
                    )
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect(),
                };
                if redelivered && self.checkpoint.messages.contains(&identity) {
                    link.wire
                        .send_method(
                            CHANNEL,
                            &Method::BasicAck {
                                delivery_tag,
                                multiple: false,
                            },
                        )
                        .await?;
                    self.needs_barrier = true;
                    return Ok(None);
                }
                self.identities
                    .insert((link.generation, delivery_tag), identity);
                self.reading(
                    index,
                    properties,
                    body,
                    redelivered,
                    (link.generation, delivery_tag),
                );
                Ok(None)
            }
            Method::BasicCancel { tag } if link.consumers.contains_key(&tag) => {
                // The queue was deleted: report the loss and stop with a terminal issue.
                self.push(
                    WireEvent::Loss {
                        cause: GapCause::Disconnected.code(),
                    },
                    None,
                );
                self.issue = Some(SourceFailure::Configuration);
                self.stopping = true;
                self.finished = true;
                Ok(None)
            }
            Method::ConnectionBlocked(_) | Method::ConnectionUnblocked => Ok(None),
            other => Ok(Some(other)),
        }
    }
    /// Check every queue exists (passive declare), set prefetch, consume each one.
    async fn setup(&mut self, link: &mut Link) -> Result<(), Failure> {
        for channel in &self.channels {
            link.wire
                .send_method(
                    CHANNEL,
                    &Method::QueueDeclare {
                        queue: channel.address.clone(),
                        passive: true,
                        durable: false,
                    },
                )
                .await?;
            client::expect(&mut link.wire, CHANNEL, |m| {
                matches!(m, Method::QueueDeclareOk { .. })
            })
            .await?;
        }
        link.wire
            .send_method(
                CHANNEL,
                &Method::BasicQos {
                    prefetch_count: self.policy.prefetch.get(),
                },
            )
            .await?;
        client::expect(&mut link.wire, CHANNEL, |m| matches!(m, Method::BasicQosOk)).await?;
        for index in 0..self.channels.len() {
            let tag = format!("kyubi-{index}");
            link.consumers.insert(tag.clone(), index);
            link.wire
                .send_method(
                    CHANNEL,
                    &Method::BasicConsume {
                        queue: self.channels[index].address.clone(),
                        tag: tag.clone(),
                    },
                )
                .await?;
            // Deliveries of the queues consumed so far may arrive before this reply.
            loop {
                let frame = link.wire.next_significant().await?;
                match self.accept(link, frame).await? {
                    None => {}
                    Some(Method::BasicConsumeOk { tag: answered }) if answered == tag => break,
                    Some(other) => {
                        return Err(format!("unexpected AMQP reply {other:?}").into());
                    }
                }
            }
        }
        Ok(())
    }
    async fn connect(&mut self) -> Result<(), Failure> {
        let options = client::Options {
            endpoint: &self.settings.endpoint,
            virtual_host: &self.settings.virtual_host,
            login: self.settings.login,
            frame_bytes: self.policy.frame_bytes.get(),
            heartbeat_seconds: self.policy.heartbeat_seconds,
            capabilities: &CAPABILITIES,
        };
        let connection = client::connect(&options, &self.credentials).await?;
        self.generation += 1;
        let mut link = Link {
            wire: connection.wire,
            heartbeat: connection.heartbeat,
            generation: self.generation,
            consumers: BTreeMap::new(),
        };
        self.setup(&mut link).await?;
        self.version = connection.version;
        self.link = Some(link);
        Ok(())
    }
    async fn connect_bounded(&mut self) -> Result<(), Failure> {
        let wait = self.timeout();
        timeout(wait, self.connect()).await.unwrap_or_else(|_| {
            Err(Failure {
                kind: Kind::Unreachable,
                text: "RabbitMQ did not finish connection setup in time".into(),
            })
        })
    }
    /// Read whatever the broker sent: wait up to the pull time for the first
    /// delivery, then take only what already arrived.
    async fn pull(&mut self) {
        let Some(mut link) = self.link.take() else {
            return;
        };
        let until = Instant::now() + Duration::from_millis(self.policy.pull_ms.get());
        let outcome: Result<(), Failure> = loop {
            if self.finished {
                break Ok(());
            }
            let deadline = if self.pending.is_empty() {
                until
            } else {
                Instant::now()
            };
            let frame = match timeout_at(deadline, link.wire.next_significant()).await {
                Err(_) => break Ok(()),
                Ok(Err(cause)) => break Err(cause.into()),
                Ok(Ok(frame)) => frame,
            };
            match self.accept(&mut link, frame).await {
                Ok(None) => {}
                Ok(Some(other)) => {
                    break Err(format!("unexpected AMQP frame while consuming: {other:?}").into());
                }
                Err(failure) => break Err(failure),
            }
        };
        match outcome {
            Ok(()) => self.link = Some(link),
            Err(_) => self.lost(),
        }
    }
    async fn barrier(&mut self, link: &mut Link) -> Result<(), Failure> {
        while self.needs_barrier {
            self.needs_barrier = false;
            link.wire
                .send_method(
                    CHANNEL,
                    &Method::BasicQos {
                        prefetch_count: self.policy.prefetch.get(),
                    },
                )
                .await?;
            loop {
                let frame = timeout(self.timeout(), link.wire.next_significant())
                    .await
                    .map_err(|_| "AMQP receipt barrier timed out".to_owned())??;
                match self.accept(link, frame).await? {
                    Some(Method::BasicQosOk) => break,
                    None => {}
                    Some(_) => {
                        return Err("Unexpected AMQP receipt barrier reply".to_owned().into());
                    }
                }
            }
        }
        Ok(())
    }
    async fn sealed_through(&mut self, token: &str) -> Result<(), SourceFailure> {
        if self.offered.as_deref() != Some(token) {
            return Err(SourceFailure::Configuration);
        }
        let checkpoint: Checkpoint =
            serde_json::from_str(token).map_err(|_| SourceFailure::Configuration)?;
        let (generation, delivery_tag) = self.handed.ok_or(SourceFailure::Configuration)?;
        let mut link = self
            .link
            .take()
            .filter(|link| link.generation == generation)
            .ok_or(SourceFailure::Unreachable)?;
        self.checkpoint = checkpoint;
        link.wire
            .send_method(
                CHANNEL,
                &Method::BasicAck {
                    delivery_tag,
                    multiple: true,
                },
            )
            .await
            .map_err(|_| SourceFailure::Unreachable)?;
        self.needs_barrier = true;
        self.barrier(&mut link)
            .await
            .map_err(|_| SourceFailure::Unreachable)?;
        self.link = Some(link);
        self.identities
            .retain(|(g, tag), _| *g != generation || *tag > delivery_tag);
        self.handed = None;
        self.offered = None;
        Ok(())
    }
    async fn read(
        &mut self,
        limit: usize,
        ctx: RequestContext,
    ) -> Result<SourceResult, SourceFailure> {
        if limit == 0 {
            return Err(SourceFailure::Configuration);
        }
        if self.offered.is_some() {
            return Err(SourceFailure::Configuration);
        }
        if self.pending.is_empty() && !self.finished && !self.stopping {
            if self.link.is_none() {
                let pull = Duration::from_millis(self.policy.pull_ms.get());
                tokio::time::sleep_until(self.retry.min(Instant::now() + pull)).await;
                if Instant::now() >= self.retry
                    && let Err(failure) = self.connect_bounded().await
                {
                    self.push(
                        WireEvent::Notice {
                            notice: SourceNotice::ConnectionFailure {},
                        },
                        None,
                    );
                    self.lost();
                    if matches!(failure.kind, Kind::Authentication | Kind::Configuration) {
                        self.issue = Some(refused(&failure));
                        self.finished = true;
                    }
                }
            }
            self.pull().await;
        }
        if let Some(link) = self.link.as_mut()
            && client::keep_alive(&mut link.wire, link.heartbeat)
                .await
                .is_err()
        {
            self.lost();
        }
        if self.needs_barrier {
            let mut link = self.link.take().ok_or(SourceFailure::Unreachable)?;
            self.barrier(&mut link)
                .await
                .map_err(|_| SourceFailure::Unreachable)?;
            self.link = Some(link);
        }
        let mut budget = EventsBudget::positioned(ctx, self.policy.position_bytes.get())?;
        let mut events = Vec::new();
        let mut handed = None;
        let mut checkpoint = Checkpoint {
            sequence: self
                .checkpoint
                .sequence
                .checked_add(1)
                .ok_or(SourceFailure::Budget)?,
            messages: BTreeSet::new(),
        };
        while events.len() < limit {
            let Some(item) = self.pending.pop_front() else {
                break;
            };
            let mut candidate = checkpoint.clone();
            if let Some(tag) = item.tag {
                candidate.messages.insert(
                    self.identities
                        .get(&tag)
                        .ok_or(SourceFailure::Configuration)?
                        .clone(),
                );
            }
            let token =
                serde_json::to_string(&candidate).map_err(|_| SourceFailure::Configuration)?;
            if token.len() > self.policy.position_bytes.get() {
                self.pending.push_front(item);
                if events.is_empty() {
                    return Err(SourceFailure::Budget);
                }
                break;
            }
            if budget.admit(&item.event) {
                checkpoint = candidate;
                if let Some(tag) = item.tag {
                    handed = Some(tag);
                }
                events.push(item.event);
                continue;
            }
            if !events.is_empty() {
                self.pending.push_front(item);
                break;
            }
            // A single reading larger than the reply frame cannot be carried: report it
            // as an encode-failure gap for its channel rather than stalling or dropping it.
            let WireEvent::Reading { selected, .. } = &item.event else {
                return Err(SourceFailure::Budget);
            };
            let index = self
                .channels
                .iter()
                .position(|c| c == selected)
                .ok_or(SourceFailure::Budget)?;
            let gap = self.gap(index, GapCause::EncodeFailure);
            self.pending.push_front(Pending {
                event: gap,
                tag: item.tag,
            });
        }
        self.handed = handed;
        let finished = self.finished && self.pending.is_empty();
        let batch = SourceResult::Events {
            events,
            link: if self.link.is_some() {
                LinkState::Up
            } else {
                LinkState::Down
            },
            finished,
            issue: if finished { self.issue } else { None },
        };
        if handed.is_some() {
            let token =
                serde_json::to_string(&checkpoint).map_err(|_| SourceFailure::Configuration)?;
            self.offered = Some(token.clone());
            Ok(SourceResult::Positioned {
                batch: Box::new(batch),
                token,
            })
        } else {
            Ok(batch)
        }
    }
}

/// Package-local session. Exactly one open session per process.
#[derive(Default)]
pub struct Native {
    credentials: CredentialValues,
    active: Option<Active>,
}
impl Native {
    async fn dispatch(
        &mut self,
        operation: SourceOperation,
        ctx: RequestContext,
    ) -> Result<SourceResult, SourceFailure> {
        match operation {
            SourceOperation::Describe {} => Ok(SourceResult::Described {
                id: crate::declaration()
                    .map_err(|_| SourceFailure::Configuration)?
                    .id,
                version: env!("CARGO_PKG_VERSION").into(),
                capabilities: crate::capabilities(),
                protocols: vec![WireProtocol {
                    namespace: policy()?.namespace,
                }],
                credentials: crate::credentials().map_err(|_| SourceFailure::Configuration)?,
            }),
            SourceOperation::Validate { settings: draft } => {
                if self.active.is_some() {
                    return Err(SourceFailure::Configuration);
                }
                // Shape only: references are resolved by the host for Open, not here.
                let parsed = settings(&draft)?;
                let payload = match parsed.payload {
                    Payload::Value => "Message body only; message-id and headers are not kept",
                    Payload::Record => {
                        "Record object: queue, message-id, timestamp, headers, body (base64)"
                    }
                };
                Ok(SourceResult::Validated {
                    report: SetupReport {
                        summary: "Settings accepted; not activated".into(),
                        details: vec![
                            ("Broker".into(), parsed.endpoint),
                            ("Virtual host".into(), parsed.virtual_host),
                            ("Security".into(), "Plaintext: no TLS".into()),
                            ("Payload".into(), payload.into()),
                            (
                                "Acknowledgement".into(),
                                "After the host sends the matching sealed-through receipt; may repeat after a crash, never skips".into(),
                            ),
                        ],
                    },
                })
            }
            SourceOperation::Open {
                resume,
                purpose,
                settings: draft,
                channels,
                ..
            } => {
                if self.active.is_some() || purpose != SourcePurpose::Collect || channels.is_empty()
                {
                    return Err(SourceFailure::Configuration);
                }
                let policy = policy()?;
                let checkpoint = if let Some(token) = resume {
                    kyubi_core::source_position::validate_token(
                        &token,
                        policy.position_bytes.get(),
                    )
                    .map_err(|_| SourceFailure::Configuration)?;
                    serde_json::from_str(&token).map_err(|_| SourceFailure::Configuration)?
                } else {
                    Checkpoint::default()
                };
                let parsed = settings(&draft)?;
                admit_channels(&policy, parsed.payload, &channels)?;
                if !self.credentials.keys().map(String::as_str).eq(parsed
                    .login
                    .fields()
                    .iter()
                    .copied())
                {
                    return Err(SourceFailure::Configuration);
                }
                let now = wall_ms();
                let mut active = Active {
                    last_seen: vec![now; channels.len()],
                    policy,
                    settings: parsed,
                    credentials: std::mem::take(&mut self.credentials),
                    channels,
                    link: None,
                    generation: 0,
                    version: None,
                    retry: Instant::now(),
                    pending: VecDeque::new(),
                    handed: None,
                    offered: None,
                    checkpoint,
                    identities: BTreeMap::new(),
                    needs_barrier: false,
                    stopping: false,
                    finished: false,
                    issue: None,
                };
                active
                    .connect_bounded()
                    .await
                    .map_err(|failure| refused(&failure))?;
                self.active = Some(active);
                Ok(SourceResult::Opened {
                    link: LinkState::Up,
                })
            }
            SourceOperation::SealedThrough { token } => {
                self.active
                    .as_mut()
                    .ok_or(SourceFailure::Configuration)?
                    .sealed_through(&token)
                    .await?;
                Ok(SourceResult::SealedThrough {})
            }
            SourceOperation::Read { limit } => {
                self.active
                    .as_mut()
                    .ok_or(SourceFailure::Configuration)?
                    .read(limit, ctx)
                    .await
            }
            SourceOperation::StopIntake {} => {
                let active = self.active.as_mut().ok_or(SourceFailure::Configuration)?;
                // No new deliveries are taken; what already arrived drains through Read,
                // acknowledged only on a matching sealed-through receipt. Whatever is left unacknowledged at
                // Close goes back to the queue.
                active.stopping = true;
                active.finished = true;
                Ok(SourceResult::IntakeStopped {})
            }
            SourceOperation::Close {} => {
                if let Some(mut link) = self.active.take().and_then(|a| a.link) {
                    let wait = Duration::from_millis(policy()?.close_ms.get());
                    let _ = timeout(wait, client::close(&mut link.wire)).await;
                }
                Ok(SourceResult::Closed {})
            }
            _ => Err(SourceFailure::Unsupported),
        }
    }
}
#[async_trait]
impl Backend for Native {
    fn peer_versions(&self) -> Vec<PeerVersion> {
        let Ok(compatibility) = crate::compatibility() else {
            return Vec::new();
        };
        match &self.active {
            Some(active) => compatibility
                .speaks
                .iter()
                .map(|speaks| PeerVersion {
                    label: speaks.label.clone(),
                    version: if speaks.label == POSITION_LABEL {
                        Some(POSITION_VERSION.into())
                    } else {
                        active.version.clone()
                    },
                })
                .collect(),
            None => compatibility.unannounced(),
        }
    }
    fn wire_version(&self) -> u32 {
        CREDENTIAL_SOURCE_VERSION
    }
    fn open_credentials(&mut self, values: CredentialValues) -> Result<(), SourceFailure> {
        let declared = crate::credentials().map_err(|_| SourceFailure::Configuration)?;
        if values
            .keys()
            .any(|key| !declared.iter().any(|c| &c.field == key))
        {
            return Err(SourceFailure::Configuration);
        }
        self.credentials = values;
        Ok(())
    }
    async fn handle(&mut self, operation: SourceOperation, ctx: RequestContext) -> SourceResult {
        self.dispatch(operation, ctx)
            .await
            .unwrap_or_else(|reason| SourceResult::Failed { reason })
    }
    async fn shutdown(&mut self) -> Result<(), SourceFailure> {
        self.active = None;
        self.credentials = CredentialValues::new();
        Ok(())
    }
}
