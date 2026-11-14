//! Source-v4 dispatch: settings, channel admission, the pull loop, the durable read
//! position, discovery and loss reporting.
use crate::{
    Policy,
    jetstream::{ConsumerStorage, Delivery, Event, Fault, JetStream},
};
use async_trait::async_trait;
use kyubi_core::{
    GapCause, QualityClass,
    adapter_capabilities::DiscoveredChannel,
    adapter_source::*,
    adapter_versions::PeerVersion,
    connection_setup::{SetupDraft, SetupReport},
    credentials::CredentialValues,
    operations::LinkState,
};
use kyubi_nats_common::{
    client::{self, Auth, ConnectError},
    domain::Domain,
    wire,
};
use kyubi_source_position::Positions;
use kyubi_source_process::server::{Backend, EventsBudget, ReplyBudget, RequestContext};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    path::PathBuf,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::time::{Instant, timeout};

/// Encodings an operator may declare for a subject channel.
pub const ENCODINGS: [&str; 3] = ["bytes", "utf8", "json"];

fn policy() -> Result<Policy, SourceFailure> {
    crate::policy().map_err(|_| SourceFailure::Configuration)
}
fn wall_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_millis()).ok())
        .unwrap_or(0)
}

/// Validated connection settings.
#[derive(Clone)]
struct Settings {
    endpoint: String,
    stream: String,
    domain: Domain,
    authentication: String,
    client_name: String,
    consumer: ConsumerStorage,
}
fn settings(draft: &SetupDraft) -> Result<Settings, SourceFailure> {
    crate::declaration()
        .map_err(|_| SourceFailure::Configuration)?
        .validate_draft_details(draft)
        .map_err(|_| SourceFailure::Configuration)?;
    let value = |key: &str| draft.values.get(key).map(String::as_str).unwrap_or("");
    let stream = value("stream");
    let domain = Domain::parse(value("domain")).ok_or(SourceFailure::Configuration)?;
    if !client::valid_endpoint(value("endpoint"))
        || stream.is_empty()
        || !client::valid_stream(stream)
        || !Auth::consistent(value("authentication"), |key| !value(key).is_empty())
        || !client::valid_client_name(value("client_name"))
    {
        return Err(SourceFailure::Configuration);
    }
    let consumer = ConsumerStorage {
        replicas: value("consumer_replicas")
            .parse()
            .map_err(|_| SourceFailure::Configuration)?,
        memory: match value("consumer_storage") {
            "memory" => true,
            "file" => false,
            _ => return Err(SourceFailure::Configuration),
        },
    };
    Ok(Settings {
        endpoint: value("endpoint").into(),
        stream: stream.into(),
        domain,
        authentication: value("authentication").into(),
        client_name: value("client_name").into(),
        consumer,
    })
}
fn admit_channels(policy: &Policy, channels: &[WireChannel]) -> Result<(), SourceFailure> {
    let mut seen = BTreeSet::new();
    if channels.is_empty() {
        return Err(SourceFailure::Configuration);
    }
    for c in channels {
        if c.protocol.namespace != policy.namespace
            || !wire::valid_subject(&c.address)
            || !ENCODINGS.contains(&c.encoding.as_str())
            || !c.settings.is_empty()
            || !seen.insert(c.address.as_str())
        {
            return Err(SourceFailure::Configuration);
        }
    }
    Ok(())
}
/// The stored position of one stream inside this source's data directory. Each JetStream
/// domain is its own name space, so a stream in another domain has its own position.
fn position_key(settings: &Settings) -> String {
    match settings.domain.name() {
        None => format!("native-nats-in/stream/{}", settings.stream),
        Some(domain) => format!("native-nats-in/domain/{domain}/stream/{}", settings.stream),
    }
}

/// Why connecting failed, and whether retrying can help.
struct Refusal {
    reason: SourceFailure,
    terminal: bool,
}
impl From<ConnectError> for Refusal {
    fn from(error: ConnectError) -> Self {
        let (reason, terminal) = match &error {
            _ if error.is_authorization() => (SourceFailure::Authentication, true),
            ConnectError::Unsupported(_) => (SourceFailure::Unsupported, true),
            _ => (SourceFailure::Unreachable, false),
        };
        Self { reason, terminal }
    }
}
impl From<Fault> for Refusal {
    fn from(fault: Fault) -> Self {
        match fault {
            Fault::MissingStream => Self {
                reason: SourceFailure::Configuration,
                terminal: true,
            },
            Fault::Lost(_) | Fault::Api(..) => Self {
                reason: SourceFailure::Unreachable,
                terminal: false,
            },
        }
    }
}

/// One outstanding pull.
struct Pull {
    index: u64,
    delivered: usize,
    ends: Instant,
}
/// One logged-in connection and this session's consumer on it.
struct Link {
    stream: JetStream,
    consumer: Option<String>,
    pull: Option<Pull>,
}

struct Active {
    policy: Policy,
    purpose: SourcePurpose,
    settings: Settings,
    channels: Vec<WireChannel>,
    subjects: Vec<String>,
    index: BTreeMap<String, usize>,
    link: Option<Link>,
    /// Next stream sequence this session expects; `None` reads every stored message.
    next: Option<u64>,
    positions: Option<Positions>,
    /// Highest stream sequence returned by the previous Read, stored on the sealed-through receipt.
    handed: Option<u64>,
    offered: Option<String>,
    pending: VecDeque<(WireEvent, Option<u64>)>,
    last_seen: Vec<i64>,
    retry: Instant,
    stopping: bool,
    finished: bool,
    issue: Option<SourceFailure>,
    discovery: Option<Vec<DiscoveredChannel>>,
    cursor: usize,
}
impl Active {
    fn wait(&self) -> Duration {
        Duration::from_millis(self.policy.timeout_ms.get())
    }
    fn gap(&mut self, channel: usize, cause: GapCause, sequence: Option<u64>) {
        self.pending.push_back((
            WireEvent::Gap {
                channel: self.channels[channel].clone(),
                cause: cause.code(),
                last_seen_ms: self.last_seen[channel],
                detected_at_ms: wall_ms(),
            },
            sequence,
        ));
    }
    /// Connection loss: one source-wide loss report per failed attempt; the host keeps
    /// exactly one open gap per channel and counts the attempts.
    fn lost(&mut self) {
        self.link = None;
        self.pending.push_back((
            WireEvent::Loss {
                cause: GapCause::Disconnected.code(),
            },
            None,
        ));
        self.retry = Instant::now() + Duration::from_millis(self.policy.retry_ms.get());
        if self.stopping {
            self.finished = true;
        }
    }

    /// Connect and log in. `Ok(false)`: the announced version is outside the declared
    /// range; nothing was sent and the host refuses it with both versions.
    async fn connect(
        &mut self,
        credentials: &CredentialValues,
        peers: &mut Vec<PeerVersion>,
    ) -> Result<bool, Refusal> {
        let wait = self.wait();
        let compatibility = crate::compatibility().map_err(|_| Refusal {
            reason: SourceFailure::Configuration,
            terminal: true,
        })?;
        let greeting =
            client::greet(&self.settings.endpoint, self.policy.line_bytes.get(), wait).await?;
        *peers = compatibility
            .speaks
            .iter()
            .take(1)
            .map(|speaks| PeerVersion {
                label: speaks.label.clone(),
                version: Some(greeting.info.version.clone()),
            })
            .collect();
        peers.push(PeerVersion {
            label: POSITION_LABEL.into(),
            version: Some(POSITION_VERSION.into()),
        });
        if compatibility.check_peer(peers).is_err() {
            return Ok(false);
        }
        let auth =
            Auth::resolve(&self.settings.authentication, credentials).map_err(|_| Refusal {
                reason: SourceFailure::Configuration,
                terminal: true,
            })?;
        let connection = greeting
            .login(
                &auth,
                &self.settings.client_name,
                client::Limits {
                    line_bytes: self.policy.line_bytes.get(),
                    reply_bytes: self.policy.message_bytes.get(),
                    header_bytes: self.policy.header_bytes.get(),
                    timeout: wait,
                },
            )
            .await?;
        let mut link = Link {
            stream: JetStream::new(
                connection,
                &self.settings.stream,
                self.settings.domain.clone(),
                wait,
            ),
            consumer: None,
            pull: None,
        };
        // Refuse a missing stream now; Kyubi never creates one.
        link.stream.bounds().await?;
        self.link = Some(link);
        Ok(true)
    }

    /// Create this session's consumer from the expected sequence. Messages removed
    /// before they were read are reported first as overflow on every selected channel:
    /// the server cannot say which subjects they had.
    async fn consumer(&mut self) -> Result<(), Fault> {
        let inactive = Duration::from_millis(self.policy.inactive_threshold_ms.get());
        let Some(link) = self.link.as_mut() else {
            return Ok(());
        };
        let bounds = link.stream.bounds().await?;
        let mut lost = false;
        if let Some(next) = self.next {
            if next > bounds.last.saturating_add(1) {
                // The stream holds fewer sequences than were read: recreated or reset.
                lost = true;
                self.next = None;
            } else if bounds.oldest() > next {
                lost = true;
                self.next = Some(bounds.oldest());
            }
        }
        let name = link
            .stream
            .consumer(self.next, &self.subjects, inactive, &self.settings.consumer)
            .await?;
        link.consumer = Some(name);
        link.pull = None;
        if lost {
            for channel in 0..self.channels.len() {
                self.gap(channel, GapCause::Overflow, None);
            }
        }
        Ok(())
    }

    /// Keep one message as a reading (or a gap when too large), never skipping one.
    fn accept(&mut self, delivery: Delivery) {
        if self.next.is_some_and(|next| delivery.sequence < next) {
            return; // Already read in this session.
        }
        self.next = Some(delivery.sequence.saturating_add(1));
        let Some(&index) = self.index.get(&delivery.subject) else {
            return;
        };
        self.last_seen[index] = wall_ms();
        if delivery.payload.len() > self.policy.max_value_bytes.get() {
            self.gap(index, GapCause::EncodeFailure, Some(delivery.sequence));
            return;
        }
        let selected = self.channels[index].clone();
        let fits = match selected.encoding.as_str() {
            "utf8" => std::str::from_utf8(&delivery.payload).is_ok(),
            "json" => serde_json::from_slice::<serde::de::IgnoredAny>(&delivery.payload).is_ok(),
            _ => true,
        };
        let mut channel = selected.clone();
        if !fits {
            channel.encoding = "bytes".into();
        }
        self.pending.push_back((
            WireEvent::Reading {
                selected,
                sample: WireSample {
                    channel,
                    payload: delivery.payload,
                    source_time_ms: i64::try_from(delivery.time_ns / 1_000_000).ok(),
                    quality: Some(QualityClass::Good.code()),
                    status: None,
                },
            },
            Some(delivery.sequence),
        ));
    }

    /// Pull until something is pending or one long-poll period passed.
    async fn fetch(&mut self) -> Result<(), Fault> {
        let batch = self.policy.pull_batch.get();
        let poll = Duration::from_millis(self.policy.pull_ms.get());
        let deadline = Instant::now() + poll;
        loop {
            let has_consumer = self.link.as_ref().is_some_and(|l| l.consumer.is_some());
            if !has_consumer {
                self.consumer().await?;
            }
            let wait = self.wait();
            let Some(link) = self.link.as_mut() else {
                return Ok(());
            };
            let Some(consumer) = link.consumer.clone() else {
                return Ok(());
            };
            if link.pull.as_ref().is_none_or(|p| Instant::now() >= p.ends) {
                if self.pending.is_empty() && Instant::now() >= deadline {
                    return Ok(());
                }
                let index = link.stream.pull(&consumer, batch, poll).await?;
                link.pull = Some(Pull {
                    index,
                    delivered: 0,
                    ends: Instant::now() + poll + wait,
                });
            }
            let until = if self.pending.is_empty() {
                deadline
            } else {
                Instant::now()
            };
            let Some(event) = link.stream.next(until).await? else {
                return Ok(());
            };
            match event {
                Event::Data(delivery) => {
                    if delivery.consumer != consumer {
                        continue; // From an earlier consumer of this connection.
                    }
                    if let Some(pull) = link.pull.as_mut() {
                        pull.delivered += 1;
                        if pull.delivered >= batch {
                            link.pull = None;
                        }
                    }
                    self.accept(delivery);
                }
                Event::Status(index, code, description) => {
                    let current = link.pull.as_ref().is_some_and(|p| p.index == index);
                    let gone = code == 503
                        || (code == 409
                            && (description.contains("Deleted")
                                || description.contains("push based")));
                    if gone {
                        link.consumer = None;
                        link.pull = None;
                    } else if current && code != 100 {
                        link.pull = None;
                    }
                }
            }
        }
    }

    async fn release(&mut self) {
        let bound = Duration::from_millis(self.policy.pull_ms.get());
        if let Some(mut link) = self.link.take()
            && let Some(consumer) = link.consumer.take()
        {
            let _ = timeout(bound, link.stream.delete(&consumer)).await;
        }
    }

    async fn read(
        &mut self,
        limit: usize,
        ctx: RequestContext,
        credentials: &CredentialValues,
        peers: &mut Vec<PeerVersion>,
    ) -> Result<SourceResult, SourceFailure> {
        if limit == 0 || self.purpose != SourcePurpose::Collect {
            return Err(SourceFailure::Configuration);
        }
        if self.offered.is_some() {
            return Err(SourceFailure::Configuration);
        }
        if self.pending.is_empty() && !self.finished && !self.stopping {
            if self.link.is_none() {
                let poll = Duration::from_millis(self.policy.pull_ms.get());
                tokio::time::sleep_until(self.retry.min(Instant::now() + poll)).await;
                if Instant::now() >= self.retry {
                    match self.connect(credentials, peers).await {
                        Ok(true) => {}
                        Ok(false) => {
                            self.lost();
                            self.issue = Some(SourceFailure::Unsupported);
                            self.finished = true;
                        }
                        Err(refusal) => {
                            self.pending.push_back((
                                WireEvent::Notice {
                                    notice: SourceNotice::ConnectionFailure {},
                                },
                                None,
                            ));
                            self.lost();
                            if refusal.terminal {
                                self.issue = Some(refusal.reason);
                                self.finished = true;
                            }
                        }
                    }
                }
            }
            if self.link.is_some() {
                match self.fetch().await {
                    Ok(()) => {}
                    Err(Fault::MissingStream) => {
                        self.lost();
                        self.issue = Some(SourceFailure::Configuration);
                        self.finished = true;
                    }
                    Err(_) => self.lost(),
                }
            }
        }
        let mut budget = EventsBudget::positioned(ctx, self.policy.position_bytes.get())?;
        let mut events = Vec::new();
        let mut handed = None;
        while events.len() < limit {
            let Some((event, sequence)) = self.pending.pop_front() else {
                break;
            };
            if budget.admit(&event) {
                events.push(event);
                handed = handed.max(sequence);
                continue;
            }
            if !events.is_empty() {
                self.pending.push_front((event, sequence));
                break;
            }
            // A single reading larger than the reply frame cannot be carried: report it
            // as an encode-failure gap for its channel rather than stalling or dropping it.
            let WireEvent::Reading { selected, .. } = event else {
                return Err(SourceFailure::Budget);
            };
            let index = self
                .channels
                .iter()
                .position(|c| *c == selected)
                .ok_or(SourceFailure::Budget)?;
            self.gap(index, GapCause::EncodeFailure, sequence);
            if let Some(gap) = self.pending.pop_back() {
                self.pending.push_front(gap);
            }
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
        if let Some(sequence) = handed {
            let token = sequence.to_string();
            self.offered = Some(token.clone());
            Ok(SourceResult::Positioned {
                batch: Box::new(batch),
                token,
            })
        } else {
            Ok(batch)
        }
    }

    async fn browse(
        &mut self,
        cursor: Option<String>,
        limit: usize,
        ctx: RequestContext,
    ) -> Result<SourceResult, SourceFailure> {
        let expected = (self.cursor != 0).then(|| self.cursor.to_string());
        if self.purpose != SourcePurpose::Browse || limit == 0 || cursor != expected {
            return Err(SourceFailure::Configuration);
        }
        if self.discovery.is_none() {
            let link = self.link.as_mut().ok_or(SourceFailure::Unreachable)?;
            let subjects = link
                .stream
                .subjects(self.policy.browse_subjects.get())
                .await
                .map_err(|fault| Refusal::from(fault).reason)?
                .ok_or(SourceFailure::Budget)?;
            let mut rows = Vec::new();
            for (subject, count) in subjects {
                if !wire::valid_subject(&subject) {
                    continue;
                }
                let channel =
                    crate::channel(&subject, "bytes").map_err(|_| SourceFailure::Configuration)?;
                let mut path: Vec<String> = subject.split('.').map(Into::into).collect();
                let name = path.pop().unwrap_or_default();
                rows.push(DiscoveredChannel {
                    channel,
                    name,
                    display_name: format!("{subject} ({count} stored)"),
                    path,
                    properties: [("messages".to_owned(), count.to_string())].into(),
                    hints: Default::default(),
                });
            }
            self.discovery = Some(rows);
        }
        let rows = self
            .discovery
            .as_ref()
            .ok_or(SourceFailure::Configuration)?;
        let mut budget = ReplyBudget::new(
            ctx,
            SourceResult::Browsed {
                channels: vec![],
                names: vec![],
                issues: vec![],
                next: Some(usize::MAX.to_string()),
                complete: false,
            },
        )?;
        let mut channels = Vec::new();
        let mut names = Vec::new();
        for row in rows.iter().skip(self.cursor).take(limit) {
            if !budget.admit_pair(&row.channel, row) {
                if channels.is_empty() {
                    return Err(SourceFailure::Budget);
                }
                break;
            }
            channels.push(row.channel.clone());
            names.push(row.clone());
        }
        self.cursor += channels.len();
        let complete = self.cursor == rows.len();
        Ok(SourceResult::Browsed {
            channels,
            names,
            issues: vec![],
            next: (!complete).then(|| self.cursor.to_string()),
            complete,
        })
    }
}

/// Package-local session. Exactly one open session per process.
pub struct Native {
    data: Option<PathBuf>,
    credentials: CredentialValues,
    peers: Vec<PeerVersion>,
    active: Option<Active>,
}
impl Native {
    /// A session storing read positions under `data` (the package data directory).
    pub fn new(data: PathBuf) -> Self {
        Self {
            data: Some(data),
            credentials: CredentialValues::new(),
            peers: Vec::new(),
            active: None,
        }
    }
    /// A session whose data directory comes from the host invocation. Without one,
    /// collection is refused: positions could not be kept.
    pub fn from_environment() -> Result<Self, String> {
        let data = std::env::var_os(DATA_DIRECTORY_ENV).map(PathBuf::from);
        if data.as_ref().is_some_and(|path| !path.is_absolute()) {
            return Err("Package data path must be absolute".into());
        }
        Ok(Self {
            data,
            credentials: CredentialValues::new(),
            peers: Vec::new(),
            active: None,
        })
    }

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
                settings(&draft)?;
                Ok(SourceResult::Validated {
                    report: SetupReport {
                        summary: "Settings accepted; not activated".into(),
                        details: vec![
                            (
                                "Acknowledgements".into(),
                                "None: an ephemeral consumer that expects no acknowledgement"
                                    .into(),
                            ),
                            (
                                "Repeats".into(),
                                "May repeat after a crash, never skips".into(),
                            ),
                            ("Security".into(), "Plaintext NATS: no TLS".into()),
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
                if self.active.is_some() || purpose == SourcePurpose::History {
                    return Err(SourceFailure::Configuration);
                }
                let policy = policy()?;
                let parsed = settings(&draft)?;
                let (positions, next) = if purpose == SourcePurpose::Collect {
                    admit_channels(&policy, &channels)?;
                    let positions = Positions::new(
                        self.data.as_deref().ok_or(SourceFailure::Configuration)?,
                        policy.position_bytes.get(),
                    );
                    let stored = resume
                        .as_deref()
                        .map(|token| {
                            kyubi_core::source_position::validate_token(
                                token,
                                policy.position_bytes.get(),
                            )
                            .map_err(|_| SourceFailure::Configuration)?;
                            token
                                .parse::<u64>()
                                .map_err(|_| SourceFailure::Configuration)
                        })
                        .transpose()?;
                    (
                        Some(positions),
                        stored
                            .map(|s| s.checked_add(1).ok_or(SourceFailure::Budget))
                            .transpose()?,
                    )
                } else {
                    (None, None)
                };
                let mut active = Active {
                    subjects: channels.iter().map(|c| c.address.clone()).collect(),
                    index: channels
                        .iter()
                        .enumerate()
                        .map(|(i, c)| (c.address.clone(), i))
                        .collect(),
                    last_seen: vec![wall_ms(); channels.len()],
                    policy,
                    purpose,
                    settings: parsed,
                    channels,
                    link: None,
                    next,
                    positions,
                    handed: None,
                    offered: None,
                    pending: VecDeque::new(),
                    retry: Instant::now(),
                    stopping: false,
                    finished: false,
                    issue: None,
                    discovery: None,
                    cursor: 0,
                };
                let compatible = active
                    .connect(&self.credentials, &mut self.peers)
                    .await
                    .map_err(|refusal| refusal.reason)?;
                self.active = Some(active);
                Ok(SourceResult::Opened {
                    link: if compatible {
                        LinkState::Up
                    } else {
                        LinkState::Connecting
                    },
                })
            }
            SourceOperation::Browse { cursor, limit } => {
                self.active
                    .as_mut()
                    .ok_or(SourceFailure::Configuration)?
                    .browse(cursor, limit, ctx)
                    .await
            }
            SourceOperation::SealedThrough { token } => {
                let active = self.active.as_mut().ok_or(SourceFailure::Configuration)?;
                if active.offered.as_ref() != Some(&token) {
                    return Err(SourceFailure::Configuration);
                }
                let handed = active.handed.ok_or(SourceFailure::Configuration)?;
                active
                    .positions
                    .as_ref()
                    .ok_or(SourceFailure::Configuration)?
                    .save(&position_key(&active.settings), &handed.to_string())
                    .map_err(|_| SourceFailure::Uncertain)?;
                active.handed = None;
                active.offered = None;
                Ok(SourceResult::SealedThrough {})
            }
            SourceOperation::Read { limit } => {
                let active = self.active.as_mut().ok_or(SourceFailure::Configuration)?;
                active
                    .read(limit, ctx, &self.credentials, &mut self.peers)
                    .await
            }
            SourceOperation::StopIntake {} => {
                let active = self.active.as_mut().ok_or(SourceFailure::Configuration)?;
                // Nothing is held on the server: no acknowledgement is pending. Messages
                // already received drain through Read.
                active.stopping = true;
                active.finished = true;
                active.release().await;
                Ok(SourceResult::IntakeStopped {})
            }
            SourceOperation::Close {} => {
                if let Some(mut active) = self.active.take() {
                    active.release().await;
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
        self.peers.clone()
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
        if let Some(mut active) = self.active.take() {
            active.release().await;
        }
        self.credentials = CredentialValues::new();
        Ok(())
    }
}
