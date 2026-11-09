//! Bounded read-only source-v1/v2 sessions. Driver behavior and value conversion stay outside.
mod source;
use kyubi_core::{
    DeviceId, PayloadEncoding, SourceChannel,
    adapter::{InstalledAdapter, ReadCapability, ResourceKind},
    adapter_source::*,
    connection_setup::SetupDraft,
};
use kyubi_process::{Admission, ManagedChild, ProcessSpec};
pub use source::{Polling, ProcessSource};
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
    values: &kyubi_core::credentials::CredentialValues,
    limit: usize,
) -> Result<zeroize::Zeroizing<Vec<u8>>, Error> {
    use serde::ser::SerializeMap as _;
    struct Secrets<'a>(&'a kyubi_core::credentials::CredentialValues);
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
        settings: &'a SetupDraft,
        channels: &'a [WireChannel],
        credentials: Secrets<'a>,
    }
    #[derive(serde::Serialize)]
    struct Request<'a> {
        version: u32,
        request_id: u64,
        operation: Open<'a>,
    }
    kyubi_process::encode_private(
        &Request {
            version: request.version,
            request_id: request.request_id,
            operation: Open {
                kind: "open",
                settings,
                channels,
                credentials: Secrets(values),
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
    /// The adapter reported a fixed read-only failure class.
    #[error("source operation rejected: {0:?}")]
    Rejected(SourceFailure),
    /// API operation does not belong to this session phase.
    #[error("source session is not open for this operation")]
    Phase,
}

/// Reviewed launch factory. It does not register packages, resolve credentials or own WAL.
pub struct Host {
    spec: ProcessSpec,
    package: InstalledAdapter,
    limits: Limits,
    admission: Arc<Admission>,
    credentials: Arc<kyubi_core::credentials::CredentialValues>,
}
impl Host {
    /// Wire an admitted installed package and explicit process settings without spawning.
    pub fn new(
        spec: ProcessSpec,
        package: InstalledAdapter,
        limits: Limits,
        admission: Arc<Admission>,
    ) -> Result<Self, Error> {
        if !spec.executable.is_absolute()
            || package.manifest.resources != ResourceKind::Signals
            || !matches!(
                package.manifest.contract.as_str(),
                "source-v1" | "source-v2"
            )
            || package.manifest.validate_credentials().is_err()
            || !package
                .manifest
                .capabilities
                .contains(&ReadCapability::Read)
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
            spec,
            package,
            limits,
            admission,
            credentials: Arc::new(BTreeMap::new()),
        })
    }
    /// Inject an admitted startup snapshot; no lookup during reads or reconnect.
    pub fn with_credentials(mut self, values: kyubi_core::credentials::CredentialValues) -> Self {
        self.credentials = Arc::new(values);
        self
    }
    /// Spawn and verify running identity/capabilities before sending connection settings.
    pub async fn start(&self) -> Result<Session, Error> {
        let mut child = ManagedChild::spawn(&self.spec, self.admission.acquire()?)
            .map_err(|_| Error::Launch)?;
        let input = child
            .get()
            .map_err(|_| Error::Io)?
            .stdin
            .take()
            .ok_or(Error::Io)?;
        let output = child
            .get()
            .map_err(|_| Error::Io)?
            .stdout
            .take()
            .ok_or(Error::Io)?;
        let mut session = Session {
            io: Some(SessionIo {
                child,
                input,
                output: BufReader::with_capacity(self.limits.io_buffer_bytes.get(), output),
            }),
            phase: Phase::Starting,
            counter: 0,
            limits: self.limits,
            package: self.package.clone(),
            protocols: vec![],
            device: None,
            selected: BTreeMap::new(),
            credentials: self.credentials.clone(),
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
                    || version != manifest.version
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
    Closed,
    Failed,
}
struct SessionIo {
    child: ManagedChild,
    input: tokio::process::ChildStdin,
    output: BufReader<tokio::process::ChildStdout>,
}

/// One explicit read-only lifecycle. Dropping/cancelling an exchange kills and reaps its child.
pub struct Session {
    io: Option<SessionIo>,
    phase: Phase,
    counter: u64,
    limits: Limits,
    package: InstalledAdapter,
    protocols: Vec<WireProtocol>,
    device: Option<DeviceId>,
    selected: BTreeMap<kyubi_core::ChannelId, SourceChannel>,
    credentials: Arc<kyubi_core::credentials::CredentialValues>,
}
impl Session {
    fn channel(&self, wire: &WireChannel, device: &DeviceId) -> Result<SourceChannel, Error> {
        if !self.protocols.contains(&wire.protocol) {
            return Err(Error::Protocol);
        }
        wire.source_channel(device).map_err(|_| Error::Protocol)
    }
    async fn exchange(&mut self, operation: SourceOperation) -> Result<SourceResult, Error> {
        self.counter = self.counter.checked_add(1).ok_or(Error::Protocol)?;
        let wire_version = if self.package.manifest.contract == "source-v2" {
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
            && let SourceOperation::Open { settings, channels } = &request.operation
        {
            encode_open(
                &request,
                settings,
                channels,
                &self.credentials,
                self.limits.request_bytes.get(),
            )?
        } else {
            kyubi_process::encode_private(&request, self.limits.request_bytes.get())
                .map_err(|_| Error::Budget)?
        };
        let mut pipes = self.io.take().ok_or(Error::Phase)?;
        let previous = self.phase;
        self.phase = Phase::Failed;
        // Taking ownership of pipes/child makes cancellation fail closed immediately.
        let reply = tokio::time::timeout(
            Duration::from_millis(self.limits.request_timeout_ms.get()),
            async {
                let write = async {
                    pipes
                        .input
                        .write_all(&encoded)
                        .await
                        .map_err(|_| Error::Io)?;
                    pipes.input.flush().await.map_err(|_| Error::Io)
                };
                let read = read_frame(&mut pipes.output, self.limits.response_bytes.get());
                let (_, bytes) = tokio::try_join!(write, read)?;
                serde_json::from_slice::<SourceReply>(&bytes).map_err(|_| Error::Protocol)
            },
        )
        .await
        .map_err(|_| Error::Timeout)??;
        if reply.version != wire_version
            || reply.request_id != request.request_id
            || !matches!(
                (&request.operation, &reply.result),
                (_, SourceResult::Failed { .. })
                    | (SourceOperation::Describe {}, SourceResult::Described { .. })
                    | (SourceOperation::Open { .. }, SourceResult::Opened {})
                    | (SourceOperation::Browse { .. }, SourceResult::Browsed { .. })
                    | (SourceOperation::Read { .. }, SourceResult::Read { .. })
                    | (SourceOperation::Close {}, SourceResult::Closed {})
            )
        {
            return Err(Error::Protocol);
        }
        if let SourceResult::Failed { reason } = reply.result {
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
        if self.phase != Phase::Ready {
            return Err(Error::Phase);
        }
        self.package
            .manifest
            .setup
            .validate_draft(&settings)
            .map_err(|_| Error::Configuration)?;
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
        for wire in &channels {
            let channel = self.channel(wire, &device)?;
            if selected.insert(channel.id(), channel).is_some() {
                return Err(Error::Configuration);
            }
        }
        match self
            .exchange(SourceOperation::Open { settings, channels })
            .await?
        {
            SourceResult::Opened {} => {
                self.device = Some(device);
                self.selected = selected;
                self.phase = Phase::Open;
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
            SourceResult::Browsed { channels, next } => {
                if channels.len() > self.limits.channels.get()
                    || next
                        .as_ref()
                        .is_some_and(|s| s.len() > self.limits.cursor_bytes.get())
                {
                    self.io = None;
                    self.phase = Phase::Failed;
                    return Err(Error::Budget);
                }
                let device = self.device.as_ref().ok_or(Error::Phase)?;
                let mut ids = BTreeSet::new();
                for wire in &channels {
                    let channel = match self.channel(wire, device) {
                        Ok(channel) => channel,
                        Err(error) => {
                            self.io = None;
                            self.phase = Phase::Failed;
                            return Err(error);
                        }
                    };
                    if !ids.insert(channel.id()) {
                        self.io = None;
                        self.phase = Phase::Failed;
                        return Err(Error::Protocol);
                    }
                }
                Ok((channels, next))
            }
            SourceResult::Failed { reason } => Err(Error::Rejected(reason)),
            _ => Err(Error::Protocol),
        }
    }
    /// Pull one bounded batch; only the exact configured channels/encodings are admitted.
    pub async fn read(&mut self) -> Result<Vec<WireSample>, Error> {
        if self.phase != Phase::Open || self.selected.is_empty() {
            return Err(Error::Phase);
        }
        match self
            .exchange(SourceOperation::Read {
                limit: self.limits.values.get(),
            })
            .await?
        {
            SourceResult::Read { samples } => {
                if samples.len() > self.limits.values.get() {
                    self.io = None;
                    self.phase = Phase::Failed;
                    return Err(Error::Budget);
                }
                let device = self.device.as_ref().ok_or(Error::Phase)?;
                for sample in &samples {
                    let channel = match self.channel(&sample.channel, device) {
                        Ok(channel) => channel,
                        Err(error) => {
                            self.io = None;
                            self.phase = Phase::Failed;
                            return Err(error);
                        }
                    };
                    if self.selected.get(&channel.id()) != Some(&channel)
                        || sample.payload.len() > self.limits.payload_bytes.get()
                        || !payload_shape(channel.encoding, &sample.payload)
                        || sample
                            .quality
                            .is_some_and(|q| kyubi_core::QualityClass::from_code(q).is_none())
                        || (sample.status.is_some() && sample.quality.is_none())
                    {
                        self.io = None;
                        self.phase = Phase::Failed;
                        return Err(Error::Protocol);
                    }
                }
                Ok(samples)
            }
            SourceResult::Failed { reason } => Err(Error::Rejected(reason)),
            _ => Err(Error::Protocol),
        }
    }
    /// Confirm protocol close and reap within its separate deadline.
    pub async fn close(&mut self) -> Result<(), Error> {
        if !matches!(self.phase, Phase::Ready | Phase::Open) {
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
        PayloadEncoding::Bytes | PayloadEncoding::OpcUaBinary => true,
        PayloadEncoding::Utf8 => std::str::from_utf8(bytes).is_ok(),
        PayloadEncoding::Json => {
            serde_json::from_slice::<&serde_json::value::RawValue>(bytes).is_ok()
        }
        _ => encoding.decode_scalar(bytes).is_some(),
    }
}

async fn read_frame(
    reader: &mut BufReader<tokio::process::ChildStdout>,
    limit: usize,
) -> Result<Vec<u8>, Error> {
    let mut frame = Vec::new();
    loop {
        let available = reader.fill_buf().await.map_err(|_| Error::Io)?;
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
