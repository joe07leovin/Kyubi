//! One source-v4 package session for every subscribe-in protocol. A package
//! supplies only its `Protocol`: identity, subscriptions, decoding and discovery.
use crate::{Endpoint, Failure, Subscription};
use async_trait::async_trait;
use kyubi_core::{
    GapCause,
    adapter::ReadCapability,
    adapter_capabilities::DiscoveredChannel,
    adapter_source::*,
    connection_setup::{SetupAdapter, SetupDraft, SetupReport},
    credentials::{CredentialDeclaration, CredentialValues},
    operations::LinkState,
};
use kyubi_source_process::server::{Backend, EventsBudget, ReplyBudget, RequestContext};
use rumqttc::Publish;
use std::{collections::VecDeque, num::NonZeroU64, time::Duration};
use tokio::time::Instant;

/// Package-owned session budgets, read from the package's policy data.
#[derive(Clone, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    /// Package process worker threads.
    pub runtime_threads: std::num::NonZeroUsize,
    /// Package-owned channel namespace.
    pub namespace: String,
    /// MQTT keep-alive, whole seconds expressed in milliseconds.
    pub keep_alive_ms: NonZeroU64,
    /// Connect, CONNACK and SUBACK deadline.
    pub connect_timeout_ms: NonZeroU64,
    /// Longest wait inside one host read for the first message.
    pub pull_ms: NonZeroU64,
    /// Delay before reconnecting after a failure.
    pub retry_ms: NonZeroU64,
    /// Largest MQTT packet accepted or sent.
    pub max_packet_bytes: std::num::NonZeroUsize,
    /// Observation window for discovery.
    pub browse_ms: NonZeroU64,
    /// Most distinct channels one discovery returns before it is refused.
    pub browse_channels: std::num::NonZeroUsize,
    /// Fixture publisher period.
    pub fixture_period_ms: NonZeroU64,
    /// Fixture broker per-client queue.
    pub fixture_queue: std::num::NonZeroUsize,
}

impl Policy {
    /// Endpoint from reviewed settings and host-resolved credentials.
    pub fn endpoint(
        &self,
        settings: &SetupDraft,
        credentials: &CredentialValues,
    ) -> Result<Endpoint, SourceFailure> {
        let value = |key: &str| settings.values.get(key).filter(|v| !v.is_empty());
        let host = value("host").ok_or(SourceFailure::Configuration)?.clone();
        let port = value("port")
            .ok_or(SourceFailure::Configuration)?
            .parse::<u16>()
            .ok()
            .filter(|port| *port != 0)
            .ok_or(SourceFailure::Configuration)?;
        let client_id = value("client_id")
            .ok_or(SourceFailure::Configuration)?
            .clone();
        let login = match (credentials.get("username"), credentials.get("password")) {
            (Some(user), Some(password)) => {
                Some((user.expose().to_owned(), password.expose().to_owned()))
            }
            (None, None) => None,
            _ => return Err(SourceFailure::Configuration),
        };
        let keep_alive = Duration::from_millis(self.keep_alive_ms.get());
        if keep_alive < Duration::from_secs(1) || keep_alive.subsec_millis() != 0 {
            return Err(SourceFailure::Configuration);
        }
        Ok(Endpoint {
            host,
            port,
            client_id,
            keep_alive,
            login,
            max_packet_bytes: self.max_packet_bytes.get(),
            connect_timeout: Duration::from_millis(self.connect_timeout_ms.get()),
        })
    }
}

/// Standard source-v4 manifest for a subscribe-in package; all identity and
/// limits come from the package's own data files.
pub fn manifest(
    protocol: &dyn Protocol,
    file: kyubi_core::adapter::PackageFile,
    version: &str,
    rating: kyubi_core::adapter::SourceRating,
) -> Result<kyubi_core::adapter::AdapterManifest, String> {
    use kyubi_core::adapter::{
        AdapterManifest, CREDENTIAL_PACKAGE_VERSION, EntryPoint, ResourceKind,
    };
    let mut manifest = AdapterManifest::native(
        protocol.declaration()?,
        file,
        version,
        "source-v4",
        ResourceKind::Signals,
    )?;
    manifest.format_version = CREDENTIAL_PACKAGE_VERSION;
    manifest.compatibility = protocol.compatibility();
    manifest.protocols = vec![protocol.policy().namespace.clone()];
    manifest.capabilities = protocol.capabilities();
    manifest.position_bytes = protocol.replay_policy().map(|policy| policy.position_bytes);
    manifest.credentials = protocol.credentials();
    manifest.performance = Some(rating);
    if let EntryPoint::Native { arguments, .. } = &mut manifest.entry {
        *arguments = [
            "--request-bytes",
            "{request_bytes}",
            "--reply-bytes",
            "{response_bytes}",
            "--json-depth",
            "{json_depth}",
        ]
        .map(Into::into)
        .into();
    }
    manifest.validate_credentials()?;
    Ok(manifest)
}

/// Wall clock in milliseconds, as reported in gap evidence.
pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_millis()).ok())
        .unwrap_or(0)
}

/// Per-session decoding of received messages into ordered events.
pub trait Decoder: Send {
    /// Convert one message into events, in order. Never drop a selected value:
    /// report a value that cannot be represented as a gap instead.
    fn accept(&mut self, publish: Publish, out: &mut VecDeque<WireEvent>);
}

/// Everything protocol-specific about one subscribe-in package.
pub trait Protocol: Send + Sync {
    /// Installed implementation identity.
    fn id(&self) -> &str;
    /// Optional durable pending-batch replay; live-only protocols keep None.
    fn replay_policy(&self) -> Option<&crate::journal::ReplayPolicy> {
        None
    }
    /// Package policy.
    fn policy(&self) -> &Policy;
    /// Setup declaration validated before any session.
    fn declaration(&self) -> Result<SetupAdapter, String>;
    /// Declared credential requirements, identical to the manifest.
    fn credentials(&self) -> Vec<CredentialDeclaration>;
    /// Implemented read capabilities, identical to the manifest.
    fn capabilities(&self) -> Vec<ReadCapability>;
    /// Far-side declarations; observations are reported as not announced.
    fn compatibility(&self) -> kyubi_core::adapter_versions::Compatibility;
    /// Subscriptions covering exactly the selected channels; refuses an invalid selection.
    fn filters(
        &self,
        settings: &SetupDraft,
        channels: &[WireChannel],
    ) -> Result<Vec<String>, SourceFailure>;
    /// Fresh decoder for one connection.
    fn decoder(&self, settings: &SetupDraft, channels: &[WireChannel]) -> Box<dyn Decoder>;
    /// Discovery subscription.
    fn browse_filter(&self, settings: &SetupDraft) -> Result<String, SourceFailure>;
    /// Channels a message reveals, for discovery.
    fn discover(&self, settings: &SetupDraft, publish: &Publish) -> Vec<DiscoveredChannel>;
}

struct Active {
    settings: SetupDraft,
    channels: Vec<WireChannel>,
    purpose: SourcePurpose,
    endpoint: Endpoint,
    filters: Vec<String>,
    link: Option<(Subscription, Box<dyn Decoder>)>,
    retry: Instant,
    pending: VecDeque<WireEvent>,
    stopping: bool,
    finished: bool,
    issue: Option<SourceFailure>,
    discovery: Option<Vec<DiscoveredChannel>>,
    cursor: usize,
    journal: Option<crate::journal::Journal>,
    recovery_gap: bool,
}

/// Generic package backend over one `Protocol`.
pub struct Package<P> {
    protocol: P,
    credentials: CredentialValues,
    active: Option<Active>,
}

impl<P: Protocol> Package<P> {
    /// New idle package session.
    pub fn new(protocol: P) -> Self {
        Self {
            protocol,
            credentials: CredentialValues::new(),
            active: None,
        }
    }

    fn lost(active: &mut Active, retry: Duration) {
        active.link = None;
        active.pending.push_back(WireEvent::Loss {
            cause: GapCause::Disconnected.code(),
        });
        active.retry = Instant::now() + retry;
        if active.stopping {
            active.finished = true;
        }
    }

    async fn read(
        &mut self,
        limit: usize,
        ctx: RequestContext,
    ) -> Result<SourceResult, SourceFailure> {
        let policy = self.protocol.policy().clone();
        let active = self.active.as_mut().ok_or(SourceFailure::Configuration)?;
        if limit == 0 || active.purpose != SourcePurpose::Collect {
            return Err(SourceFailure::Configuration);
        }
        if let Some(journal) = active.journal.as_mut() {
            journal.ready()?;
            if let Some(mut batch) = journal.cached()? {
                // Replayed observations do not prove that the current network link is up.
                if let SourceResult::Positioned { batch, .. } = &mut batch
                    && let SourceResult::Events { link, .. } = batch.as_mut()
                {
                    *link = LinkState::Connecting;
                }
                return Ok(batch);
            }
        }
        let pull = Duration::from_millis(policy.pull_ms.get());
        let retry = Duration::from_millis(policy.retry_ms.get());
        if active.pending.is_empty() && !active.finished {
            if active.link.is_none() && !active.stopping {
                if Instant::now() < active.retry {
                    tokio::time::sleep_until(active.retry.min(Instant::now() + pull)).await;
                }
                if Instant::now() >= active.retry {
                    match Subscription::open(&active.endpoint, &active.filters).await {
                        Ok(subscription) => {
                            let decoder = self.protocol.decoder(&active.settings, &active.channels);
                            active.link = Some((subscription, decoder));
                        }
                        Err(failure) => {
                            active.pending.push_back(WireEvent::Notice {
                                notice: SourceNotice::ConnectionFailure {},
                            });
                            Self::lost(active, retry);
                            match failure {
                                Failure::Authentication => {
                                    active.issue = Some(SourceFailure::Authentication);
                                    active.finished = true;
                                }
                                Failure::Refused => {
                                    active.issue = Some(SourceFailure::Configuration);
                                    active.finished = true;
                                }
                                Failure::Unreachable | Failure::Lost => {}
                            }
                        }
                    }
                }
            }
            let until = Instant::now() + pull;
            while active.pending.is_empty() && !active.finished {
                let Some((subscription, decoder)) = active.link.as_mut() else {
                    break;
                };
                match subscription.next(until).await {
                    Ok(Some(publish)) => decoder.accept(publish, &mut active.pending),
                    Ok(None) => break,
                    Err(_) => Self::lost(active, retry),
                }
            }
            // Take what has already arrived too, up to this read's capacity, so the
            // rate never depends on one pipe round trip per message.
            while active.pending.len() < limit && !active.finished {
                let Some((subscription, decoder)) = active.link.as_mut() else {
                    break;
                };
                match subscription.next(Instant::now()).await {
                    Ok(Some(publish)) => decoder.accept(publish, &mut active.pending),
                    Ok(None) => break,
                    Err(_) => Self::lost(active, retry),
                }
            }
        }
        if active.recovery_gap && !active.pending.is_empty() {
            active.pending.push_front(WireEvent::Loss {
                cause: GapCause::Disconnected.code(),
            });
            active.recovery_gap = false;
        }
        let mut budget = if let Some(policy) = self.protocol.replay_policy() {
            EventsBudget::positioned(ctx, policy.position_bytes.get())?
        } else {
            EventsBudget::new(ctx)?
        };
        let mut events = Vec::new();
        while events.len() < limit {
            let Some(event) = active.pending.front() else {
                break;
            };
            if !budget.admit(event) {
                if events.is_empty() {
                    return Err(SourceFailure::Budget);
                }
                break;
            }
            if let Some(event) = active.pending.pop_front() {
                events.push(event);
            }
        }
        let finished = active.finished && active.pending.is_empty();
        let nonempty = !events.is_empty();
        let batch = SourceResult::Events {
            events,
            link: if active.link.is_some() {
                LinkState::Up
            } else {
                LinkState::Down
            },
            finished,
            issue: if finished { active.issue } else { None },
        };
        if nonempty && let Some(journal) = active.journal.as_mut() {
            journal.offer(batch)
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
        let policy = self.protocol.policy().clone();
        let active = self.active.as_mut().ok_or(SourceFailure::Configuration)?;
        let expected = (active.cursor != 0).then(|| active.cursor.to_string());
        if active.purpose != SourcePurpose::Browse || limit == 0 || cursor != expected {
            return Err(SourceFailure::Configuration);
        }
        if active.discovery.is_none() {
            let filter = self.protocol.browse_filter(&active.settings)?;
            let mut subscription = Subscription::open(&active.endpoint, &[filter])
                .await
                .map_err(|failure| match failure {
                    Failure::Authentication => SourceFailure::Authentication,
                    Failure::Refused => SourceFailure::Configuration,
                    Failure::Unreachable | Failure::Lost => SourceFailure::Unreachable,
                })?;
            let end = Instant::now() + Duration::from_millis(policy.browse_ms.get());
            let mut rows = std::collections::BTreeMap::new();
            while let Some(publish) = subscription
                .next(end)
                .await
                .map_err(|_| SourceFailure::Disconnected)?
            {
                for row in self.protocol.discover(&active.settings, &publish) {
                    if !rows.contains_key(&row.channel.address)
                        && rows.len() >= policy.browse_channels.get()
                    {
                        return Err(SourceFailure::Budget);
                    }
                    rows.insert(row.channel.address.clone(), row);
                }
            }
            active.discovery = Some(rows.into_values().collect());
        }
        let rows = active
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
        for row in rows.iter().skip(active.cursor).take(limit) {
            if !budget.admit_pair(&row.channel, row) {
                if channels.is_empty() {
                    return Err(SourceFailure::Budget);
                }
                break;
            }
            channels.push(row.channel.clone());
            names.push(row.clone());
        }
        active.cursor += channels.len();
        let complete = active.cursor == rows.len();
        Ok(SourceResult::Browsed {
            channels,
            names,
            issues: vec![],
            next: (!complete).then(|| active.cursor.to_string()),
            complete,
        })
    }

    fn validate(&self, settings: &SetupDraft) -> Result<(), SourceFailure> {
        self.protocol
            .declaration()
            .map_err(|_| SourceFailure::Configuration)?
            .validate_draft_details(settings)
            .map_err(|_| SourceFailure::Configuration)?;
        // Shape only: references are resolved by the host for Open, not here.
        let mut probe = settings.clone();
        probe.values.remove("username");
        probe.values.remove("password");
        self.protocol
            .policy()
            .endpoint(&probe, &CredentialValues::new())?;
        self.protocol.browse_filter(settings)?;
        Ok(())
    }

    async fn dispatch(
        &mut self,
        operation: SourceOperation,
        ctx: RequestContext,
    ) -> Result<SourceResult, SourceFailure> {
        match operation {
            SourceOperation::Describe {} => Ok(SourceResult::Described {
                id: self.protocol.id().into(),
                version: env!("CARGO_PKG_VERSION").into(),
                capabilities: self.protocol.capabilities(),
                protocols: vec![WireProtocol {
                    namespace: self.protocol.policy().namespace.clone(),
                }],
                credentials: self.protocol.credentials(),
            }),
            SourceOperation::Validate { settings } => {
                if self.active.is_some() {
                    return Err(SourceFailure::Configuration);
                }
                self.validate(&settings)?;
                Ok(SourceResult::Validated {
                    report: SetupReport {
                        summary: "Settings accepted; not activated".into(),
                        details: vec![],
                    },
                })
            }
            SourceOperation::Open {
                resume,
                connection,
                purpose,
                settings,
                channels,
                ..
            } => {
                if self.active.is_some() || purpose == SourcePurpose::History {
                    return Err(SourceFailure::Configuration);
                }
                self.validate(&settings)?;
                let endpoint = self
                    .protocol
                    .policy()
                    .endpoint(&settings, &self.credentials)?;
                let filters = if purpose == SourcePurpose::Collect {
                    self.protocol.filters(&settings, &channels)?
                } else {
                    Vec::new()
                };
                let journal = if purpose == SourcePurpose::Collect
                    && let Some(policy) = self.protocol.replay_policy()
                {
                    let root = std::env::var_os(DATA_DIRECTORY_ENV)
                        .map(std::path::PathBuf::from)
                        .ok_or(SourceFailure::Configuration)?;
                    let key = serde_json::to_string(&(connection, &settings, &channels))
                        .map_err(|_| SourceFailure::Configuration)?;
                    Some(crate::journal::Journal::open(
                        &root,
                        key,
                        resume.as_deref(),
                        policy,
                    )?)
                } else {
                    if resume.is_some() {
                        return Err(SourceFailure::Configuration);
                    }
                    None
                };
                let recovery_gap = resume.is_some()
                    || journal
                        .as_ref()
                        .is_some_and(|journal| journal.has_pending());
                self.active = Some(Active {
                    settings,
                    channels,
                    purpose,
                    endpoint,
                    filters,
                    link: None,
                    retry: Instant::now(),
                    pending: VecDeque::new(),
                    stopping: false,
                    finished: false,
                    issue: None,
                    discovery: None,
                    cursor: 0,
                    journal,
                    recovery_gap,
                });
                Ok(SourceResult::Opened {
                    link: LinkState::Connecting,
                })
            }
            SourceOperation::SealedThrough { token } => {
                self.active
                    .as_mut()
                    .and_then(|active| active.journal.as_mut())
                    .ok_or(SourceFailure::Configuration)?
                    .sealed_through(&token)?;
                Ok(SourceResult::SealedThrough {})
            }
            SourceOperation::Read { limit } => self.read(limit, ctx).await,
            SourceOperation::Browse { cursor, limit } => self.browse(cursor, limit, ctx).await,
            SourceOperation::StopIntake {} => {
                let active = self.active.as_mut().ok_or(SourceFailure::Configuration)?;
                active.stopping = true;
                // QoS 0 holds nothing for us at the broker: closing ends intake.
                active.link = None;
                active.finished = true;
                Ok(SourceResult::IntakeStopped {})
            }
            SourceOperation::Close {} => {
                self.active = None;
                Ok(SourceResult::Closed {})
            }
            _ => Err(SourceFailure::Unsupported),
        }
    }
}

#[async_trait]
impl<P: Protocol> Backend for Package<P> {
    fn peer_versions(&self) -> Vec<kyubi_core::adapter_versions::PeerVersion> {
        // MQTT 3.1.1 brokers announce no release; report that explicitly.
        self.protocol
            .compatibility()
            .unannounced()
            .into_iter()
            .map(|mut peer| {
                if peer.label == POSITION_LABEL {
                    peer.version = Some(POSITION_VERSION.into());
                }
                peer
            })
            .collect()
    }
    fn wire_version(&self) -> u32 {
        CREDENTIAL_SOURCE_VERSION
    }
    fn open_credentials(&mut self, values: CredentialValues) -> Result<(), SourceFailure> {
        if values
            .keys()
            .any(|key| !self.protocol.credentials().iter().any(|c| &c.field == key))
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

/// Package entry point: `--simulate 127.0.0.1:PORT` runs the loopback broker
/// with the fixture publisher, `--publish HOST:PORT` runs only the publisher
/// against another broker, and otherwise the package serves the host pipes.
pub async fn run<P: Protocol + 'static>(
    protocol: P,
    args: &[String],
    fixture: impl FnMut(bool) -> Vec<crate::publisher::Message> + Send + 'static,
    will: Option<rumqttc::LastWill>,
) -> Result<(), String> {
    let policy = protocol.policy().clone();
    let publisher = |host: String, port: u16| crate::Endpoint {
        host,
        port,
        client_id: format!("{}-fixture", policy.namespace),
        keep_alive: Duration::from_millis(policy.keep_alive_ms.get()),
        login: None,
        max_packet_bytes: policy.max_packet_bytes.get(),
        connect_timeout: Duration::from_millis(policy.connect_timeout_ms.get()),
    };
    let period = Duration::from_millis(policy.fixture_period_ms.get());
    match args.first().map(String::as_str) {
        Some("--simulate") => {
            let listener = tokio::net::TcpListener::bind(args.get(1).ok_or("Missing endpoint")?)
                .await
                .map_err(|e| e.to_string())?;
            let address = listener.local_addr().map_err(|e| e.to_string())?;
            let broker = tokio::spawn(crate::broker::serve(
                listener,
                crate::broker::Options {
                    max_packet_bytes: policy.max_packet_bytes.get(),
                    queue: policy.fixture_queue.get(),
                    login: None,
                },
            ));
            println!("READY {address}");
            let publishing = crate::publisher::run(
                publisher(address.ip().to_string(), address.port()),
                will,
                period,
                fixture,
            );
            tokio::select! {
                result = broker => result.map_err(|e| e.to_string())?,
                result = publishing => result,
            }
        }
        Some("--publish") => {
            let target = args.get(1).ok_or("Missing broker endpoint")?;
            let (host, port) = target.rsplit_once(':').ok_or("Expected HOST:PORT")?;
            let port = port.parse().map_err(|_| "Invalid port")?;
            println!("READY {target}");
            crate::publisher::run(publisher(host.into(), port), will, period, fixture).await
        }
        _ => {
            let limits = kyubi_source_process::server::arguments(args)?;
            kyubi_source_process::server::serve(
                tokio::io::stdin(),
                tokio::io::stdout(),
                &mut Package::new(protocol),
                limits,
            )
            .await
            .map_err(|e| e.to_string())
        }
    }
}
