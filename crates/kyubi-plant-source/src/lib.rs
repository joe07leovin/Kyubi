//! Adapter-owned source lifecycle and bounded transport primitives. No protocol dispatch.
use async_trait::async_trait;
use kyubi_adapter_contract::{
    adapter::*, adapter_source::*, adapter_versions::*, connection_setup::*, operations::LinkState,
};
use kyubi_credentials::{CredentialDeclaration, CredentialPurpose, CredentialValues};
use kyubi_source_process::server::{Backend, EventsBudget, ReplyBudget, RequestContext};
use std::{
    collections::{BTreeSet, VecDeque},
    num::{NonZeroU64, NonZeroUsize},
    time::Duration,
};
/// Explicit budgets supplied by each concrete package.
#[derive(serde::Deserialize)]
pub struct Policy {
    /// Protocol namespace.
    pub namespace: String,
    /// Process runtime threads.
    pub runtime_threads: NonZeroUsize,
    /// Maximum device frame bytes.
    pub frame_bytes: NonZeroUsize,
    /// Whole exchange deadline in milliseconds.
    pub timeout_ms: NonZeroU64,
    /// Reference host pacing.
    pub poll_ms: NonZeroU64,
    /// Maximum declared/discovered channels.
    pub channels: NonZeroUsize,
    /// Maximum retained events.
    pub pending: NonZeroUsize,
    /// Bytes of one position the package names itself (a watermark); absent: a batch count.
    #[serde(default)]
    pub position_bytes: Option<NonZeroUsize>,
}
/// Decode reviewed runtime data in one shared place, with an explicit compiled default.
pub fn document<T: serde::de::DeserializeOwned>(key: &str, default: &str) -> Result<T, String> {
    kyubi_source_process::data::toml(key, default)
}
/// Translation bounds for one package, from its own policy.
pub fn limits(p: &Policy) -> kyubi_clr::Limits {
    kyubi_clr::Limits {
        document_bytes: p.frame_bytes.get(),
        message_bytes: p.frame_bytes.get(),
        // Package translation documents are flat tables.
        depth: 1,
        fields: p.channels.get(),
        channels: p.channels.get(),
        text_bytes: p.frame_bytes.get(),
    }
}
/// The package's reviewed value layouts (`layouts.toml`, or the compiled default), bounded by
/// its own policy, on the shared translation port.
pub fn layouts(default: &str, p: &Policy) -> Result<kyubi_clr::layout::Layouts, SourceFailure> {
    kyubi_clr::layout::Layouts::new(
        document("layouts.toml", default).map_err(config)?,
        &limits(p),
    )
    .map_err(config)
}
/// The package's reviewed flag-to-quality table (`flags.toml`, or the compiled default).
pub fn flags(default: &str, p: &Policy) -> Result<kyubi_clr::flags::FlagQuality, SourceFailure> {
    kyubi_clr::flags::FlagQuality::new(document("flags.toml", default).map_err(config)?, &limits(p))
        .map_err(config)
}
/// The package's reviewed status-text-to-quality table (`quality.toml`, or the compiled
/// default).
pub fn labels(default: &str, p: &Policy) -> Result<kyubi_clr::labels::LabelQuality, SourceFailure> {
    kyubi_clr::labels::LabelQuality::new(
        document("quality.toml", default).map_err(config)?,
        &limits(p),
    )
    .map_err(config)
}
/// Immutable package documents injected by the concrete adapter.
pub struct Documents {
    /// Setup form.
    pub setup: &'static str,
    /// Protocol limits.
    pub policy: &'static str,
    /// Version declarations.
    pub versions: &'static str,
    /// Reference rating.
    pub rating: &'static str,
    /// Ordered events rather than snapshots.
    pub events: bool,
}
impl Documents {
    /// Parse explicit policy.
    pub fn policy(&self) -> Result<Policy, String> {
        document("policy.toml", self.policy).map_err(|_| "Invalid package policy".into())
    }
    /// Parse typed form.
    pub fn declaration(&self) -> Result<SetupAdapter, String> {
        document("setup.toml", self.setup).map_err(|_| "Invalid setup declaration".into())
    }
    /// Declared far-side version evidence.
    pub fn compatibility(&self) -> Result<Compatibility, String> {
        document("versions.toml", self.versions).map_err(|_| "Invalid version declaration".into())
    }
    /// A package whose versions declare the source-position label confirms to its device
    /// only what the host reports sealed (see [`Driver::sealed`]).
    pub fn positioned(&self) -> bool {
        self.compatibility()
            .is_ok_and(|c| c.speaks.iter().any(|r| r.label == POSITION_LABEL))
    }
    /// Only implemented source capabilities.
    pub fn capabilities(&self) -> Vec<ReadCapability> {
        let mut caps = vec![
            ReadCapability::Read,
            ReadCapability::Browse,
            ReadCapability::Setup,
        ];
        if self.events {
            caps.push(ReadCapability::Subscribe);
        }
        if self.positioned() {
            caps.push(ReadCapability::SealedThrough);
        }
        caps
    }
    /// Explicit transient credential requirements from reference fields.
    pub fn credentials(&self) -> Result<Vec<CredentialDeclaration>, String> {
        Ok(self
            .declaration()?
            .fields
            .into_iter()
            .filter(|f| matches!(f.kind, SetupValueKind::Reference))
            .map(|f| CredentialDeclaration {
                field: f.id,
                purpose: CredentialPurpose::Password,
                value_max_bytes: f.max_bytes,
            })
            .collect())
    }
    /// Canonical package-owned point.
    pub fn channel(&self, address: &str, encoding: &str) -> Result<WireChannel, SourceFailure> {
        let ch = WireChannel {
            settings: Default::default(),
            protocol: WireProtocol {
                namespace: self.policy().map_err(config)?.namespace,
            },
            address: address.into(),
            encoding: encoding.into(),
        };
        ch.source_channel(&kyubi_core::DeviceId::new("point-check").map_err(config)?)
            .map_err(config)?;
        Ok(ch)
    }
    /// Validate typed fields and distinct, bounded point addresses.
    pub fn points(&self, s: &SetupDraft) -> Result<Vec<String>, SourceFailure> {
        self.declaration()
            .map_err(config)?
            .validate_draft_details(s)
            .map_err(config)?;
        let points: Vec<String> = serde_json::from_str(&s.values["points"]).map_err(config)?;
        if points.is_empty()
            || points.len() > self.policy().map_err(config)?.channels.get()
            || points.iter().collect::<BTreeSet<_>>().len() != points.len()
        {
            return Err(SourceFailure::Configuration);
        }
        Ok(points)
    }
    /// Standard installed native inventory, no engine registration.
    pub fn manifest(
        &self,
        path: String,
        sha256: String,
        bytes: u64,
    ) -> Result<AdapterManifest, String> {
        let credentials = self.credentials()?;
        let mut m = AdapterManifest::native(
            self.declaration()?,
            PackageFile {
                path,
                sha256,
                bytes,
            },
            env!("CARGO_PKG_VERSION"),
            if credentials.is_empty() {
                "source-v3"
            } else {
                "source-v4"
            },
            ResourceKind::Signals,
        )
        .map_err(|error| error.to_string())?;
        if !credentials.is_empty() {
            m.format_version = CREDENTIAL_PACKAGE_VERSION;
        }
        m.credentials = credentials;
        m.compatibility = self.compatibility()?;
        m.protocols = vec![self.policy()?.namespace];
        m.capabilities = self.capabilities();
        if self.positioned() {
            m.position_bytes = self
                .policy()?
                .position_bytes
                .or(NonZeroUsize::new(TOKEN_BYTES));
        }
        m.performance = Some(document("rating.toml", self.rating).map_err(|_| "Invalid rating")?);
        if let EntryPoint::Native { arguments, .. } = &mut m.entry {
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
        Ok(m)
    }
}
/// A batch token is a decimal counter; it never needs more bytes than this.
const TOKEN_BYTES: usize = u64::MAX.ilog10() as usize + 1;
/// Redacted configuration failure.
pub fn config<T>(_: T) -> SourceFailure {
    SourceFailure::Configuration
}
/// Redacted transport failure; the host seals loss and owns reconnect policy.
pub fn disconnected<T>(_: T) -> SourceFailure {
    SourceFailure::Disconnected
}
/// Positive bounded bytes for a lossless JSON payload.
pub fn json<T: serde::Serialize>(value: &T, limit: usize) -> Result<Vec<u8>, SourceFailure> {
    kyubi_process::encode_bounded(value, limit).map_err(|_| SourceFailure::Budget)
}
/// Exact binary rendering without numeric interpretation.
pub fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(out, "{b:02x}");
    }
    out
}
/// One native reading event, retaining device flags and time.
pub fn reading(
    channel: WireChannel,
    payload: Vec<u8>,
    time: Option<i64>,
    quality: Option<u8>,
    status: Option<u32>,
) -> WireEvent {
    WireEvent::Reading {
        selected: channel.clone(),
        sample: WireSample {
            channel,
            payload,
            source_time_ms: time,
            quality,
            status,
        },
    }
}
/// Only concrete packages know a protocol, its addresses, and wire behavior.
#[async_trait]
pub trait Driver: Send + Sized + 'static {
    /// Injected immutable metadata.
    fn documents() -> &'static Documents;
    /// Canonical declared points and semantic validation, with no device I/O.
    fn channels(settings: &SetupDraft) -> Result<Vec<WireChannel>, SourceFailure>;
    /// Open a read-only peer session and report only observed versions.
    async fn open(
        settings: &SetupDraft,
        credentials: &CredentialValues,
    ) -> Result<(Self, Vec<PeerVersion>), SourceFailure>;
    /// Poll a bounded set. Leave unreturned observations pending, never truncate.
    async fn poll(&mut self, selected: &[WireChannel]) -> Result<Vec<WireEvent>, SourceFailure>;
    /// Everything the last poll returned is sealed in the log, or there was nothing to seal.
    /// Send the device's delivery receipt here, never earlier. Called only for packages whose
    /// versions declare the source-position label; the default sends nothing.
    async fn sealed(&mut self) -> Result<(), SourceFailure> {
        Ok(())
    }
    /// Device discovery; default is explicitly declared points, not invented device inventory.
    async fn browse(&mut self, settings: &SetupDraft) -> Result<Vec<WireChannel>, SourceFailure> {
        Self::channels(settings)
    }
    /// Source names, folder paths and labelled metadata for what the last browse found
    /// (a database's foreign keys, for one). Default: none, the addresses stand alone.
    fn names(&self) -> Vec<kyubi_adapter_contract::adapter_capabilities::DiscoveredChannel> {
        vec![]
    }
    /// True when the package's position is far-side data (a table's watermark) that it names
    /// itself; otherwise the position is the count of sealed batches.
    const POSITIONS: bool = false;
    /// The position after `delivered` events of the current poll, when [`Self::POSITIONS`]:
    /// reading on from it after a restart gives exactly the events not yet delivered.
    fn position(&self, _delivered: usize) -> Result<String, SourceFailure> {
        Err(SourceFailure::Configuration)
    }
    /// Continue after a sealed position this package named, before the first poll.
    fn resume(&mut self, _position: &str) -> Result<(), SourceFailure> {
        Err(SourceFailure::Configuration)
    }
}
/// Generic source backend; it does not contain protocol identities or switches.
pub struct Native<D> {
    driver: Option<D>,
    settings: Option<SetupDraft>,
    selected: Vec<WireChannel>,
    pending: VecDeque<WireEvent>,
    catalog: Option<Vec<WireChannel>>,
    /// Names for the catalog, from the driver; may be empty.
    named: Vec<kyubi_adapter_contract::adapter_capabilities::DiscoveredChannel>,
    /// Events of the current poll handed out so far (a package-named position counts them).
    delivered: usize,
    /// A package-named position to continue from, given to the driver once it is open.
    resume_at: Option<String>,
    peers: Vec<PeerVersion>,
    credentials: CredentialValues,
    stopped: bool,
    /// Token of the offered batch the host has not yet reported sealed.
    offered: Option<String>,
    /// Last token handed out, continuing from the sealed one the host resumes with.
    last_token: u64,
}
impl<D> Default for Native<D> {
    fn default() -> Self {
        Self {
            driver: None,
            settings: None,
            selected: vec![],
            pending: VecDeque::new(),
            catalog: None,
            named: vec![],
            delivered: 0,
            resume_at: None,
            peers: vec![],
            credentials: CredentialValues::new(),
            stopped: false,
            offered: None,
            last_token: 0,
        }
    }
}
impl<D: Driver> Native<D> {
    /// Tell the driver the last poll is wholly sealed, under the package deadline.
    async fn sealed(&mut self, p: &Policy) -> Result<(), SourceFailure> {
        tokio::time::timeout(
            Duration::from_millis(p.timeout_ms.get()),
            self.driver
                .as_mut()
                .ok_or(SourceFailure::Disconnected)?
                .sealed(),
        )
        .await
        .map_err(|_| SourceFailure::Disconnected)?
    }
    async fn dispatch(
        &mut self,
        op: SourceOperation,
        c: RequestContext,
    ) -> Result<SourceResult, SourceFailure> {
        let docs = D::documents();
        let p = docs.policy().map_err(config)?;
        match op {
            SourceOperation::Describe {} => Ok(SourceResult::Described {
                id: docs.declaration().map_err(config)?.id,
                version: env!("CARGO_PKG_VERSION").into(),
                capabilities: docs.capabilities(),
                protocols: vec![WireProtocol {
                    namespace: p.namespace,
                }],
                credentials: docs.credentials().map_err(config)?,
            }),
            SourceOperation::Validate { settings } => {
                D::channels(&settings)?;
                Ok(SourceResult::Validated {
                    report: SetupReport {
                        summary: "Read-only source settings accepted; not activated".into(),
                        details: vec![],
                    },
                })
            }
            SourceOperation::Open {
                settings,
                channels,
                resume,
                ..
            } => {
                self.driver = None;
                self.pending.clear();
                self.catalog = None;
                self.offered = None;
                if resume.is_some() && !docs.positioned() {
                    return Err(SourceFailure::Configuration);
                }
                self.delivered = 0;
                self.resume_at = None;
                if D::POSITIONS {
                    self.last_token = 0;
                    self.resume_at = resume;
                } else {
                    self.last_token = resume
                        .map(|token| token.parse::<u64>())
                        .transpose()
                        .map_err(config)?
                        .unwrap_or(0);
                }
                let declared = D::channels(&settings)?;
                if channels.len() > p.channels.get()
                    || channels
                        .iter()
                        .enumerate()
                        .any(|(i, ch)| channels[..i].contains(ch))
                    || channels.iter().any(|ch| !declared.contains(ch))
                {
                    return Err(SourceFailure::Configuration);
                }
                let (driver, peers) = tokio::time::timeout(
                    Duration::from_millis(p.timeout_ms.get()),
                    D::open(&settings, &self.credentials),
                )
                .await
                .map_err(|_| SourceFailure::Unreachable)??;
                let mut driver = driver;
                if let Some(position) = self.resume_at.take() {
                    driver.resume(&position)?;
                }
                docs.compatibility()
                    .map_err(config)?
                    .check_peer(&peers)
                    .map_err(config)?;
                self.driver = Some(driver);
                self.peers = peers;
                self.selected = channels;
                self.settings = Some(settings);
                self.stopped = false;
                Ok(SourceResult::Opened {
                    link: LinkState::Up,
                })
            }
            SourceOperation::Browse { cursor, limit } => {
                if limit == 0 {
                    return Err(SourceFailure::Configuration);
                }
                if self.catalog.is_none() {
                    let channels = tokio::time::timeout(
                        Duration::from_millis(p.timeout_ms.get()),
                        self.driver
                            .as_mut()
                            .ok_or(SourceFailure::Disconnected)?
                            .browse(self.settings.as_ref().ok_or(SourceFailure::Disconnected)?),
                    )
                    .await
                    .map_err(|_| SourceFailure::Disconnected)??;
                    if channels.len() > p.channels.get() {
                        return Err(SourceFailure::Budget);
                    }
                    self.named = self.driver.as_ref().map(Driver::names).unwrap_or_default();
                    self.catalog = Some(channels);
                }
                let catalog = self.catalog.as_ref().ok_or(SourceFailure::Disconnected)?;
                let start = cursor
                    .map(|s| s.parse::<usize>())
                    .transpose()
                    .map_err(config)?
                    .unwrap_or(0);
                if start > catalog.len() {
                    return Err(SourceFailure::Configuration);
                }
                let mut budget = ReplyBudget::new(
                    c,
                    SourceResult::Browsed {
                        channels: vec![],
                        names: vec![],
                        issues: vec![],
                        next: Some(catalog.len().to_string()),
                        complete: false,
                    },
                )?;
                let mut channels = vec![];
                let mut names = vec![];
                for ch in catalog.iter().skip(start).take(limit) {
                    let name = self.named.iter().find(|n| &n.channel == ch);
                    if !budget.admit(ch) || name.is_some_and(|n| !budget.admit(n)) {
                        if channels.is_empty() {
                            return Err(SourceFailure::Budget);
                        }
                        break;
                    }
                    channels.push(ch.clone());
                    names.extend(name.cloned());
                }
                let end = start + channels.len();
                Ok(SourceResult::Browsed {
                    channels,
                    names,
                    issues: vec![],
                    next: (end < catalog.len()).then(|| end.to_string()),
                    complete: true,
                })
            }
            SourceOperation::Read { limit } => {
                if limit == 0 {
                    return Err(SourceFailure::Configuration);
                }
                if self.driver.is_none() {
                    return Err(SourceFailure::Disconnected);
                }
                if self.offered.is_some() {
                    // The host reports a seal before the next Read; never confirm without one.
                    return Err(SourceFailure::Configuration);
                }
                if self.pending.is_empty() && !self.stopped && !self.selected.is_empty() {
                    let events = tokio::time::timeout(
                        Duration::from_millis(p.timeout_ms.get()),
                        self.driver
                            .as_mut()
                            .ok_or(SourceFailure::Disconnected)?
                            .poll(&self.selected),
                    )
                    .await
                    .map_err(|_| SourceFailure::Disconnected)??;
                    if events.len() > p.pending.get() {
                        return Err(SourceFailure::Budget);
                    }
                    self.pending = events.into();
                    self.delivered = 0;
                }
                let batch = if docs.events {
                    let mut budget = EventsBudget::new(c)?;
                    let mut events = vec![];
                    while let Some(event) = self.pending.front() {
                        if events.len() == limit {
                            break;
                        }
                        if !budget.admit(event) {
                            if events.is_empty() {
                                return Err(SourceFailure::Budget);
                            }
                            break;
                        }
                        if let Some(event) = self.pending.pop_front() {
                            events.push(event);
                        }
                    }
                    SourceResult::Events {
                        link: LinkState::Up,
                        events,
                        finished: self.stopped && self.pending.is_empty(),
                        issue: None,
                    }
                } else {
                    let mut budget = ReplyBudget::new(c, SourceResult::Read { samples: vec![] })?;
                    let mut samples = vec![];
                    while let Some(event) = self.pending.front() {
                        if samples.len() == limit {
                            break;
                        }
                        let WireEvent::Reading { sample, .. } = event else {
                            return Err(SourceFailure::Configuration);
                        };
                        if !budget.admit(sample) {
                            if samples.is_empty() {
                                return Err(SourceFailure::Budget);
                            }
                            break;
                        }
                        if let Some(WireEvent::Reading { sample, .. }) = self.pending.pop_front() {
                            samples.push(sample);
                        }
                    }
                    SourceResult::Read { samples }
                };
                if !docs.positioned() {
                    return Ok(batch);
                }
                let count = match &batch {
                    SourceResult::Events { events, .. } => events.len(),
                    SourceResult::Read { samples } => samples.len(),
                    _ => 0,
                };
                self.delivered += count;
                if count == 0 {
                    if self.pending.is_empty() {
                        // Nothing of the last poll awaits a seal.
                        self.sealed(&p).await?;
                    }
                    return Ok(batch);
                }
                let token = if D::POSITIONS {
                    self.driver
                        .as_ref()
                        .ok_or(SourceFailure::Disconnected)?
                        .position(self.delivered)?
                } else {
                    let token = self
                        .last_token
                        .checked_add(1)
                        .ok_or(SourceFailure::Budget)?;
                    self.last_token = token;
                    token.to_string()
                };
                self.offered = Some(token.clone());
                Ok(SourceResult::Positioned {
                    batch: Box::new(batch),
                    token,
                })
            }
            SourceOperation::SealedThrough { token } => {
                if !docs.positioned() || self.offered.as_ref() != Some(&token) {
                    return Err(SourceFailure::Configuration);
                }
                self.offered = None;
                if self.pending.is_empty() {
                    self.sealed(&p).await?;
                }
                Ok(SourceResult::SealedThrough {})
            }
            SourceOperation::StopIntake {} => {
                self.stopped = true;
                if D::POSITIONS && self.offered.is_none() {
                    // Not yet offered, so not sealed: a package that names its own position
                    // reads these again from the sealed one after a restart. Draining them
                    // now would offer batches nobody seals.
                    self.pending.clear();
                }
                Ok(SourceResult::IntakeStopped {})
            }
            SourceOperation::Close {} => {
                self.driver = None;
                self.offered = None;
                self.pending.clear();
                self.credentials.clear();
                Ok(SourceResult::Closed {})
            }
            _ => Err(SourceFailure::Unsupported),
        }
    }
}
#[async_trait]
impl<D: Driver> Backend for Native<D> {
    fn wire_version(&self) -> u32 {
        if D::documents().credentials().is_ok_and(|c| !c.is_empty()) {
            CREDENTIAL_SOURCE_VERSION
        } else {
            SOURCE_VERSION
        }
    }
    fn peer_versions(&self) -> Vec<PeerVersion> {
        self.peers.clone()
    }
    fn open_credentials(&mut self, c: CredentialValues) -> Result<(), SourceFailure> {
        let fields = D::documents().credentials().map_err(config)?;
        if c.keys().any(|k| !fields.iter().any(|f| &f.field == k)) {
            return Err(SourceFailure::Configuration);
        }
        self.credentials = c;
        Ok(())
    }
    async fn handle(&mut self, op: SourceOperation, c: RequestContext) -> SourceResult {
        self.dispatch(op, c)
            .await
            .unwrap_or_else(|reason| SourceResult::Failed { reason })
    }
    async fn shutdown(&mut self) -> Result<(), SourceFailure> {
        self.driver = None;
        self.pending.clear();
        self.credentials.clear();
        Ok(())
    }
}
/// Reusable bounded connected UDP peer. Payload interpretation remains in each driver.
pub struct Datagram {
    socket: tokio::net::UdpSocket,
    limit: usize,
    timeout: Duration,
}
impl Datagram {
    /// Bind an ephemeral local socket and pin the peer before exchanging data.
    pub async fn connect(endpoint: &str, p: &Policy) -> Result<Self, SourceFailure> {
        let remote = tokio::net::lookup_host(endpoint)
            .await
            .map_err(disconnected)?
            .next()
            .ok_or(SourceFailure::Unreachable)?;
        let socket = tokio::net::UdpSocket::bind(if remote.is_ipv6() {
            "[::]:0"
        } else {
            "0.0.0.0:0"
        })
        .await
        .map_err(disconnected)?;
        socket.connect(remote).await.map_err(disconnected)?;
        Ok(Self {
            socket,
            limit: p.frame_bytes.get(),
            timeout: Duration::from_millis(p.timeout_ms.get()),
        })
    }
    /// Exactly one request/reply under a whole-exchange deadline, including truncation detection.
    pub async fn exchange(&self, request: &[u8]) -> Result<Vec<u8>, SourceFailure> {
        if request.len() > self.limit {
            return Err(SourceFailure::Budget);
        }
        tokio::time::timeout(self.timeout, async {
            self.socket.send(request).await.map_err(disconnected)?;
            let mut bytes = vec![0; self.limit + 1];
            let n = self.socket.recv(&mut bytes).await.map_err(disconnected)?;
            if n > self.limit {
                return Err(SourceFailure::Budget);
            }
            bytes.truncate(n);
            Ok(bytes)
        })
        .await
        .map_err(|_| SourceFailure::Disconnected)?
    }
}
/// Connect TCP with the package-owned deadline; codecs own their frame reads.
pub async fn tcp(endpoint: &str, p: &Policy) -> Result<tokio::net::TcpStream, SourceFailure> {
    let stream = tokio::time::timeout(
        Duration::from_millis(p.timeout_ms.get()),
        tokio::net::TcpStream::connect(endpoint),
    )
    .await
    .map_err(|_| SourceFailure::Unreachable)?
    .map_err(disconnected)?;
    stream.set_nodelay(true).map_err(disconnected)?;
    Ok(stream)
}
/// Common bounded process endpoint after the package handles its simulator arguments.
pub async fn serve<D: Driver>(args: &[String]) -> Result<(), String> {
    let limits = kyubi_source_process::server::arguments(args)?;
    kyubi_source_process::server::serve(
        tokio::io::stdin(),
        tokio::io::stdout(),
        &mut Native::<D>::default(),
        limits,
    )
    .await
    .map_err(|e| e.to_string())
}
