//! Bounded read-only source-v3/v4 sessions. Driver behavior and value conversion stay outside.
mod capabilities;
mod outage;
mod source;
pub use capabilities::{Factory, InvocationPurpose};
/// A native source package's manifest and its check at start.
pub mod package;
pub mod server;
use kyubi_adapter_contract::{
    adapter::{InstalledAdapter, ReadCapability, ResourceKind},
    adapter_source::*,
    connection_setup::SetupDraft,
};
use kyubi_core::{DeviceId, PayloadEncoding, SourceChannel};
use kyubi_process::{Admission, ManagedChild, ProcessSpec};
pub use source::{Polling, ProcessSource, Revision};
use std::{
    collections::{BTreeMap, BTreeSet},
    num::{NonZeroU64, NonZeroUsize},
    sync::Arc,
    time::Duration,
};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

/// Explicit transient wire serializer. No persistence or Debug implementation for this view.
fn encode_open(
    request: &SourceRequest,
    settings: &SetupDraft,
    channels: &[WireChannel],
    purpose: SourcePurpose,
    connection: &str,
    values: &kyubi_credentials::CredentialValues,
    limit: usize,
) -> Result<zeroize::Zeroizing<Vec<u8>>, Error> {
    use serde::ser::SerializeMap as _;
    struct Secrets<'a>(&'a kyubi_credentials::CredentialValues);
    impl serde::Serialize for Secrets<'_> {
        fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            let mut map = serializer.serialize_map(Some(self.0.len()))?;
            for (key, value) in self.0 {
                map.serialize_entry(key, value.expose())?;
            }
            map.end()
        }
    }
    #[derive(serde::Serialize)]
    struct Open<'a> {
        kind: &'static str,
        purpose: SourcePurpose,
        connection: &'a str,
        settings: &'a SetupDraft,
        channels: &'a [WireChannel],
        credentials: Secrets<'a>,
        #[serde(skip_serializing_if = "Option::is_none")]
        resume: Option<&'a str>,
    }
    #[derive(serde::Serialize)]
    struct Request<'a> {
        version: u32,
        request_id: u64,
        operation: Open<'a>,
    }
    kyubi_json::encode_private(
        &Request {
            version: request.version,
            request_id: request.request_id,
            operation: Open {
                kind: "open",
                purpose,
                connection,
                settings,
                channels,
                credentials: Secrets(values),
                resume: match &request.operation {
                    SourceOperation::Open { resume, .. } => resume.as_deref(),
                    _ => None,
                },
            },
        },
        limit,
    )
    .map_err(|_| Error::Budget)
}

/// Captured source-process limits; no runtime/driver operating defaults live here.
#[derive(Clone, Copy)]
pub struct Limits {
    /// Total budget for one framed request/reply exchange, milliseconds.
    pub request_timeout_ms: NonZeroU64,
    /// Budget to observe child exit after a confirmed close, milliseconds.
    pub close_timeout_ms: NonZeroU64,
    /// Encoded request bytes including its newline delimiter.
    pub request_bytes: NonZeroUsize,
    /// Encoded reply bytes including its newline delimiter.
    pub response_bytes: NonZeroUsize,
    /// Read-ahead buffer bytes, independent of total reply capacity.
    pub io_buffer_bytes: NonZeroUsize,
    /// Maximum selected channels or one browse page.
    pub channels: NonZeroUsize,
    /// Maximum observations returned by one read request.
    pub values: NonZeroUsize,
    /// Maximum exact payload bytes per observation.
    pub payload_bytes: NonZeroUsize,
    /// Maximum opaque browse continuation bytes.
    pub cursor_bytes: NonZeroUsize,
}

/// Fixed diagnostics never contain child output, settings or submitted credentials.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Operating-system failure with the selected executable path.
    #[error("{0}")]
    Detail(String),
    /// A replay representation requires correction, not another connection attempt.
    #[error("{0}")]
    Position(String),
    /// Captured package/settings/limits are invalid.
    #[error("invalid installed source configuration")]
    Configuration,
    /// Child admission refused; this operation was not queued.
    #[error(transparent)]
    Admission(#[from] kyubi_process::AdmissionError),
    /// Could not launch the explicitly selected runtime/executable.
    #[error("cannot launch installed source runtime; check its registered prerequisite")]
    Launch,
    /// A pipe closed or failed. The session cannot be reused.
    #[error("source process connection closed")]
    Io,
    /// A reply exceeded its captured capacity.
    #[error("source process byte or record budget exceeded")]
    Budget,
    /// An exchange exceeded its captured deadline and its child is being reaped.
    #[error("source process exchange timed out")]
    Timeout,
    /// Version, identity, shape, result kind or correlation was invalid.
    #[error("source process protocol mismatch; session closed")]
    Protocol,
    /// The peer's reported version is outside the reviewed package declaration.
    #[error("{0}")]
    Compatibility(String),
    /// The adapter reported a fixed read-only failure class.
    #[error("source operation rejected: {0:?}")]
    Rejected(SourceFailure),
    /// API operation does not belong to this session phase.
    #[error("source session is not open for this operation")]
    Phase,
    /// A failure with what the package itself said: its exit and its last error output,
    /// with resolved credentials removed. Classified as the failure it explains.
    #[error("{1}")]
    Said(Box<Error>, String),
}

impl Error {
    /// The failure this one explains, without the package's own words.
    #[must_use]
    pub fn cause(&self) -> &Self {
        match self {
            Self::Said(inner, _) => inner.cause(),
            other => other,
        }
    }
}

/// Reviewed launch factory. It does not register packages, resolve credentials or own WAL.
pub struct Host {
    controls: Option<kyubi_adapter_contract::fault_control::FaultControls>,
    read_gate: Option<Arc<pacing::Lease>>,
    spec: ProcessSpec,
    package: InstalledAdapter,
    limits: Limits,
    admission: Arc<Admission>,
    credentials: Arc<kyubi_credentials::CredentialValues>,
    stopped: Stopped,
}

/// What a host keeps when its package stops on its own (stopped.toml).
#[derive(Debug, Clone, Copy, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stopped {
    /// Last bytes of the package's error output kept and shown.
    pub kept_output_bytes: std::num::NonZeroUsize,
    /// Wait for a package whose pipe closed to finish exiting, ms.
    pub exit_wait_ms: NonZeroU64,
}
impl Stopped {
    /// The shipped values.
    ///
    /// # Errors
    /// The shipped file is not valid.
    pub fn shipped() -> Result<Self, Error> {
        kyubi_package_data::toml("stopped.toml", include_str!("../stopped.toml"))
            .map_err(|_| Error::Configuration)
    }
}
impl Host {
    /// Reviewed package and transport parameters used by the qualification harness.
    #[cfg(feature = "test-support")]
    pub fn qualification_package(&self) -> &InstalledAdapter {
        &self.package
    }

    /// Transport the harness wraps to simulate a process outage.
    #[cfg(feature = "test-support")]
    pub fn qualification_transport(&mut self) -> (&mut ProcessSpec, &Limits) {
        (&mut self.spec, &self.limits)
    }

    /// Wire an admitted installed package and explicit process settings without spawning.
    pub fn new(
        spec: ProcessSpec,
        package: InstalledAdapter,
        limits: Limits,
        admission: Arc<Admission>,
    ) -> Result<Self, Error> {
        if !spec.executable.is_absolute()
            || !matches!(
                package.manifest.resources,
                ResourceKind::Signals | ResourceKind::Names
            )
            || !matches!(
                package.manifest.contract.as_str(),
                "source-v3" | "source-v4"
            )
            || package.manifest.validate_credentials().is_err()
            || package.manifest.validate_position().is_err()
            || (package.manifest.resources == ResourceKind::Signals
                && !package
                    .manifest
                    .capabilities
                    .contains(&ReadCapability::Read))
            || (package.manifest.resources == ResourceKind::Names
                && package.manifest.capabilities != [ReadCapability::Browse])
            || limits.io_buffer_bytes > limits.response_bytes
            || [limits.request_timeout_ms, limits.close_timeout_ms]
                .iter()
                .any(|ms| {
                    tokio::time::Instant::now()
                        .checked_add(Duration::from_millis(ms.get()))
                        .is_none()
                })
        {
            return Err(Error::Configuration);
        }
        Ok(Self {
            controls: None,
            read_gate: None,
            spec,
            package,
            limits,
            admission,
            credentials: Arc::new(BTreeMap::new()),
            stopped: Stopped::shipped()?,
        })
    }
    /// Keep the last `bytes` of the package's error output (instead of the shipped
    /// `kept_output_bytes`); it is always kept, bounded, and shown beside a failure with
    /// resolved credentials removed.
    #[must_use]
    pub fn keeping(mut self, bytes: NonZeroUsize) -> Self {
        self.stopped.kept_output_bytes = bytes;
        self
    }
    /// Use other values for what is kept when the package stops on its own.
    #[must_use]
    pub fn with_stopped(mut self, stopped: Stopped) -> Self {
        self.stopped = stopped;
        self
    }
    /// Inject an admitted startup snapshot; no lookup during reads or reconnect.
    pub fn with_credentials(mut self, values: kyubi_credentials::CredentialValues) -> Self {
        self.credentials = Arc::new(values);
        self
    }
    /// Spawn and verify running identity/capabilities before sending connection settings.
    pub async fn start(&self) -> Result<Session, Error> {
        // The error output is always kept (bounded): a package that stops before it answers,
        // for example a service account that cannot load a library, says why only there.
        let (mut child, tail) = ManagedChild::spawn_keeping(
            &self.spec,
            self.admission.acquire()?,
            self.stopped.kept_output_bytes,
        )
        .map_err(|error| {
            Error::Detail(
                format!(
                    "the adapter could not be started ({}): {error}",
                    self.spec.executable.display()
                )
                .replace(['\r', '\n'], " "),
            )
        })?;
        let input = child
            .get()
            .map_err(|error| Error::Detail(format!("{}: {error}", self.spec.executable.display())))?
            .stdin
            .take()
            .ok_or(Error::Io)?;
        let output = child
            .get()
            .map_err(|error| Error::Detail(format!("{}: {error}", self.spec.executable.display())))?
            .stdout
            .take()
            .ok_or(Error::Io)?;
        let mut session = Session {
            read_gate: self.read_gate.clone(),
            offered_position: None,
            resume: None,
            peers: Vec::new(),
            path: self.spec.executable.clone(),
            io: Some(SessionIo {
                child,
                input,
                output: BufReader::with_capacity(self.limits.io_buffer_bytes.get(), output),
            }),
            phase: Phase::Starting,
            purpose: SourcePurpose::Collect,
            counter: 0,
            limits: self.limits,
            package: self.package.clone(),
            protocols: vec![],
            device: None,
            selected: BTreeMap::new(),
            link: kyubi_adapter_contract::operations::LinkState::Connecting,
            selection: BTreeMap::new(),
            credentials: self.credentials.clone(),
            settings: None,
            tail,
            stopped: self.stopped,
        };
        match session.exchange(SourceOperation::Describe {}).await? {
            SourceResult::Described {
                id,
                version,
                capabilities,
                protocols,
                credentials,
            } => {
                let manifest = &session.package.manifest;
                let expected: BTreeSet<_> = manifest.capabilities.iter().copied().collect();
                let actual: BTreeSet<_> = capabilities.iter().copied().collect();
                let names: BTreeSet<_> = protocols.iter().map(|p| &p.namespace).collect();
                if id != manifest.id
                    || credentials != manifest.credentials
                    || version
                        != manifest
                            .implementation_version
                            .as_ref()
                            .unwrap_or(&manifest.version)
                            .as_str()
                    || actual != expected
                    || actual.len() != capabilities.len()
                    || names.len() != protocols.len()
                    || names != manifest.protocols.iter().collect()
                    || protocols.iter().any(|p| p.representation().is_err())
                {
                    return Err(Error::Protocol);
                }
                session.protocols = protocols;
                session.phase = Phase::Ready;
                Ok(session)
            }
            SourceResult::Failed { reason } => Err(Error::Rejected(reason)),
            _ => Err(Error::Protocol),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Starting,
    Ready,
    Open,
    Draining,
    Drained,
    Closed,
    Failed,
}
struct SessionIo {
    child: ManagedChild,
    input: tokio::process::ChildStdin,
    output: BufReader<tokio::process::ChildStdout>,
}

/// One admitted read batch, with source health independent of the process pipe.
pub struct Batch {
    /// Ordered readings and gaps.
    pub events: Vec<WireEvent>,
    /// Admitted replay boundary, absent for ordinary sources.
    pub position: Option<String>,
    /// Actual adapter-observed connection health.
    pub link: kyubi_adapter_contract::operations::LinkState,
    /// Intake ended and this batch exhausts the adapter queue.
    pub finished: bool,
    /// A fixed adapter issue, surfaced after admitted events.
    pub issue: Option<SourceFailure>,
}

/// One explicit read-only lifecycle. Dropping/cancelling an exchange kills and reaps its child.
pub struct Session {
    read_gate: Option<Arc<pacing::Lease>>,
    offered_position: Option<String>,
    resume: Option<String>,
    peers: Vec<kyubi_adapter_contract::adapter_versions::PeerVersion>,
    path: std::path::PathBuf,
    io: Option<SessionIo>,
    phase: Phase,
    purpose: SourcePurpose,
    counter: u64,
    limits: Limits,
    package: InstalledAdapter,
    protocols: Vec<WireProtocol>,
    device: Option<DeviceId>,
    selected: BTreeMap<kyubi_core::ChannelId, SourceChannel>,
    link: kyubi_adapter_contract::operations::LinkState,
    selection: BTreeMap<kyubi_core::ChannelId, WireChannel>,
    credentials: Arc<kyubi_credentials::CredentialValues>,
    /// The settings in effect and the revision label they were applied as
    /// (`None` for the settings the session was opened with).
    settings: Option<(Option<String>, SetupDraft)>,
    /// The package's last error output (always kept, bounded).
    tail: kyubi_process::ErrorTail,
    stopped: Stopped,
}
/// A settings revision the host or the package refused; the previous one stays.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("settings revision {revision} refused: {reason}")]
pub struct SettingsRefused {
    /// The refused revision.
    pub revision: String,
    /// Plain reason shown to the person.
    pub reason: String,
}
impl Session {
    /// The settings declaration of the running package.
    pub fn declaration(&self) -> &kyubi_adapter_contract::connection_setup::SetupAdapter {
        &self.package.manifest.setup
    }
    /// The package process id while the session lives (for proofs that a
    /// change kept the same process).
    pub fn process_id(&mut self) -> Option<u32> {
        self.io.as_mut()?.child.get().ok()?.id()
    }
    /// The revision and settings in effect on the open session.
    pub fn settings(&self) -> Option<&(Option<String>, SetupDraft)> {
        self.settings.as_ref()
    }
    /// Apply an approved settings revision to the open session ("settings N").
    ///
    /// The host validates it against the package's declaration first: a value
    /// outside its declaration, a changed field that declares no live apply, or
    /// a changed login reference is refused here and nothing is sent. Otherwise
    /// the package applies it on the same process. Returns whether the session
    /// reconnected. On `Ok(Err(refused))` the previous revision stays in effect
    /// and the session stays open.
    ///
    /// # Errors
    /// The session is not open or the exchange failed (the session is then gone).
    pub async fn apply_settings(
        &mut self,
        revision: String,
        next: SetupDraft,
    ) -> Result<Result<bool, SettingsRefused>, Error> {
        if self.phase != Phase::Open {
            return Err(Error::Phase);
        }
        let refuse = |reason: String| {
            Ok(Err(SettingsRefused {
                revision: revision.clone(),
                reason,
            }))
        };
        let Some((_, current)) = &self.settings else {
            return Err(Error::Phase);
        };
        let manifest = &self.package.manifest;
        let needed = match manifest.setup.apply_change(current, &next) {
            Ok(needed) => needed,
            Err(reason) => return refuse(reason),
        };
        if manifest
            .credentials
            .iter()
            .any(|c| current.values.get(&c.field) != next.values.get(&c.field))
        {
            return refuse("a login reference changes only with a new connection".into());
        }
        if needed.is_none() {
            self.settings = Some((Some(revision), next));
            return Ok(Ok(false));
        }
        match self
            .exchange(SourceOperation::Settings {
                revision: revision.clone(),
                settings: next.clone(),
            })
            .await?
        {
            SourceResult::SettingsApplied {
                revision: applied,
                reconnected,
            } if applied == revision => {
                self.settings = Some((Some(revision), next));
                Ok(Ok(reconnected))
            }
            SourceResult::SettingsRefused {
                revision: refused,
                reason,
            } if refused == revision => refuse(reason),
            _ => Err(Error::Protocol),
        }
    }
    /// Actual current peer evidence, separate from sealed history.
    pub fn peer_versions(&self) -> &[kyubi_adapter_contract::adapter_versions::PeerVersion] {
        &self.peers
    }
    fn channel(&self, wire: &WireChannel, device: &DeviceId) -> Result<SourceChannel, Error> {
        if !self.protocols.contains(&wire.protocol) {
            return Err(Error::Protocol);
        }
        wire.source_channel(device).map_err(|_| Error::Protocol)
    }
    async fn exchange(&mut self, operation: SourceOperation) -> Result<SourceResult, Error> {
        let mut pipes = None;
        match self.exchange_once(operation, &mut pipes).await {
            Ok(result) => Ok(result),
            Err(error) => Err(self.explained(error, pipes).await),
        }
    }
    /// Add what the package said to a failure: whether it stopped, with which exit, and its
    /// last error output with resolved credentials removed. Unchanged when it said nothing.
    async fn explained(&self, error: Error, pipes: Option<SessionIo>) -> Error {
        let tail = &self.tail;
        let mut stopped = None;
        if let Some(mut pipes) = pipes
            && !matches!(error, Error::Rejected(_))
            && let Ok(child) = pipes.child.get()
        {
            // A child that just failed may still be writing its last words: its exit, then
            // everything it wrote taken from its error output (the exit alone came first
            // under load, and the words were missing). One wait bounds both, for a child
            // that left something holding its error output open.
            stopped = tokio::time::timeout(
                Duration::from_millis(self.stopped.exit_wait_ms.get()),
                async {
                    let status = child.wait().await;
                    tail.ended().await;
                    status
                },
            )
            .await
            .ok()
            .and_then(Result::ok);
        }
        let output = tail.text();
        if output.is_empty() && stopped.is_none() {
            return error;
        }
        let mut text = error.to_string();
        if let Some(status) = stopped {
            text.push_str(&match status.code() {
                Some(code) => format!("; the adapter stopped with exit code {code}"),
                None => "; the adapter was stopped by the system".to_owned(),
            });
        }
        if !output.is_empty() {
            text.push_str("; it said: ");
            text.push_str(&output);
        }
        let mut values: Vec<_> = self.credentials.values().collect();
        values.sort_by_key(|value| std::cmp::Reverse(value.expose().len()));
        for secret in values {
            if !secret.expose().is_empty() {
                text = text.replace(secret.expose(), "[redacted]");
            }
        }
        let text = text
            .chars()
            .map(|ch| if ch.is_control() { ' ' } else { ch })
            .collect();
        Error::Said(Box::new(error), text)
    }
    async fn exchange_once(
        &mut self,
        operation: SourceOperation,
        failed: &mut Option<SessionIo>,
    ) -> Result<SourceResult, Error> {
        if matches!(
            &operation,
            SourceOperation::Read { .. } | SourceOperation::History { .. }
        ) && let Some(gate) = &self.read_gate
        {
            gate.wait().await?;
        }
        self.counter = self.counter.checked_add(1).ok_or(Error::Protocol)?;
        let wire_version = if self.package.manifest.contract == "source-v4" {
            CREDENTIAL_SOURCE_VERSION
        } else {
            SOURCE_VERSION
        };
        let request = SourceRequest {
            version: wire_version,
            request_id: self.counter,
            operation,
        };
        // Only the v2 open encoder can expose transient values. Request Debug remains credential-free.
        let encoded = if wire_version == CREDENTIAL_SOURCE_VERSION
            && let SourceOperation::Open {
                resume: _,
                settings,
                channels,
                purpose,
                connection,
            } = &request.operation
        {
            encode_open(
                &request,
                settings,
                channels,
                *purpose,
                connection,
                &self.credentials,
                self.limits.request_bytes.get(),
            )?
        } else {
            kyubi_json::encode_private(&request, self.limits.request_bytes.get())
                .map_err(|_| Error::Budget)?
        };
        let mut pipes = self.io.take().ok_or(Error::Phase)?;
        let previous = self.phase;
        self.phase = Phase::Failed;
        // Taking ownership of pipes/child makes cancellation fail closed immediately.
        let reply = tokio::time::timeout(
            Duration::from_millis(self.limits.request_timeout_ms.get()),
            async {
                let write =
                    async {
                        pipes.input.write_all(&encoded).await.map_err(|error| {
                            Error::Detail(format!("{}: {error}", self.path.display()))
                        })?;
                        pipes.input.flush().await.map_err(|error| {
                            Error::Detail(format!("{}: {error}", self.path.display()))
                        })
                    };
                let read = read_frame(&mut pipes.output, self.limits.response_bytes.get());
                let (_, bytes) = tokio::try_join!(write, read)?;
                serde_json::from_slice::<SourceReply>(&bytes).map_err(|_| Error::Protocol)
            },
        )
        .await;
        let reply = match reply {
            Ok(Ok(reply)) => reply,
            Ok(Err(error)) => {
                *failed = Some(pipes);
                return Err(error);
            }
            Err(_) => {
                *failed = Some(pipes);
                return Err(Error::Timeout);
            }
        };
        if reply.version != wire_version
            || reply.request_id != request.request_id
            || !matches!(
                (&request.operation, &reply.result),
                (_, SourceResult::Failed { .. })
                    | (SourceOperation::Describe {}, SourceResult::Described { .. })
                    | (SourceOperation::Open { .. }, SourceResult::Opened { .. })
                    | (
                        SourceOperation::PeerVersions {},
                        SourceResult::PeerVersions { .. }
                    )
                    | (SourceOperation::Browse { .. }, SourceResult::Browsed { .. })
                    | (SourceOperation::Read { .. }, SourceResult::Read { .. })
                    | (SourceOperation::Read { .. }, SourceResult::Events { .. })
                    | (
                        SourceOperation::Read { .. },
                        SourceResult::Positioned { .. }
                    )
                    | (
                        SourceOperation::SealedThrough { .. },
                        SourceResult::SealedThrough {}
                    )
                    | (
                        SourceOperation::History { .. },
                        SourceResult::History { .. }
                    )
                    | (
                        SourceOperation::Validate { .. },
                        SourceResult::Validated { .. }
                    )
                    | (
                        SourceOperation::ReviewSetup { .. },
                        SourceResult::SetupReviewed { .. }
                    )
                    | (
                        SourceOperation::ConfirmSetup { .. },
                        SourceResult::SetupConfirmed { .. }
                    )
                    | (
                        SourceOperation::StopIntake {},
                        SourceResult::IntakeStopped {}
                    )
                    | (SourceOperation::Close {}, SourceResult::Closed {})
                    | (
                        SourceOperation::Settings { .. },
                        SourceResult::SettingsApplied { .. } | SourceResult::SettingsRefused { .. }
                    )
            )
        {
            *failed = Some(pipes);
            return Err(Error::Protocol);
        }
        if let SourceResult::Failed { reason } = reply.result {
            *failed = Some(pipes);
            return Err(Error::Rejected(reason));
        }
        self.phase = previous;
        self.io = Some(pipes);
        Ok(reply.result)
    }
    /// Connect once with the reviewed form and exact allowed data selection.
    /// An empty selection enables discovery only; it cannot produce read observations.
    pub async fn open(
        &mut self,
        device: DeviceId,
        settings: SetupDraft,
        channels: Vec<WireChannel>,
    ) -> Result<(), Error> {
        self.open_for(device, settings, channels, SourcePurpose::Collect)
            .await
    }
    /// Open a separately owned capability session without accidentally starting live intake.
    pub async fn open_for(
        &mut self,
        device: DeviceId,
        settings: SetupDraft,
        channels: Vec<WireChannel>,
        purpose: SourcePurpose,
    ) -> Result<(), Error> {
        if self.phase != Phase::Ready {
            return Err(Error::Phase);
        }
        self.package
            .manifest
            .setup
            .validate_draft(&settings)
            .map_err(|_| Error::Configuration)?;
        if self.resume.is_some() && purpose != SourcePurpose::Collect {
            return Err(Error::Configuration);
        }
        let manifest = &self.package.manifest;
        if self
            .credentials
            .keys()
            .any(|key| !manifest.credentials.iter().any(|d| &d.field == key))
        {
            return Err(Error::Configuration);
        }
        for requirement in &manifest.credentials {
            let field = manifest
                .setup
                .fields
                .iter()
                .find(|f| f.id == requirement.field)
                .ok_or(Error::Configuration)?;
            match self.credentials.get(&requirement.field) {
                Some(value)
                    if value.expose().len() <= requirement.value_max_bytes.get()
                        && settings
                            .values
                            .get(&requirement.field)
                            .is_some_and(|reference| !reference.is_empty()) => {}
                None if !field.required
                    && settings
                        .values
                        .get(&requirement.field)
                        .is_none_or(String::is_empty) => {}
                _ => return Err(Error::Configuration),
            }
        }
        if channels.len() > self.limits.channels.get() {
            return Err(Error::Budget);
        }
        let mut selected = BTreeMap::new();
        let mut selection = BTreeMap::new();
        for wire in &channels {
            self.package
                .manifest
                .validate_channel_settings(wire)
                .map_err(|_| Error::Configuration)?;
            let channel = self.channel(wire, &device)?;
            selection.insert(channel.id(), wire.clone());
            if selected.insert(channel.id(), channel).is_some() {
                return Err(Error::Configuration);
            }
        }
        let captured = settings.clone();
        match self
            .exchange(SourceOperation::Open {
                resume: self.resume.clone(),
                settings,
                channels,
                purpose,
                connection: device.to_string(),
            })
            .await?
        {
            SourceResult::Opened { link } => {
                self.link = link;
                self.device = Some(device);
                self.selected = selected;
                self.selection = selection;
                self.phase = Phase::Open;
                self.purpose = purpose;
                self.settings = Some((None, captured));
                let compatibility = self.package.manifest.compatibility.clone();
                if !compatibility.speaks.is_empty() {
                    let SourceResult::PeerVersions { versions } =
                        self.exchange(SourceOperation::PeerVersions {}).await?
                    else {
                        return Err(Error::Protocol);
                    };
                    if let Err(error) = compatibility.check_peer(&versions) {
                        let mut cause = error.to_string();
                        for value in self.credentials.values() {
                            cause = cause.replace(value.expose(), "[redacted]");
                        }
                        let _ = self.close().await;
                        return Err(Error::Compatibility(cause));
                    }
                    self.peers = versions;
                }
                Ok(())
            }
            SourceResult::Failed { reason } => Err(Error::Rejected(reason)),
            _ => Err(Error::Protocol),
        }
    }
    /// Discover a bounded page only if the running installed adapter advertises Browse.
    pub async fn browse(
        &mut self,
        cursor: Option<String>,
    ) -> Result<(Vec<WireChannel>, Option<String>), Error> {
        let (channels, issues, next, complete) = self.discover(cursor).await?;
        if !issues.is_empty() || (!complete && next.is_none()) {
            return Err(Error::Rejected(SourceFailure::Budget));
        }
        Ok((channels.into_iter().map(|c| c.channel).collect(), next))
    }
    /// Discover adapter-owned names without interpreting any address syntax.
    pub async fn discover(
        &mut self,
        cursor: Option<String>,
    ) -> Result<
        (
            Vec<kyubi_adapter_contract::adapter_capabilities::DiscoveredChannel>,
            Vec<kyubi_adapter_contract::adapter_capabilities::BrowseIssue>,
            Option<String>,
            bool,
        ),
        Error,
    > {
        if self.phase != Phase::Open {
            return Err(Error::Phase);
        }
        if !self
            .package
            .manifest
            .capabilities
            .contains(&ReadCapability::Browse)
        {
            return Err(Error::Rejected(SourceFailure::Unsupported));
        }
        if cursor
            .as_ref()
            .is_some_and(|s| s.len() > self.limits.cursor_bytes.get())
        {
            return Err(Error::Budget);
        }
        match self
            .exchange(SourceOperation::Browse {
                cursor,
                limit: self.limits.channels.get(),
            })
            .await?
        {
            SourceResult::Browsed {
                channels,
                names,
                issues,
                next,
                complete,
            } => {
                if complete && next.is_some() {
                    self.io = None;
                    self.phase = Phase::Failed;
                    return Err(Error::Protocol);
                }
                if channels.len().saturating_add(issues.len()) > self.limits.channels.get()
                    || next
                        .as_ref()
                        .is_some_and(|s| s.len() > self.limits.cursor_bytes.get())
                {
                    self.io = None;
                    self.phase = Phase::Failed;
                    return Err(Error::Budget);
                }
                let device = self.device.as_ref().ok_or(Error::Phase)?;
                let mut ids = BTreeMap::new();
                for wire in &channels {
                    let channel = match self.channel(wire, device) {
                        Ok(channel) => channel,
                        Err(error) => {
                            self.io = None;
                            self.phase = Phase::Failed;
                            return Err(error);
                        }
                    };
                    if ids.insert(channel.id(), wire).is_some() {
                        self.io = None;
                        self.phase = Phase::Failed;
                        return Err(Error::Protocol);
                    }
                }
                let mut metadata = BTreeMap::new();
                for named in names {
                    if named.hints.validate().is_err() {
                        self.io = None;
                        self.phase = Phase::Failed;
                        return Err(Error::Protocol);
                    }
                    let channel = match self.channel(&named.channel, device) {
                        Ok(channel) => channel,
                        Err(error) => {
                            self.io = None;
                            self.phase = Phase::Failed;
                            return Err(error);
                        }
                    };
                    if ids
                        .get(&channel.id())
                        .is_none_or(|wire| **wire != named.channel)
                        || metadata.insert(channel.id(), named).is_some()
                    {
                        self.io = None;
                        self.phase = Phase::Failed;
                        return Err(Error::Protocol);
                    }
                }
                let channels = channels
                    .into_iter()
                    .map(|wire| {
                        let id = wire
                            .source_channel(device)
                            .map_err(|_| Error::Protocol)?
                            .id();
                        Ok(metadata.remove(&id).unwrap_or_else(|| {
                            kyubi_adapter_contract::adapter_capabilities::DiscoveredChannel {
                                name: wire.address.clone(),
                                display_name: String::new(),
                                path: Vec::new(),
                                properties: BTreeMap::new(),
                                hints: Default::default(),
                                channel: wire,
                            }
                        }))
                    })
                    .collect::<Result<Vec<_>, Error>>()?;
                if issues.iter().any(|issue| {
                    issue
                        .address
                        .as_ref()
                        .is_some_and(|address| kyubi_core::ChannelAddress::new(address).is_err())
                }) {
                    self.io = None;
                    self.phase = Phase::Failed;
                    return Err(Error::Protocol);
                }
                Ok((channels, issues, next, complete))
            }
            SourceResult::Failed { reason } => Err(Error::Rejected(reason)),
            _ => Err(Error::Protocol),
        }
    }
    /// Capture only a verified sealed resume token before opening the session.
    pub fn resume_from(&mut self, token: Option<String>) -> Result<(), Error> {
        if let Some(token) = &token {
            let maximum = self
                .package
                .manifest
                .position_bytes
                .ok_or(Error::Configuration)?;
            kyubi_core::source_position::validate_token(token, maximum.get())
                .map_err(|error| Error::Position(error.to_string()))?;
        }
        self.resume = token;
        Ok(())
    }
    /// Confirm only the host's durable receipt.
    pub async fn sealed_through(&mut self, token: String) -> Result<(), Error> {
        if self.offered_position.as_ref() != Some(&token) {
            return Err(Error::Phase);
        }
        let maximum = self
            .package
            .manifest
            .position_bytes
            .ok_or(Error::Configuration)?;
        kyubi_core::source_position::validate_token(&token, maximum.get())
            .map_err(|error| Error::Position(error.to_string()))?;
        let confirmed = token.clone();
        match self
            .exchange(SourceOperation::SealedThrough { token })
            .await?
        {
            SourceResult::SealedThrough {} => {
                self.offered_position = None;
                self.resume = Some(confirmed);
                Ok(())
            }
            _ => Err(Error::Protocol),
        }
    }
    /// Pull snapshots only. A caller cannot silently discard stream gaps or type changes.
    pub async fn read(&mut self) -> Result<Vec<WireSample>, Error> {
        let batch = self.read_events().await?;
        if batch.position.is_some() {
            return Err(Error::Detail(
                "Replayable batches require a durable receipt consumer".into(),
            ));
        }
        let samples = batch
            .events
            .into_iter()
            .map(|event| match event {
                WireEvent::Reading { selected, sample } if selected == sample.channel => Ok(sample),
                _ => Err(Error::Protocol),
            })
            .collect::<Result<Vec<_>, _>>();
        if samples.is_err() {
            self.io = None;
            self.phase = Phase::Failed;
        }
        samples
    }
    /// One bounded ordered subscription batch or normalized polling snapshot.
    pub async fn read_events(&mut self) -> Result<Batch, Error> {
        if self.offered_position.is_some() {
            return Err(Error::Phase);
        }
        if !matches!(self.phase, Phase::Open | Phase::Draining) || self.selected.is_empty() {
            return Err(Error::Phase);
        }
        let result = self
            .exchange(SourceOperation::Read {
                limit: self.limits.values.get(),
            })
            .await?;
        let (result, position) = match result {
            SourceResult::Positioned { batch, token } => {
                let maximum = self
                    .package
                    .manifest
                    .position_bytes
                    .ok_or(Error::Protocol)?;
                kyubi_core::source_position::validate_token(&token, maximum.get())
                    .map_err(|error| Error::Position(error.to_string()))?;
                if self.purpose != SourcePurpose::Collect
                    || !matches!(batch.as_ref(),SourceResult::Read {samples} if !samples.is_empty())
                        && !matches!(batch.as_ref(),SourceResult::Events {events,..} if !events.is_empty())
                {
                    return Err(Error::Protocol);
                }
                if self.resume.as_ref() == Some(&token) {
                    return Err(Error::Position(
                        "Source offered an already sealed position token".into(),
                    ));
                }
                (*batch, Some(token))
            }
            other => (other, None),
        };
        let (events, link, finished, issue) = match result {
            SourceResult::Read { samples } if self.phase == Phase::Open => (
                samples
                    .into_iter()
                    .map(|sample| WireEvent::Reading {
                        selected: sample.channel.clone(),
                        sample,
                    })
                    .collect::<Vec<_>>(),
                kyubi_adapter_contract::operations::LinkState::Up,
                false,
                None,
            ),
            SourceResult::Events {
                events,
                link,
                finished,
                issue,
            } if self
                .package
                .manifest
                .capabilities
                .contains(&ReadCapability::Subscribe) =>
            {
                (events, link, finished, issue)
            }
            SourceResult::Failed { reason } => return Err(Error::Rejected(reason)),
            _ => {
                self.io = None;
                self.phase = Phase::Failed;
                return Err(Error::Protocol);
            }
        };
        let admitted = (|| -> Result<(), Error> {
            if events.len() > self.limits.values.get() {
                return Err(Error::Budget);
            }
            let device = self.device.as_ref().ok_or(Error::Phase)?;
            for event in &events {
                if let WireEvent::Loss { cause } = event {
                    if !matches!(
                        kyubi_core::GapCause::from_code(*cause),
                        Some(kyubi_core::GapCause::Disconnected | kyubi_core::GapCause::Silence)
                    ) {
                        return Err(Error::Protocol);
                    }
                    continue;
                }
                if let WireEvent::Notice { notice } = event {
                    if matches!(
                        notice,
                        kyubi_adapter_contract::adapter_source::SourceNotice::AlarmOverflow {
                            count: 0
                        }
                    ) {
                        return Err(Error::Protocol);
                    }
                    continue;
                }
                let selected = match event {
                    WireEvent::Reading { selected, .. } => selected,
                    WireEvent::Gap { channel, cause, .. } => {
                        kyubi_core::GapCause::from_code(*cause).ok_or(Error::Protocol)?;
                        channel
                    }
                    WireEvent::Notice { .. } | WireEvent::Loss { .. } => {
                        return Err(Error::Protocol);
                    }
                };
                let selected_channel = self.channel(selected, device)?;
                if self.selected.get(&selected_channel.id()) != Some(&selected_channel)
                    || self.selection.get(&selected_channel.id()) != Some(selected)
                {
                    return Err(Error::Protocol);
                }
                if let WireEvent::Reading { sample, .. } = event {
                    let observed = self.channel(&sample.channel, device)?;
                    if sample.channel.settings != selected.settings
                        || sample.channel.protocol != selected.protocol
                        || sample.channel.address != selected.address
                        || sample.payload.len() > self.limits.payload_bytes.get()
                        || !payload_shape(observed.encoding, &sample.payload)
                        || sample
                            .quality
                            .is_some_and(|q| kyubi_core::QualityClass::from_code(q).is_none())
                        || (sample.status.is_some() && sample.quality.is_none())
                    {
                        return Err(Error::Protocol);
                    }
                }
            }
            Ok(())
        })();
        if let Err(error) = admitted {
            self.io = None;
            self.phase = Phase::Failed;
            return Err(error);
        }
        if finished {
            self.phase = Phase::Drained;
        }
        self.link = link;
        self.offered_position = position.clone();
        Ok(Batch {
            position,
            events,
            link,
            finished,
            issue,
        })
    }
    /// Whether this live subscription must stop intake and drain before close.
    pub(crate) fn link(&self) -> kyubi_adapter_contract::operations::LinkState {
        self.link
    }

    /// Whether this live subscription must stop intake and drain before close.
    pub(crate) fn needs_drain(&self) -> bool {
        self.purpose == SourcePurpose::Collect
            && !self.selected.is_empty()
            && self
                .package
                .manifest
                .capabilities
                .contains(&ReadCapability::Subscribe)
            && matches!(self.phase, Phase::Open | Phase::Draining)
    }
    /// Stop only new intake. Existing queued readings are still returned by read_events.
    pub async fn stop_intake(&mut self) -> Result<(), Error> {
        if self.offered_position.is_some() {
            return Err(Error::Phase);
        }
        if !self.needs_drain() || self.phase != Phase::Open {
            return Err(Error::Phase);
        }
        match self.exchange(SourceOperation::StopIntake {}).await? {
            SourceResult::IntakeStopped {} => {
                self.phase = Phase::Draining;
                Ok(())
            }
            _ => {
                self.io = None;
                self.phase = Phase::Failed;
                Err(Error::Protocol)
            }
        }
    }
    /// Confirm protocol close and reap within its separate deadline.
    pub async fn close(&mut self) -> Result<(), Error> {
        if self.offered_position.is_some() {
            return Err(Error::Phase);
        }
        if !matches!(self.phase, Phase::Ready | Phase::Open | Phase::Drained) || self.needs_drain()
        {
            return Err(Error::Phase);
        }
        match self.exchange(SourceOperation::Close {}).await? {
            SourceResult::Closed {} => {
                // Close is successful only after the child exits, not merely its reply.
                self.phase = Phase::Failed;
                let mut pipes = self.io.take().ok_or(Error::Phase)?;
                drop(pipes.input);
                let status = tokio::time::timeout(
                    Duration::from_millis(self.limits.close_timeout_ms.get()),
                    pipes.child.get().map_err(|_| Error::Io)?.wait(),
                )
                .await
                .map_err(|_| Error::Timeout)?
                .map_err(|_| Error::Io)?;
                if !status.success() {
                    return Err(Error::Io);
                }
                self.phase = Phase::Closed;
                Ok(())
            }
            SourceResult::Failed { reason } => Err(Error::Rejected(reason)),
            _ => Err(Error::Protocol),
        }
    }
}

fn payload_shape(encoding: PayloadEncoding, bytes: &[u8]) -> bool {
    match encoding {
        // Protocol-specific contents stay adapter-owned. Text/JSON syntax checks
        // never decode/re-encode or replace the original accepted bytes.
        PayloadEncoding::Bytes => true,
        PayloadEncoding::Utf8 => std::str::from_utf8(bytes).is_ok(),
        PayloadEncoding::Json => {
            serde_json::from_slice::<&serde_json::value::RawValue>(bytes).is_ok()
        }
        _ => encoding.decode_scalar(bytes).is_some(),
    }
}

async fn read_frame<R: tokio::io::AsyncBufRead + Unpin>(
    reader: &mut R,
    limit: usize,
) -> Result<Vec<u8>, Error> {
    let mut frame = Vec::new();
    loop {
        let available = reader
            .fill_buf()
            .await
            .map_err(|error| Error::Detail(error.to_string()))?;
        if available.is_empty() {
            return Err(Error::Io);
        }
        let end = available
            .iter()
            .position(|b| *b == b'\n')
            .map_or(available.len(), |i| i + 1);
        if end > limit.saturating_sub(frame.len()) {
            return Err(Error::Budget);
        }
        frame.extend_from_slice(&available[..end]);
        reader.consume(end);
        if frame.last() == Some(&b'\n') {
            return Ok(frame);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn declared_payload_shapes_are_checked_without_coercing_bytes() {
        assert!(payload_shape(
            PayloadEncoding::Json,
            br#"{"value":18446744073709551615}"#
        ));
        assert!(!payload_shape(PayloadEncoding::Json, b"{invalid"));
        assert!(!payload_shape(PayloadEncoding::Utf8, &[255]));
        assert!(!payload_shape(PayloadEncoding::U64Be, &[1, 2, 3]));
        assert!(payload_shape(
            PayloadEncoding::F64Be,
            &f64::NAN.to_be_bytes()
        ));
        assert!(payload_shape(PayloadEncoding::Bytes, &[255]));
    }
}

mod pacing;

mod retry;
