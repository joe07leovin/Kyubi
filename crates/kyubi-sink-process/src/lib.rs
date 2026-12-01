//! Installed delivery host. No protocol implementation or mutable log port exists here.
mod adapt;
/// The JSON the hint list adds to a deliver request when it is not empty.
const OLD_LAYOUTS_FIELD: &str = ",\"old_layouts\":[]";
#[cfg(feature = "test-support")]
mod contract_clock;

/// Use the runtime clock for pacing and retry delays.
async fn wait(sleep: tokio::time::Sleep) {
    #[cfg(feature = "test-support")]
    let sleep = contract_clock::timed(sleep);
    sleep.await;
}

pub use adapt::MemoryBudget;
/// A sent-ledger for outputs that act once per record (rule notifications, write suggestions).
pub mod ledger;
pub mod package;
mod position;
/// Preview pieces for "Will send", shared by every package that previews.
pub mod preview;
pub mod sent;
pub mod server;
use async_trait::async_trait;
use futures_util::StreamExt;
use kyubi_adapter_contract::{
    adapter_sink::{
        DeliveryPolicy, MappingRow, Operation, Outcome, PositionStore, Reply, Request, VERSION,
    },
    connection_setup::SetupDraft,
};
use kyubi_core::{LogId, LogReplay, SeqId, Sink, SinkError};
use kyubi_credentials::CredentialValues;
/// Shared runtime document loader.
pub use kyubi_process::data;
use kyubi_process::{Admission, ManagedChild, ProcessSpec};
pub use position::FilePositions;
mod refusal;
pub use refusal::{ResendReport, resend};
mod supervise;
use serde::Serialize;
use std::{collections::BTreeMap, sync::Arc, time::Duration};
pub use supervise::{Finished, Supervisor};
use tokio::io::AsyncWriteExt;

/// Why an output is held: plain words for the screens, and the details (ids, files, settings
/// names) for the program's log only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Held {
    /// What a person reads on the screens: no ids, files or settings names.
    pub reason: String,
    /// What the program's log says, with every id and name.
    pub details: String,
}
impl Held {
    /// A held output with its plain reason and its details.
    pub fn new(reason: impl Into<String>, details: impl Into<String>) -> Self {
        Self {
            reason: reason.into(),
            details: details.into(),
        }
    }
}

/// Diagnostics retain causes; private settings and credentials are never formatted.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Typed package failure retained until the private wire redacts it for its caller.
    #[error("{source}")]
    Cause {
        /// Original typed cause, with its causal chain intact.
        #[source]
        source: Arc<dyn std::error::Error + Send + Sync>,
    },
    /// Permanent, redacted far-side version mismatch; retry cannot repair it.
    #[error("{0}")]
    Compatibility(String),
    /// One-line, credential-redacted operation failure.
    #[error("{0}")]
    Detail(String),
    /// Child or pipe unavailable.
    #[error("delivery process connection closed")]
    Io,
    /// Invalid, uncorrelated or oversized exchange.
    #[error("delivery contract rejected")]
    Protocol,
    /// Destination did not confirm before its captured deadline.
    #[error("delivery confirmation deadline exceeded")]
    Timeout,
    /// Package reported failure; no vendor diagnostic is exposed.
    #[error("destination did not confirm delivery")]
    Destination,
    /// Resources could not be released.
    #[error("delivery resource shutdown failed")]
    Shutdown,
    /// The destination will never accept this record; every earlier one in the batch
    /// was confirmed. Anything not declared this way is "try again".
    #[error("destination never accepts record {at}: {reason}")]
    Refused {
        /// Sequence of the refused record.
        at: SeqId,
        /// Credential-redacted cause from the package (or the host's own size limit).
        reason: String,
    },
    /// Stopped after refusals or a full set-aside store; waits for a person.
    #[error("stopped, waiting for a person: {0}")]
    Stopped(String),
    /// The output could not be prepared: its contract, schema, credential or settings do not
    /// resolve. Only this output is held; its supervisor checks again without spending its
    /// restart budget, and it starts once the cause is fixed.
    #[error("{}", .0.reason)]
    Held(Held),
    /// The output is not this host's: its package resolved without what this host delivers
    /// (a rules log's output whose package declares no rules capability). It leaves this host
    /// with the reason said once, and is not checked again here.
    #[error("{0}")]
    NotHere(String),
    /// The output's mapping contract no longer matches its target ("contract broken: ..."),
    /// or the target could not be checked: this output holds its deliveries, in order, until
    /// the target or the contract is fixed. Its bookmark does not move; others keep going.
    #[error("{0}")]
    Paused(String),
    /// The far side answered with its own error code. Only package data decides whether
    /// that code means "never accepted"; otherwise it is "try again".
    #[error("{reason} (code {code})")]
    Answered {
        /// The far side's code, as its driver reports it.
        code: String,
        /// One plain line from the far side.
        reason: String,
    },
}

impl From<kyubi_process::framing::FrameError> for Error {
    fn from(error: kyubi_process::framing::FrameError) -> Self {
        Self::frame(error)
    }
}
impl Error {
    /// Preserve a concrete package error at the shared capability boundary.
    pub fn cause(source: impl std::error::Error + Send + Sync + 'static) -> Self {
        Self::Cause {
            source: Arc::new(source),
        }
    }

    /// Frame reader outcomes keep their established meaning.
    fn frame(error: kyubi_process::framing::FrameError) -> Self {
        use kyubi_process::framing::FrameError;
        match error {
            FrameError::TooLarge => Self::Protocol,
            FrameError::Closed => Self::Io,
            FrameError::Io(detail) => Self::Detail(detail),
        }
    }
    /// Retain an operating-system error together with the failed path.
    pub fn io(path: &std::path::Path, error: impl std::fmt::Display) -> Self {
        Self::Detail(format!("{}: {error}", path.display()).replace(['\r', '\n'], " "))
    }
    /// Retain a package-owned cause, removing resolved credentials before exposure.
    pub fn destination(error: impl std::fmt::Display, secrets: &CredentialValues) -> Self {
        let mut reason = error.to_string();
        let mut values: Vec<_> = secrets.values().collect();
        values.sort_by_key(|value| std::cmp::Reverse(value.expose().len()));
        for secret in values {
            reason = reason.replace(secret.expose(), "[redacted]");
        }
        Self::Detail(
            reason
                .chars()
                .map(|ch| if ch.is_control() { ' ' } else { ch })
                .collect(),
        )
    }
}

/// Private settings captured at activation, not fetched from ambient state by a child.
pub struct Configuration {
    /// Exact reviewed package declaration, captured by the installed artifact resolver.
    pub package: kyubi_adapter_contract::adapter::InstalledAdapter,
    /// Reviewed launch specification and explicit environment.
    pub process: ProcessSpec,
    /// Exact package-owned delivery budgets.
    pub policy: DeliveryPolicy,
    /// Reviewed adapter settings with credential references only.
    pub settings: SetupDraft,
    /// Approved context passed unchanged to the package.
    pub mappings: Vec<MappingRow>,
    /// Resolved transient values, cleared on drop, never persisted by the host.
    pub credentials: CredentialValues,
}

/// Small injected session capability also used by the common conformance fixture.
#[async_trait]
pub trait Delivery: Send {
    /// Actual current peer evidence from the admitted destination.
    fn peer_versions(&self) -> &[kyubi_adapter_contract::adapter_versions::PeerVersion] {
        &[]
    }
    /// Confirm the whole batch at the destination, or fail without advancing progress.
    async fn deliver(&mut self, envelopes: Vec<Vec<u8>>) -> Result<SeqId, Error>;
    /// Unconfirmed messages to keep on the wire from the next delivery on. Returns whether
    /// the destination takes the host's window; one that does not keeps its own number.
    fn window(&mut self, _in_flight: std::num::NonZeroUsize) -> bool {
        false
    }
    /// The window the destination actually used for the last confirmed delivery, when it
    /// is below the one asked for: its own native limit.
    fn applied_window(&self) -> Option<std::num::NonZeroUsize> {
        None
    }
    /// What the records of the last confirmed delivery were written without, taken once;
    /// none after a refused or failed one.
    fn lost(&mut self) -> Option<kyubi_adapter_contract::adapter_sink::Lost> {
        None
    }
    /// Maintain adapter session obligations at an idle sealed head.
    async fn maintain(&mut self) -> Result<(), Error> {
        Ok(())
    }
    /// The target as it describes itself, for the output's mapping contract; `None` from a
    /// destination that cannot describe its target.
    async fn describe(
        &mut self,
        _only: Vec<String>,
    ) -> Result<Option<Vec<kyubi_adapter_contract::adapter_sink::DescribedField>>, Error> {
        Ok(None)
    }
    /// The record in force before the next delivery ([`kyubi_adapter_contract::adapter_sink::in_force_wire`]
    /// bytes), handed once after the session opens: sent with the next batch only.
    fn resume(&mut self, _in_force: Vec<u8>) {}
    /// The contract (`output@version`) the next deliveries are made under, and its lines.
    fn cite(
        &mut self,
        _contract: Option<String>,
        _lines: Vec<kyubi_adapter_contract::adapter_sink::MappedLine>,
    ) {
    }
    /// Release destination resources.
    async fn close(&mut self) -> Result<(), Error>;
}
/// Session factory; each destination and retry owns a separate mutable session.
#[async_trait]
pub trait DeliveryFactory: Send + Sync {
    /// Fingerprint of reviewed data selections; executable-only upgrades keep their progress.
    fn revision(&self) -> Option<String> {
        None
    }

    /// Open a session for exactly this sealed log.
    async fn open(&self, log: &LogId) -> Result<Box<dyn Delivery>, Error>;

    /// Whether a record of `kind` stays in force until the next of its kind for this
    /// destination (its owner says; the host names no kind), so a session that opens mid-log is
    /// handed the newest one before where it resumes.
    fn in_force(&self, _kind: &kyubi_core::Kind) -> bool {
        false
    }
}

/// Reviewed child factory shared across sessions; mutable resources remain session-owned.
pub struct Host {
    gates: Gates,
    configuration: Configuration,
    admission: Arc<Admission>,
    kept: Option<std::num::NonZeroUsize>,
}
/// The delivery gates of the kinds this host may be handed, read from the owners it is passed
/// (data: the host names no feature), and which of their capabilities the package declares.
#[derive(Clone)]
struct Gates {
    owners: kyubi_core::KindOwners,
    declared: std::collections::BTreeSet<&'static str>,
    /// (log name, capability): a log that only a sink declaring the capability may open.
    logs: Vec<(&'static str, &'static str)>,
    revisioned: bool,
}
impl Gates {
    fn new(
        manifest: &kyubi_adapter_contract::adapter::AdapterManifest,
        owners: &kyubi_core::KindOwners,
    ) -> Result<Self, Error> {
        let mut checked = std::collections::BTreeSet::new();
        let mut declared = std::collections::BTreeSet::new();
        let mut logs = Vec::new();
        let mut revisioned = false;
        for owner in owners.iter() {
            let Some(gate) = owner.gate() else {
                continue;
            };
            if checked.insert(gate.capability) {
                let capability =
                    serde_json::from_value::<kyubi_adapter_contract::adapter_sink::Capability>(
                        serde_json::Value::String(gate.capability.into()),
                    )
                    .map_err(|_| {
                        Error::Detail(format!("Unknown sink capability {}", gate.capability))
                    })?;
                if evidence_support(manifest, capability, gate.label, gate.version)? {
                    declared.insert(gate.capability);
                }
            }
            revisioned |= gate.revisioned && declared.contains(gate.capability);
            if gate.undeclared == kyubi_core::Undeclared::Refuse {
                logs.extend(owner.logs().into_iter().map(|log| (log, gate.capability)));
            }
        }
        Ok(Self {
            owners: owners.clone(),
            declared,
            logs,
            revisioned,
        })
    }
    /// The gate of `kind` that this package does not pass, if any.
    fn undeclared(&self, kind: &kyubi_core::Kind) -> Option<kyubi_core::DeliveryGate> {
        self.owners
            .iter()
            .find(|owner| owner.owns(kind))
            .and_then(|owner| owner.gate())
            .filter(|gate| !self.declared.contains(gate.capability))
    }
    /// Whether a record of `kind` stays in force until the next of its kind (its owner says;
    /// the host names no kind), and this package is handed such records at all.
    fn in_force(&self, kind: &kyubi_core::Kind) -> bool {
        self.owners
            .iter()
            .any(|owner| owner.owns(kind) && owner.in_force())
            && self.undeclared(kind).is_none()
    }
    /// The capability opening `log` needs that this package does not declare, if any.
    fn refused_log(&self, log: &LogId) -> Option<&'static str> {
        self.logs
            .iter()
            .find(|(name, capability)| {
                *name == log.kind.as_str() && !self.declared.contains(capability)
            })
            .map(|(_, capability)| *capability)
    }
}
fn undeclared_capability(capability: &str) -> Error {
    Error::Detail(format!("Package does not declare {capability} capability"))
}
fn evidence_support(
    manifest: &kyubi_adapter_contract::adapter::AdapterManifest,
    capability: kyubi_adapter_contract::adapter_sink::Capability,
    label: &str,
    version: &str,
) -> Result<bool, Error> {
    let enabled = manifest
        .sink
        .as_ref()
        .is_some_and(|d| d.capabilities.contains(&capability));
    if enabled {
        let compatibility = kyubi_adapter_contract::adapter_versions::Compatibility {
            speaks: manifest
                .compatibility
                .speaks
                .iter()
                .filter(|r| r.label == label)
                .cloned()
                .collect(),
            serves: vec![],
            carries: vec![],
            upgrades_from: vec![],
        };
        if compatibility.speaks.is_empty()
            || compatibility
                .check_peer(&[kyubi_adapter_contract::adapter_versions::PeerVersion {
                    label: label.into(),
                    version: Some(version.into()),
                }])
                .is_err()
        {
            return Err(Error::Detail(format!(
                "{capability:?} capability requires a supported {label} version declaration"
            )));
        }
    }
    Ok(enabled)
}
impl Host {
    /// Capture package budgets only after checking the operator's ceilings.
    pub fn new(
        configuration: Configuration,
        ceiling: &DeliveryPolicy,
        admission: Arc<Admission>,
        owners: &kyubi_core::KindOwners,
    ) -> Result<Self, Error> {
        configuration
            .policy
            .within(ceiling)
            .map_err(|_| Error::Protocol)?;
        let manifest = &configuration.package.manifest;
        let gates = Gates::new(manifest, owners)?;
        manifest
            .compatibility
            .check_selection(&configuration.settings)
            .map_err(|error| Error::Detail(error.to_string()))?;
        manifest
            .validate_credentials()
            .map_err(|_| Error::Protocol)?;
        if manifest.resources != kyubi_adapter_contract::adapter::ResourceKind::Sink
            || manifest.contract != kyubi_adapter_contract::adapter_sink::CONTRACT
            || manifest.sink.as_ref().map(|s| &s.policy) != Some(&configuration.policy)
        {
            return Err(Error::Protocol);
        }
        manifest
            .setup
            .validate_draft_details(&configuration.settings)
            .map_err(|_| Error::Protocol)?;
        let mut expected = std::collections::BTreeSet::new();
        for requirement in &manifest.credentials {
            if configuration
                .settings
                .values
                .get(&requirement.field)
                .is_some_and(|reference| !reference.is_empty())
            {
                let value = configuration
                    .credentials
                    .get(&requirement.field)
                    .ok_or(Error::Protocol)?;
                if value.expose().len() > requirement.value_max_bytes.get() {
                    return Err(Error::Protocol);
                }
                expected.insert(&requirement.field);
            }
        }
        if configuration
            .credentials
            .keys()
            .collect::<std::collections::BTreeSet<_>>()
            != expected
        {
            return Err(Error::Protocol);
        }

        if !configuration.process.executable.is_absolute() {
            return Err(Error::Protocol);
        }
        Ok(Self {
            gates,
            configuration,
            admission,
            kept: None,
        })
    }
    /// Keep the last `bytes` of each child's error output and show them, redacted, with
    /// the cause of a failure. Without this the output is discarded.
    pub fn keeping(mut self, bytes: std::num::NonZeroUsize) -> Self {
        self.kept = Some(bytes);
        self
    }
    /// Validate using the same reviewed artifact without delivering or altering progress.
    pub async fn validate(&self) -> Result<(), Error> {
        let mut session = self.spawn(None).await?;
        if !matches!(
            session
                .exchange(
                    Operation::Validate {
                        settings: self.configuration.settings.clone()
                    },
                    None
                )
                .await?,
            Outcome::Valid {}
        ) {
            return Err(Error::Protocol);
        }
        session.close().await
    }
    /// Open the destination as the running output would, check the versions it announces
    /// against the package's own rule, and close: no record delivered, no position changed.
    /// Returns the versions the destination announced.
    ///
    /// # Errors
    /// The destination cannot be opened, or announces a version the package does not accept.
    pub async fn check(
        &self,
        log: &LogId,
    ) -> Result<Vec<kyubi_adapter_contract::adapter_versions::PeerVersion>, Error> {
        if let Some(capability) = self.gates.refused_log(log) {
            return Err(undeclared_capability(capability));
        }
        let mut session = self.spawn(Some(log)).await?;
        if let Err(error) = self.open_session(&mut session, log).await {
            return Err(session.explained(error).await);
        }
        let versions = session.peers.clone();
        Delivery::close(&mut session).await?;
        Ok(versions)
    }
    /// Open the destination as the running output would, read back what landed there (newest
    /// first, at most `limit`), and close: nothing delivered, no position changed.
    ///
    /// # Errors
    /// The package cannot read back its target, or the destination cannot be opened.
    pub async fn arrived(
        &self,
        log: &LogId,
        limit: std::num::NonZeroUsize,
        after: Option<String>,
    ) -> Result<
        (
            Vec<kyubi_adapter_contract::adapter_sink::ArrivedItem>,
            Option<String>,
        ),
        Error,
    > {
        let reads = self
            .configuration
            .package
            .manifest
            .sink
            .as_ref()
            .is_some_and(|d| {
                d.capabilities
                    .contains(&kyubi_adapter_contract::adapter_sink::Capability::Arrived)
            });
        if !reads {
            return Err(Error::Detail(
                "this output cannot read back what arrived at its target".into(),
            ));
        }
        if let Some(capability) = self.gates.refused_log(log) {
            return Err(undeclared_capability(capability));
        }
        let mut session = self.spawn(Some(log)).await?;
        if let Err(error) = self.open_session(&mut session, log).await {
            return Err(session.explained(error).await);
        }
        let answer = match session
            .exchange(Operation::Arrived { limit, after }, None)
            .await
        {
            Ok(Outcome::Arrived { items, next }) => Ok((items, next)),
            Ok(_) => Err(Error::Protocol),
            Err(error) => Err(session.explained(error).await),
        };
        Delivery::close(&mut session).await?;
        answer
    }
    /// Open the destination as the running output would, have the package render what a
    /// delivery under `lines` would send for `envelopes` (recent sealed records), and close:
    /// nothing is sent and no position changes. At most `limit` items, secrets masked.
    ///
    /// # Errors
    /// The package cannot render without sending, or the destination cannot be opened.
    pub async fn preview(
        &self,
        log: &LogId,
        envelopes: &[kyubi_core::Envelope],
        lines: Vec<kyubi_adapter_contract::adapter_sink::MappedLine>,
        limit: std::num::NonZeroUsize,
    ) -> Result<(Vec<kyubi_adapter_contract::adapter_sink::PreviewItem>, u64), Error> {
        let renders = self
            .configuration
            .package
            .manifest
            .sink
            .as_ref()
            .is_some_and(|d| {
                d.capabilities
                    .contains(&kyubi_adapter_contract::adapter_sink::Capability::Preview)
            });
        if !renders {
            return Err(Error::Detail(
                "this output cannot show what it will send without sending it".into(),
            ));
        }
        if let Some(capability) = self.gates.refused_log(log) {
            return Err(undeclared_capability(capability));
        }
        let (stored, old_layouts) = kyubi_adapter_contract::adapter_sink::to_delivery(envelopes);
        let opened = envelopes
            .iter()
            .enumerate()
            .filter(|(_, e)| kyubi_adapter_contract::adapter_sink::is_opened(e))
            .map(|(index, e)| kyubi_adapter_contract::adapter_sink::Opened {
                index,
                record: e.record().to_bytes(),
            })
            .collect();
        let mut session = self.spawn(Some(log)).await?;
        if let Err(error) = self.open_session(&mut session, log).await {
            return Err(session.explained(error).await);
        }
        let answer = match session
            .exchange(
                Operation::Preview {
                    envelopes: stored,
                    old_layouts,
                    opened,
                    lines,
                    limit,
                },
                None,
            )
            .await
        {
            Ok(Outcome::Previewed { items, more }) => Ok((items, more)),
            Ok(_) => Err(Error::Protocol),
            Err(error) => Err(session.explained(error).await),
        };
        Delivery::close(&mut session).await?;
        answer
    }
    async fn spawn(&self, log: Option<&LogId>) -> Result<Session, Error> {
        let mut specification = self.configuration.process.clone();
        if let Some(log) = log
            && let Some(root) = specification.environment.get(std::ffi::OsStr::new(
                kyubi_adapter_contract::adapter_source::DATA_DIRECTORY_ENV,
            ))
        {
            let root = std::path::PathBuf::from(root);
            if !root.is_absolute() {
                return Err(Error::Protocol);
            }
            let directory = kyubi_process::fingerprint_directory(&root, &log.genesis().to_string())
                .map_err(|error| Error::io(&root, error))?;
            specification.environment.insert(
                kyubi_adapter_contract::adapter_source::DATA_DIRECTORY_ENV.into(),
                directory.into_os_string(),
            );
        }
        let permit = self
            .admission
            .acquire()
            .map_err(|error| Error::io(&specification.executable, error))?;
        let (mut child, tail) = match self.kept {
            Some(kept) => ManagedChild::start_keeping(&specification, permit, kept)
                .await
                .map(|(child, tail)| (child, Some(tail))),
            None => ManagedChild::start(&specification, permit)
                .await
                .map(|child| (child, None)),
        }
        .map_err(|error| Error::io(&specification.executable, error))?;
        let stdin = child
            .get()
            .map_err(|error| Error::io(&specification.executable, error))?
            .stdin
            .take()
            .ok_or(Error::Io)?;
        let stdout = child
            .get()
            .map_err(|error| Error::io(&specification.executable, error))?
            .stdout
            .take()
            .ok_or(Error::Io)?;
        Ok(Session {
            windowed: self
                .configuration
                .package
                .manifest
                .sink
                .as_ref()
                .is_some_and(|d| {
                    d.capabilities
                        .contains(&kyubi_adapter_contract::adapter_sink::Capability::Window)
                }),
            window: None,
            applied: None,
            lost: None,
            describes: self
                .configuration
                .package
                .manifest
                .sink
                .as_ref()
                .is_some_and(|d| {
                    d.capabilities
                        .contains(&kyubi_adapter_contract::adapter_sink::Capability::Describe)
                }),
            contract: None,
            lines: Vec::new(),
            in_force: None,
            maps: self
                .configuration
                .package
                .manifest
                .sink
                .as_ref()
                .is_some_and(|d| {
                    d.capabilities
                        .contains(&kyubi_adapter_contract::adapter_sink::Capability::Mapped)
                }),
            gates: self.gates.clone(),
            peers: Vec::new(),
            child,
            stdin,
            input: kyubi_process::framing::PrivateInput::new(
                stdout,
                self.configuration.policy.response_bytes,
            ),
            next: 1,
            path: specification.executable,
            secrets: self.configuration.credentials.clone(),
            policy: self.configuration.policy.clone(),
            tail,
        })
    }
}
#[async_trait]
impl DeliveryFactory for Host {
    fn revision(&self) -> Option<String> {
        if !self.gates.revisioned {
            return None;
        }
        use sha2::{Digest, Sha256};
        let manifest = &self.configuration.package.manifest;
        let mut hash = Sha256::new();
        for (key, path) in &manifest.data {
            hash.update((key.len() as u64).to_be_bytes());
            hash.update(key.as_bytes());
            if let Some(file) = manifest.files.iter().find(|file| &file.path == path) {
                hash.update(file.sha256.as_bytes());
            }
        }
        for (key, value) in &self.configuration.settings.values {
            hash.update((key.len() as u64).to_be_bytes());
            hash.update(key.as_bytes());
            hash.update((value.len() as u64).to_be_bytes());
            hash.update(value.as_bytes());
        }
        Some(kyubi_fs::hex::encode(&hash.finalize()))
    }

    fn in_force(&self, kind: &kyubi_core::Kind) -> bool {
        self.gates.in_force(kind)
    }

    async fn open(&self, log: &LogId) -> Result<Box<dyn Delivery>, Error> {
        if let Some(capability) = self.gates.refused_log(log) {
            return Err(undeclared_capability(capability));
        }
        let mut session = self.spawn(Some(log)).await?;
        match self.open_session(&mut session, log).await {
            Ok(()) => Ok(Box::new(session)),
            Err(error) => Err(session.explained(error).await),
        }
    }
}
impl Host {
    async fn open_session(&self, session: &mut Session, log: &LogId) -> Result<(), Error> {
        let outcome = session
            .exchange(
                Operation::Open {
                    log: log.to_string(),
                    settings: self.configuration.settings.clone(),
                    mappings: self.configuration.mappings.clone(),
                },
                Some(&self.configuration.credentials),
            )
            .await?;
        if !matches!(outcome, Outcome::Opened {}) {
            return Err(Error::Protocol);
        }
        let compatibility = &self.configuration.package.manifest.compatibility;
        if !compatibility.speaks.is_empty() {
            let Outcome::PeerVersions { versions } =
                session.exchange(Operation::PeerVersions {}, None).await?
            else {
                return Err(Error::Protocol);
            };
            compatibility.check_peer(&versions).map_err(|cause| {
                Error::Compatibility(
                    Error::destination(cause, &self.configuration.credentials).to_string(),
                )
            })?;
            session.peers = versions;
        }
        Ok(())
    }
}
struct Session {
    windowed: bool,
    window: Option<std::num::NonZeroUsize>,
    applied: Option<std::num::NonZeroUsize>,
    /// What the runs of the delivery in progress were written without, as the package said.
    lost: Option<kyubi_adapter_contract::adapter_sink::Lost>,
    /// Whether the package describes its target and takes the contract's name.
    describes: bool,
    /// The contract the next batches are delivered under, sent to a describing package.
    contract: Option<String>,
    /// The contract's lines, sent with it: the package writes from them.
    lines: Vec<kyubi_adapter_contract::adapter_sink::MappedLine>,
    /// Whether the package writes from the contract's lines.
    maps: bool,
    /// The record in force to send with the next batch only (see [`Delivery::resume`]).
    in_force: Option<Vec<u8>>,
    gates: Gates,
    peers: Vec<kyubi_adapter_contract::adapter_versions::PeerVersion>,
    path: std::path::PathBuf,
    secrets: CredentialValues,
    child: ManagedChild,
    stdin: tokio::process::ChildStdin,
    input: kyubi_process::framing::PrivateInput<tokio::process::ChildStdout>,
    next: u64,
    policy: DeliveryPolicy,
    tail: Option<kyubi_process::ErrorTail>,
}
#[derive(Serialize)]
struct PrivateOperation<'a> {
    #[serde(flatten)]
    operation: Operation,
    #[serde(skip_serializing_if = "Option::is_none")]
    credentials: Option<BTreeMap<&'a str, &'a str>>,
}
#[derive(Serialize)]
struct PrivateRequest<'a> {
    version: u32,
    request_id: u64,
    operation: PrivateOperation<'a>,
}
impl Session {
    /// Add the package's kept error output to a failure that ended or broke the exchange.
    /// Answers the host acts on (refused, timeout, version mismatch) are left as they are.
    async fn explained(&mut self, error: Error) -> Error {
        let Some(tail) = &self.tail else {
            return error;
        };
        if !matches!(
            error,
            Error::Io | Error::Protocol | Error::Destination | Error::Shutdown | Error::Detail(_)
        ) {
            return error;
        }
        // A child that just failed may still be writing its last words.
        if let Ok(child) = self.child.get() {
            let _ = tokio::time::timeout(Duration::from_millis(100), child.wait()).await;
        }
        let output = tail.text();
        if output.is_empty() {
            return error;
        }
        Error::destination(
            format!("{error}; package error output: {output}"),
            &self.secrets,
        )
    }
    async fn deliver_run(&mut self, run: Vec<kyubi_core::Envelope>) -> Result<(), Error> {
        let expected = run.last().ok_or(Error::Protocol)?.id().get();
        let first = expected + 1 - run.len() as u64;
        let (envelopes, old_layouts) = kyubi_adapter_contract::adapter_sink::to_delivery(&run);
        let opened = kyubi_adapter_contract::adapter_sink::opened_of(&run);
        let in_force = self.in_force.take();
        match self
            .exchange(
                Operation::Deliver {
                    envelopes,
                    window: self.window,
                    old_layouts,
                    opened,
                    contract: if self.describes || self.maps {
                        self.contract.clone()
                    } else {
                        None
                    },
                    lines: if self.maps {
                        self.lines.clone()
                    } else {
                        Vec::new()
                    },
                    in_force,
                },
                None,
            )
            .await?
        {
            // A loss names a record of this batch and at least one value; anything else is not
            // an answer to this delivery.
            Outcome::Delivered {
                through,
                window,
                lost,
            } if through == expected
                && lost
                    .as_ref()
                    .is_none_or(|l| l.values > 0 && (first..=expected).contains(&l.at)) =>
            {
                if self.window.is_some() {
                    self.applied = window;
                }
                if let Some(lost) = lost {
                    match &mut self.lost {
                        Some(earlier) => earlier.add(&lost),
                        None => self.lost = Some(lost),
                    }
                }
                Ok(())
            }
            Outcome::Refused { at, reason } if (first..=expected).contains(&at) => {
                Err(Error::Refused {
                    at: SeqId::new(at).map_err(|_| Error::Protocol)?,
                    reason: Error::destination(reason, &self.secrets).to_string(),
                })
            }
            _ => Err(Error::Protocol),
        }
    }
    async fn exchange(
        &mut self,
        operation: Operation,
        credentials: Option<&CredentialValues>,
    ) -> Result<Outcome, Error> {
        let request = PrivateRequest {
            version: VERSION,
            request_id: self.next,
            operation: PrivateOperation {
                operation,
                credentials: credentials
                    .map(|v| v.iter().map(|(k, v)| (k.as_str(), v.expose())).collect()),
            },
        };
        let bytes = kyubi_process::encode_private(&request, self.policy.request_bytes.get())
            .map_err(|_| Error::Protocol)?;
        let reply = tokio::time::timeout(
            Duration::from_millis(self.policy.ack_timeout_ms.get()),
            async {
                self.stdin
                    .write_all(&bytes)
                    .await
                    .map_err(|error| Error::io(&self.path, error))?;
                self.stdin
                    .flush()
                    .await
                    .map_err(|error| Error::io(&self.path, error))?;
                let frame = self
                    .input
                    .frame()
                    .await
                    .map_err(|error| Error::io(&self.path, Error::from(error)))?;
                if !kyubi_process::json::within_depth(frame, self.policy.json_depth.get()) {
                    return Err(Error::Protocol);
                }
                let reply: Reply = serde_json::from_slice(frame).map_err(|_| Error::Protocol)?;
                self.input.clear_frame();
                Ok(reply)
            },
        )
        .await
        .map_err(|_| Error::Timeout)??;
        if reply.version != VERSION || reply.request_id != self.next {
            return Err(Error::Protocol);
        }
        self.next = self.next.checked_add(1).ok_or(Error::Protocol)?;
        match reply.outcome {
            Outcome::Failed {} => Err(Error::Destination),
            Outcome::Rejected { reason } => Err(Error::destination(reason, &self.secrets)),
            outcome => Ok(outcome),
        }
    }
}
#[async_trait]
impl Delivery for Session {
    fn peer_versions(&self) -> &[kyubi_adapter_contract::adapter_versions::PeerVersion] {
        &self.peers
    }
    fn window(&mut self, in_flight: std::num::NonZeroUsize) -> bool {
        if self.windowed {
            self.window = Some(in_flight);
        }
        self.windowed
    }
    fn applied_window(&self) -> Option<std::num::NonZeroUsize> {
        self.applied
    }
    fn lost(&mut self) -> Option<kyubi_adapter_contract::adapter_sink::Lost> {
        self.lost.take()
    }
    async fn deliver(&mut self, envelopes: Vec<Vec<u8>>) -> Result<SeqId, Error> {
        // What a refused or failed delivery's confirmed runs lost is not this one's.
        self.lost = None;
        match self.deliver_all(envelopes).await {
            Ok(through) => Ok(through),
            Err(error) => {
                self.lost = None;
                Err(self.explained(error).await)
            }
        }
    }

    async fn maintain(&mut self) -> Result<(), Error> {
        match self.maintain_once().await {
            Ok(()) => Ok(()),
            Err(error) => Err(self.explained(error).await),
        }
    }
    async fn describe(
        &mut self,
        only: Vec<String>,
    ) -> Result<Option<Vec<kyubi_adapter_contract::adapter_sink::DescribedField>>, Error> {
        if !self.describes {
            return Ok(None);
        }
        let lines = self.lines.clone();
        match self
            .exchange(Operation::Describe { only, lines }, None)
            .await
        {
            Ok(Outcome::Described { fields }) => Ok(Some(fields)),
            Ok(_) => Err(Error::Protocol),
            Err(error) => Err(self.explained(error).await),
        }
    }
    fn cite(
        &mut self,
        contract: Option<String>,
        lines: Vec<kyubi_adapter_contract::adapter_sink::MappedLine>,
    ) {
        self.contract = contract;
        self.lines = lines;
    }
    fn resume(&mut self, in_force: Vec<u8>) {
        self.in_force = Some(in_force);
    }
    async fn close(&mut self) -> Result<(), Error> {
        match self.close_once().await {
            Ok(()) => Ok(()),
            Err(error) => Err(self.explained(error).await),
        }
    }
}
impl Session {
    async fn deliver_all(&mut self, envelopes: Vec<Vec<u8>>) -> Result<SeqId, Error> {
        let decoded = kyubi_adapter_contract::adapter_sink::decode_chain(&envelopes)
            .map_err(|_| Error::Protocol)?;
        let through = decoded.last().ok_or(Error::Protocol)?.id();
        // Legacy binaries never see the new record code. Confirm every non-context run
        // before acknowledging the original contiguous host batch.
        let mut run = Vec::new();
        for envelope in decoded {
            match self.gates.undeclared(&envelope.kind()) {
                Some(gate) if gate.undeclared == kyubi_core::Undeclared::Refuse => {
                    return Err(undeclared_capability(gate.capability));
                }
                Some(_) => {
                    if !run.is_empty() {
                        self.deliver_run(std::mem::take(&mut run)).await?;
                    }
                }
                None => run.push(envelope),
            }
        }
        if !run.is_empty() {
            self.deliver_run(run).await?;
        }
        Ok(through)
    }

    async fn maintain_once(&mut self) -> Result<(), Error> {
        if matches!(
            self.exchange(Operation::Maintain {}, None).await?,
            Outcome::Maintained {}
        ) {
            Ok(())
        } else {
            Err(Error::Protocol)
        }
    }
    async fn close_once(&mut self) -> Result<(), Error> {
        if !matches!(
            self.exchange(Operation::Close {}, None).await?,
            Outcome::Closed {}
        ) {
            return Err(Error::Protocol);
        }
        self.stdin
            .shutdown()
            .await
            .map_err(|error| Error::io(&self.path, error))?;
        let status = tokio::time::timeout(
            Duration::from_millis(self.policy.ack_timeout_ms.get()),
            self.child
                .get()
                .map_err(|error| Error::io(&self.path, error))?
                .wait(),
        )
        .await
        .map_err(|_| Error::Timeout)?
        .map_err(|_| Error::Io)?;
        if status.success() {
            Ok(())
        } else {
            Err(Error::Shutdown)
        }
    }
}

/// The output's mapping contract, checked before each batch (docs/designs/output-mapping.md).
/// The host knows no schema: the check is given to it, built from the signed contract.
pub trait ContractCheck: Send + Sync {
    /// The name each batch carries (`output@version`).
    fn cite(&self) -> String;
    /// Explicit output label language, if the signed contract selects one.
    fn language(&self) -> Option<&str> {
        None
    }
    /// How long the target's own description is trusted before it is read again.
    fn describe_every(&self) -> Duration;
    /// How long a target that does not answer "describe yourself" is retried like any
    /// delivery failure before this output pauses with the reason (a short blip needs no
    /// person; a target that stays silent is said).
    fn describe_patience(&self) -> Duration;
    /// The containers (tables, classes) the contract maps: all the target is asked about.
    fn containers(&self) -> Vec<String>;
    /// The contract's lines, sent with each batch so the package writes from them.
    fn lines(&self) -> Vec<kyubi_adapter_contract::adapter_sink::MappedLine> {
        Vec::new()
    }
    /// Check the target's description against the contract: `Err` names what broke, in
    /// plain words ("contract broken: ...").
    ///
    /// # Errors
    /// The contract no longer matches the target.
    fn check(
        &self,
        fields: &[kyubi_adapter_contract::adapter_sink::DescribedField],
    ) -> Result<(), String>;
}
/// Read a newer signed revision. None keeps the batch on its current revision.
pub type ContractUpdate =
    dyn Fn(Option<&str>) -> Result<Option<Arc<dyn ContractCheck>>, String> + Send + Sync;

/// One independent, durable destination. Failure never owns or locks the ingestion writer.
pub struct ProcessSink {
    destination: String,
    /// The signed mapping contract, and when the target last matched it.
    contract: Option<(Arc<dyn ContractCheck>, Option<tokio::time::Instant>)>,
    updates: Option<Arc<ContractUpdate>>,
    policy: DeliveryPolicy,
    factory: Arc<dyn DeliveryFactory>,
    positions: Arc<dyn PositionStore>,
    position: Option<SeqId>,
    observer: Option<Arc<dyn kyubi_adapter_contract::operations::PublishObserver>>,
    log: Option<LogId>,
    refusals: refusal::Refusals,
    host: kyubi_adapter_contract::adapter_sink::HostPolicy,
    /// Self-adjusting batch size and in-flight window.
    sizes: adapt::Sizes,
    /// Whether the destination took the host's window at the last delivery.
    windowed: bool,
    /// Bytes of unconfirmed batches, shared with the host's other destinations.
    memory: Arc<MemoryBudget>,
    /// Timeouts in a row of one record at the smallest batch.
    slow: u32,
    /// The shared wait-and-retry piece, from the host settings.
    wait: kyubi_retry::Backoff,
    /// Failures in a row; at `down_after` the destination is down.
    failures: u32,
    /// Whether "delivering" is said since the last failure (said once, not per batch).
    delivering: bool,
    /// Earliest start of the next batch under the records-per-second ceiling.
    paced_until: tokio::time::Instant,
    /// A bookmark save running on the blocking pool. A cancelled turn leaves it here and
    /// the next disk step finishes it first, so saves land in order, never backwards.
    saving: Option<Saving>,
    /// Since when the target has not answered "describe yourself"; cleared by an answer.
    describe_failing: Option<tokio::time::Instant>,
    /// Whether unchecked fields were reported for a contract: cleared once it is gone.
    unchecked_said: bool,
    /// The newest record in force at or before a position (the position, and the record):
    /// kept as batches confirm, and with the checkpoint (`kept`), so a destination that
    /// resumes reads the log for it only when nothing is kept.
    in_force: Option<(Option<SeqId>, Option<kyubi_core::Envelope>)>,
    /// The record in force kept with the checkpoint now; `None`: not known.
    kept: Option<Option<kyubi_adapter_contract::adapter_sink::KeptRecord>>,
    /// A session opened and has not yet been handed the record in force where it resumes.
    resume_pending: bool,
    /// Where the values confirmed records were written without are counted, durably.
    losses: Option<Arc<dyn kyubi_adapter_contract::adapter_sink::LossStore>>,
    /// The count so far (read from the store when the destination binds).
    lost: kyubi_adapter_contract::adapter_sink::LossSummary,
    /// Whether the log was told of a loss since the destination bound (said once, not per batch).
    lost_said: bool,
}
impl ProcessSink {
    /// Bind the injected factory and position store to one declared destination identity.
    pub fn new(
        destination: String,
        policy: DeliveryPolicy,
        host: kyubi_adapter_contract::adapter_sink::HostPolicy,
        factory: Arc<dyn DeliveryFactory>,
        positions: Arc<dyn PositionStore>,
    ) -> Result<Self, Error> {
        if destination.is_empty() || destination.chars().any(char::is_control) {
            return Err(Error::Protocol);
        }
        host.validate(&policy).map_err(Error::Detail)?;
        let wait = kyubi_retry::Backoff::new(
            Duration::from_millis(host.wait_initial_ms.get()),
            Duration::from_millis(host.wait_max_ms.get()),
            kyubi_retry::Jitter::percent(host.wait_spread_percent)
                .ok_or_else(|| Error::Detail("wait_spread_percent exceeds 100".into()))?,
            host.wait_multiplier,
        );
        let ordered = policy.ordered;
        Ok(Self {
            wait,
            failures: 0,
            delivering: false,
            paced_until: tokio::time::Instant::now(),
            saving: None,
            describe_failing: None,
            unchecked_said: false,
            in_force: None,
            kept: None,
            resume_pending: true,
            losses: None,
            lost: kyubi_adapter_contract::adapter_sink::LossSummary::default(),
            lost_said: false,
            contract: None,
            updates: None,
            sizes: adapt::Sizes::new(&policy, &policy, &host),
            windowed: false,
            memory: MemoryBudget::new(host.delivery_memory_bytes),
            slow: 0,
            destination,
            host,
            policy,
            factory,
            positions,
            position: None,
            observer: None,
            log: None,
            refusals: refusal::Refusals {
                ordered,
                ..refusal::Refusals::default()
            },
        })
    }
    /// Let sizes grow to the host's ceilings (`sink-process-defaults.toml`); the package's
    /// own batch and in-flight numbers are then only where they start. Without this they
    /// are also the most it takes. The package's request bytes stay its limit.
    pub fn bounded(mut self, ceiling: &DeliveryPolicy) -> Result<Self, Error> {
        let mut bounds = ceiling.clone();
        bounds.request_bytes = self.policy.request_bytes;
        self.host.validate(&bounds).map_err(Error::Detail)?;
        self.sizes = adapt::Sizes::new(&self.policy, &bounds, &self.host);
        Ok(self)
    }
    /// Share one memory budget with the host's other destinations. Without this, the
    /// destination has a budget of its own of `delivery_memory_bytes`.
    pub fn sharing(mut self, memory: Arc<MemoryBudget>) -> Result<Self, Error> {
        if memory.bytes() < self.policy.request_bytes.get() {
            return Err(Error::Detail(
                "delivery_memory_bytes is smaller than one request".into(),
            ));
        }
        self.memory = memory;
        Ok(self)
    }
    /// The host settings this destination runs on.
    pub fn host_policy(&self) -> &kyubi_adapter_contract::adapter_sink::HostPolicy {
        &self.host
    }
    /// Whether this destination shares `memory` (the same budget, not an equal one).
    pub fn shares(&self, memory: &Arc<MemoryBudget>) -> bool {
        Arc::ptr_eq(&self.memory, memory)
    }
    /// Keep records the destination never accepts beside the position, within `policy`.
    /// Without a store, the first refusal stops the destination (nothing is skipped).
    pub fn setting_aside(
        mut self,
        store: Arc<dyn kyubi_adapter_contract::adapter_sink::SetAsideStore>,
        policy: kyubi_adapter_contract::adapter_sink::SetAsidePolicy,
    ) -> Self {
        self.refusals.store = Some(store);
        self.refusals.policy = Some(policy);
        self
    }
    /// Count the values confirmed records were written without in `store`, beside the
    /// position, once per record. Without a store they are logged and observed, and counted
    /// only while this destination runs.
    #[must_use]
    pub fn counting_losses(
        mut self,
        store: Arc<dyn kyubi_adapter_contract::adapter_sink::LossStore>,
    ) -> Self {
        self.losses = Some(store);
        self
    }
    /// The values confirmed records were written without, as counted so far.
    pub fn lost(&self) -> &kyubi_adapter_contract::adapter_sink::LossSummary {
        &self.lost
    }
    /// Deliver under a signed mapping contract: before each batch the target's own
    /// description is checked against it, and each batch carries the contract's name.
    #[must_use]
    pub fn contracted(mut self, check: Arc<dyn ContractCheck>) -> Self {
        self.contract = Some((check, None));
        self
    }
    /// Follow changes to the signed map, including the first signature after startup.
    #[must_use]
    pub fn following_contract(mut self, updates: Arc<ContractUpdate>) -> Self {
        self.updates = Some(updates);
        self
    }

    /// Check the contract against the target before a batch; `Err(Paused)` holds the batch.
    async fn checked(&mut self, session: &mut dyn Delivery) -> Result<(), Error> {
        if let Some(updates) = &self.updates {
            let current = self.contract.as_ref().map(|(check, _)| check.cite());
            match updates(current.as_deref()) {
                Ok(Some(next)) => self.contract = Some((next, None)),
                Ok(None) => {}
                // The signed contract is gone or unreadable: delivery holds, and nothing said
                // unchecked under it holds any more.
                Err(why) => {
                    if self.unchecked_said {
                        if let Some(observer) = &self.observer {
                            observer.unchecked(&[]);
                        }
                        self.unchecked_said = false;
                    }
                    return Err(Error::Paused(why));
                }
            }
        }
        let Some((check, matched)) = &mut self.contract else {
            // No contract any more: what was said unchecked under the old one no longer holds.
            if self.unchecked_said {
                if let Some(observer) = &self.observer {
                    observer.unchecked(&[]);
                }
                self.unchecked_said = false;
            }
            return Ok(());
        };
        let stale = matched.is_none_or(|at| at.elapsed() >= check.describe_every());
        if stale {
            // The package is told the map first, so it answers for what it really writes.
            session.cite(Some(check.cite()), check.lines());
            // A target that does not answer is retried like a failed delivery; once it has
            // stayed silent for the patience window this output pauses, saying why. A question
            // that hangs is bounded by the delivery deadline, so it counts towards the window
            // (the turn's own outer bound would end it uncounted, and it would never pause).
            let asked = tokio::time::timeout(
                Duration::from_millis(self.policy.ack_timeout_ms.get()),
                session.describe(check.containers()),
            )
            .await
            .unwrap_or(Err(Error::Timeout));
            let described = match asked {
                Ok(described) => {
                    self.describe_failing = None;
                    described
                }
                Err(error) => {
                    let since = *self
                        .describe_failing
                        .get_or_insert_with(tokio::time::Instant::now);
                    if since.elapsed() >= check.describe_patience() {
                        return Err(Error::Paused(format!(
                            "contract cannot be checked: the target has not described itself for {} s: {error}",
                            since.elapsed().as_secs()
                        )));
                    }
                    return Err(error);
                }
            };
            let Some(fields) = described else {
                return Err(Error::Paused(
                    "contract cannot be checked: this output's package does not describe its target"
                        .into(),
                ));
            };
            if let Some(observer) = &self.observer {
                let unchecked: Vec<_> = fields
                    .iter()
                    .filter(|f| !f.source.is_target())
                    .map(|f| kyubi_adapter_contract::operations::UncheckedField {
                        name: f.name.clone(),
                        source: f.source,
                    })
                    .collect();
                observer.unchecked(&unchecked);
                self.unchecked_said = !unchecked.is_empty();
            }
            match check.check(&fields) {
                Ok(()) => *matched = Some(tokio::time::Instant::now()),
                Err(why) => {
                    *matched = None;
                    return Err(Error::Paused(why));
                }
            }
        }
        if !stale {
            session.cite(Some(check.cite()), check.lines());
        }
        Ok(())
    }
    /// The target refused or failed: trust its description no longer.
    fn distrust(&mut self) {
        if let Some((_, matched)) = &mut self.contract {
            *matched = None;
        }
    }
    /// Where the one alarm goes when this destination stops.
    pub fn alarmed(mut self, alarms: Arc<dyn kyubi_core::AlarmSink>) -> Self {
        self.refusals.alarms = Some(alarms);
        self
    }
    /// Why this destination stopped and waits for a person, if it did.
    pub fn stopped(&self) -> Option<&str> {
        self.refusals.stopped.as_deref()
    }
    /// Observe only actual destination progress, never speculative configuration status.
    pub fn observed(
        mut self,
        observer: Arc<dyn kyubi_adapter_contract::operations::PublishObserver>,
    ) -> Self {
        self.observer = Some(observer);
        self
    }
    fn failed(&self, error: &Error) {
        let reason = format!("down: {error}");
        if let Some(observer) = &self.observer {
            observer.failure(&reason);
        }
        if self.failures < self.host.down_after.get() {
            kyubi_fs::say!("{}: {reason}", self.destination);
        }
    }
    /// Count a failure and choose the wait before the next try through the shared retry
    /// piece. The failure that makes the destination down writes the one outage record.
    fn next_wait(&mut self, error: &Error) -> Duration {
        use kyubi_adapter_contract::operations::DestinationState;
        self.failures = self.failures.saturating_add(1);
        self.delivering = false;
        let next_try = self.wait.next_delay();
        let cause = error.to_string();
        let down = self.failures >= self.host.down_after.get();
        if self.failures == self.host.down_after.get() {
            kyubi_fs::say!(
                "{}: outage: down after {} failures in a row: {cause}",
                self.destination,
                self.failures
            );
            if let Some(observer) = &self.observer {
                observer.outage(&cause);
            }
        }
        if let Some(observer) = &self.observer {
            observer.state(&if down {
                DestinationState::Down { cause, next_try }
            } else {
                DestinationState::Waiting { cause, next_try }
            });
        }
        next_try
    }
    /// The far side answered: it is delivering (said from the first answer, not only after an
    /// outage), and an outage ends with its one recovery record.
    fn answered(&mut self) {
        if self.failures == 0 {
            if !self.delivering
                && let Some(observer) = &self.observer
            {
                observer.state(&kyubi_adapter_contract::operations::DestinationState::Delivering);
            }
            self.delivering = true;
            return;
        }
        if self.failures >= self.host.down_after.get() {
            kyubi_fs::say!(
                "{}: recovered after {} failures",
                self.destination,
                self.failures
            );
            if let Some(observer) = &self.observer {
                observer.recovered();
            }
        }
        self.failures = 0;
        self.wait.reset();
        self.delivering = true;
        if let Some(observer) = &self.observer {
            observer.state(&kyubi_adapter_contract::operations::DestinationState::Delivering);
        }
    }
    /// Hold the next batch until the records-per-second ceiling allows it. Old records
    /// after an outage are paced too, so a catch-up never floods the far side.
    async fn pace(&mut self, records: usize) {
        let now = tokio::time::Instant::now();
        if self.paced_until > now {
            wait(tokio::time::sleep_until(self.paced_until)).await;
        }
        let spacing =
            Duration::from_secs_f64(records as f64 / self.host.records_per_second.get() as f64);
        self.paced_until = self.paced_until.max(now) + spacing;
    }
    /// Failures in a row so far.
    pub fn failures(&self) -> u32 {
        self.failures
    }
    async fn finish(
        &mut self,
        log: &mut dyn LogReplay,
        session: &mut dyn Delivery,
    ) -> Result<(), SinkError> {
        let head = log.head().map(|head| head.id());
        let result = tokio::time::timeout(
            Duration::from_millis(self.policy.ack_timeout_ms.get()),
            async {
                while self.position < head {
                    if !self.turn(log, session).await? {
                        return Err(Error::Protocol);
                    }
                }
                session.close().await
            },
        )
        .await
        .map_err(|_| SinkError::Delivery(Box::new(Error::Timeout)))?;
        result.map_err(|error| SinkError::Delivery(Box::new(error)))
    }
    /// Deliver one bounded sealed prefix. Save only a complete, exact confirmation.
    pub async fn turn(
        &mut self,
        log: &mut dyn LogReplay,
        session: &mut dyn Delivery,
    ) -> Result<bool, Error> {
        self.saved().await?;
        if let Some(bound) = &self.log {
            if bound != log.log() {
                return Err(Error::Protocol);
            }
        } else {
            if let Some(revision) = self.factory.revision() {
                let (positions, name, id) = (
                    self.positions.clone(),
                    self.destination.clone(),
                    log.log().clone(),
                );
                refusal::on_disk(move || positions.select_revision(&name, &id, &revision))
                    .await?
                    .map_err(|e| Error::Detail(e.to_string()))?;
            }
            self.bind(log).await?;
        }
        if let Some(reason) = &self.refusals.stopped {
            return Err(Error::Stopped(reason.clone()));
        }
        self.checked(session).await?;
        let from = match self.position {
            Some(id) => id.next().map_err(|_| Error::Protocol)?,
            None => SeqId::FIRST,
        };
        // A session that opened mid-log is handed the record in force before `from`, once.
        let in_force = if self.resume_pending {
            self.in_force_before(log, from)
                .await?
                .map(|e| kyubi_adapter_contract::adapter_sink::in_force_wire(&e))
        } else {
            None
        };
        let mut in_batch = Vec::new();
        let mut replay = log.replay(from);
        let mut batch = Vec::new();
        let mut old_hints = 0;
        let mut through = None;
        // Reserve the exact empty frame and longest correlation spelling once.
        // Each encoded byte-array adds its own length and, after the first, one comma.
        let empty = Request {
            version: VERSION,
            request_id: u64::MAX,
            operation: Operation::Deliver {
                envelopes: vec![],
                window: Some(std::num::NonZeroUsize::MAX),
                old_layouts: vec![],
                opened: vec![],
                // Room for the longest contract name the host may cite.
                contract: self.contract.as_ref().map(|(check, _)| check.cite()),
                // Room for the contract's lines, sent with every batch.
                lines: self
                    .contract
                    .as_ref()
                    .map(|(check, _)| check.lines())
                    .unwrap_or_default(),
                // Room for the record in force, sent with this batch only.
                in_force: in_force.clone(),
            },
        };
        let mut used = kyubi_process::encode_private(&empty, self.policy.request_bytes.get())
            .map_err(|_| Error::Protocol)?
            .len();
        // Memory other destinations hold now; the first record is always taken (it waits).
        let memory = self.memory.available();
        let mut filled = adapt::Filled::Full;
        let mut last = 0;
        while batch.len() < self.sizes.batch() {
            // Losses counted through a position the bookmark had not reached (a restart between
            // counting and saving): the batch ends there, so it is not counted twice.
            if through.is_some() && through == self.lost.through && through > self.position {
                filled = adapt::Filled::Head;
                break;
            }
            let Some(next) = replay.next().await else {
                filled = adapt::Filled::Head;
                break;
            };
            let envelope = next.map_err(|error| Error::Detail(error.to_string()))?;
            let id = envelope.id();
            if id != through.and_then(|id: SeqId| id.next().ok()).unwrap_or(from) {
                return Err(Error::Protocol);
            }
            // The package receives the stored bytes; an old envelope adds its layout hint, and
            // the first one the hint list itself. Both are counted exactly.
            let stored = envelope.to_bytes();
            let hint = if envelope.old_layout() {
                let (_, hints) = kyubi_adapter_contract::adapter_sink::to_delivery(
                    std::slice::from_ref(&envelope),
                );
                let entry = kyubi_process::encode_private(&hints[0], usize::MAX)
                    .map_err(|_| Error::Protocol)?
                    .len();
                entry
                    + if old_hints == 0 {
                        OLD_LAYOUTS_FIELD.len()
                    } else {
                        1
                    }
            } else {
                0
            };
            // An envelope opened at rest also carries its inner record (counted with room for
            // the list's name, so never under).
            let hint = hint
                + if kyubi_adapter_contract::adapter_sink::is_opened(&envelope) {
                    let entry = kyubi_adapter_contract::adapter_sink::Opened {
                        index: usize::MAX,
                        record: envelope.record().to_bytes(),
                    };
                    kyubi_process::encode_private(&entry, usize::MAX)
                        .map_err(|_| Error::Protocol)?
                        .len()
                        + r#","opened":[]"#.len()
                } else {
                    0
                };
            let comma = usize::from(!batch.is_empty());
            let remaining = self
                .policy
                .request_bytes
                .get()
                .saturating_sub(used)
                .saturating_sub(comma)
                .saturating_sub(hint);
            let encoded = match kyubi_process::encode_bounded(&stored, remaining) {
                Ok(encoded) => encoded,
                // No package can ever take a record larger than its whole request budget.
                Err(_) if batch.is_empty() => {
                    drop(replay);
                    self.in_force_through(from, id, &[], false);
                    return self
                        .refused(
                            log,
                            from,
                            id,
                            "record is larger than the destination's request budget".into(),
                        )
                        .await;
                }
                Err(_) => {
                    filled = adapt::Filled::Bytes;
                    break;
                }
            };
            if !batch.is_empty() && used + comma + encoded.len() + hint > memory {
                filled = adapt::Filled::Bytes;
                break;
            }
            used += comma + encoded.len() + hint;
            old_hints += usize::from(hint > 0);
            last = encoded.len() + 1;
            if self.factory.in_force(&envelope.kind()) {
                in_batch.push(envelope.clone());
            }
            batch.push(kyubi_adapter_contract::adapter_sink::host_wire(&envelope));
            through = Some(id);
        }
        // A full batch with no room for one more record like the last is at the byte
        // ceiling: growing the count would only be cut again.
        if filled == adapt::Filled::Full
            && used + last > memory.min(self.policy.request_bytes.get())
        {
            filled = adapt::Filled::Bytes;
        }
        let Some(through) = through else {
            session.maintain().await?;
            return Ok(false);
        };
        kyubi_adapter_contract::adapter_sink::decode_chain(&batch).map_err(|_| Error::Protocol)?;
        drop(replay);
        let count = batch.len();
        self.pace(count).await;
        let memory = self.memory.clone();
        let held = memory.take(used).await.ok_or(Error::Protocol)?;
        self.windowed = std::num::NonZeroUsize::new(self.sizes.window())
            .is_some_and(|window| session.window(window));
        if let Some(in_force) = in_force {
            session.resume(in_force);
        }
        let started = tokio::time::Instant::now();
        let deadline = Duration::from_millis(self.policy.ack_timeout_ms.get());
        let answer = tokio::time::timeout(deadline, session.deliver(batch)).await;
        let elapsed = started.elapsed();
        drop(held);
        let ack = match answer {
            Ok(Err(Error::Refused { at, reason })) if from <= at && at <= through => {
                self.cut(count);
                // The package took the record in force; the set-aside record is not in force,
                // so what is in force through it is what the batch took before it.
                self.resume_pending = false;
                self.in_force_through(from, at, &in_batch, false);
                return self.refused(log, from, at, reason).await;
            }
            Err(_) | Ok(Err(Error::Timeout)) => {
                return Err(self.timed_out(log.log(), from, count).await);
            }
            Ok(Err(error)) => {
                self.cut(count);
                return Err(error);
            }
            Ok(Ok(ack)) => ack,
        };
        if ack != through {
            return Err(Error::Protocol);
        }
        self.resume_pending = false;
        self.in_force_through(from, ack, &in_batch, true);
        self.answered();
        self.slow = 0;
        if self.windowed {
            match session.applied_window() {
                Some(applied) => self.sizes.native_window(applied.get()),
                // Asked, but no answer about the window: it keeps its own number.
                None => self.windowed = false,
            }
        }
        self.sizes.confirmed(count, elapsed, filled);
        self.report_sizes();
        self.refusals.in_row = 0;
        // Counted before the position moves, keyed by it: never lost, never counted twice.
        if let Some(lost) = session.lost() {
            self.count_lost(log.log(), ack, &lost).await?;
        }
        // Confirmed, then saved: the position moves only once the save is on disk.
        self.save(log.log(), ack).await?;
        if let Some(observer) = &self.observer {
            observer.link(kyubi_adapter_contract::operations::LinkState::Up);
            observer.acknowledged(started.elapsed());
        }
        Ok(true)
    }
}
/// A bookmark save in flight: its position, the record in force kept with it, and the work.
type Saving = (
    SeqId,
    Option<kyubi_adapter_contract::adapter_sink::KeptInForce>,
    tokio::task::JoinHandle<Result<(), kyubi_core::AdapterError>>,
);
/// The position before `from`; `None` before the first.
fn previous(from: SeqId) -> Option<SeqId> {
    from.get()
        .checked_sub(1)
        .and_then(|position| SeqId::new(position).ok())
}
impl ProcessSink {
    /// A new session opened: its first batch is preceded by the record in force where it
    /// resumes (the run loop calls this on every open).
    pub fn reopened(&mut self) {
        self.resume_pending = true;
    }
    /// The newest record in force sealed before `from`: kept from the batches this destination
    /// confirmed, else kept with its checkpoint, else (nothing kept: a destination from before
    /// records in force were kept, or one a person moved) read from the log once and kept, so
    /// resuming never costs a read of the log again.
    async fn in_force_before(
        &mut self,
        log: &mut dyn LogReplay,
        from: SeqId,
    ) -> Result<Option<kyubi_core::Envelope>, Error> {
        let before = previous(from);
        if before.is_none() {
            self.in_force = Some((None, None));
            return Ok(None);
        }
        if let Some((at, record)) = &self.in_force
            && *at == before
        {
            return Ok(record.clone());
        }
        let (positions, name, id) = (
            self.positions.clone(),
            self.destination.clone(),
            log.log().clone(),
        );
        let kept = refusal::on_disk(move || positions.kept_in_force(&name, &id))
            .await?
            .map_err(|error| Error::Detail(error.to_string()))?;
        if let Some(kept) = kept
            && let Some(found) = kept.before(from)
        {
            let record = found
                .map(|(_, bytes)| kyubi_adapter_contract::adapter_sink::decode_in_force(bytes))
                .transpose()
                .map_err(|cause| {
                    Error::Detail(format!(
                        "the record in force kept with the bookmark does not read: {cause}"
                    ))
                })?;
            self.kept = Some(kept.record);
            self.in_force = Some((before, record.clone()));
            return Ok(record);
        }
        let mut newest = None;
        let mut replay = log.replay(SeqId::FIRST);
        while let Some(next) = replay.next().await {
            let envelope = next.map_err(|error| Error::Detail(error.to_string()))?;
            if envelope.id() >= from {
                break;
            }
            if self.factory.in_force(&envelope.kind()) {
                newest = Some(envelope);
            }
        }
        drop(replay);
        let kept = kyubi_adapter_contract::adapter_sink::KeptInForce {
            record: newest.as_ref().map(|r| {
                (
                    r.id(),
                    kyubi_adapter_contract::adapter_sink::in_force_wire(r),
                )
            }),
            prior: None,
        };
        let (positions, name, id, keep) = (
            self.positions.clone(),
            self.destination.clone(),
            log.log().clone(),
            kept.clone(),
        );
        refusal::on_disk(move || positions.keep_in_force(&name, &id, &keep))
            .await?
            .map_err(|error| Error::Detail(error.to_string()))?;
        self.kept = Some(kept.record);
        self.in_force = Some((before, newest.clone()));
        Ok(newest)
    }
    /// Read the bookmark once. Only a missing bookmark is a new destination, which starts
    /// where the settings say. Damaged, unreadable, another log's, or ahead of the log:
    /// stop with the cause and wait for a person. A head that cannot be read is retried.
    fn bind(
        &mut self,
        log: &dyn LogReplay,
    ) -> impl std::future::Future<Output = Result<(), Error>> + Send + '_ {
        let head = log
            .checked_head()
            .map_err(|error| Error::Detail(format!("log head could not be read: {error}")))
            .map(|head| head.map(|head| head.id()));
        self.bind_at(log.log().clone(), head)
    }
    async fn bind_at(
        &mut self,
        log: LogId,
        head: Result<Option<SeqId>, Error>,
    ) -> Result<(), Error> {
        use kyubi_adapter_contract::adapter_sink::{Bookmark, StartPoint};
        let head = head?;
        self.saved().await?;
        self.refusals
            .bind(&self.destination, &log, self.observer.as_deref())
            .await?;
        let (positions, name, id) = (
            self.positions.clone(),
            self.destination.clone(),
            log.clone(),
        );
        let bookmark = refusal::on_disk(move || positions.bookmark(&name, &id)).await?;
        if let Some(store) = self.losses.clone() {
            let (name, id) = (self.destination.clone(), log.clone());
            self.lost = refusal::on_disk(move || store.losses(&name, &id))
                .await?
                .map_err(|error| Error::Detail(error.to_string()))?;
            self.lost_said = false;
            if let Some(observer) = &self.observer {
                observer.lost(&self.lost);
            }
        }
        self.log = Some(log.clone());
        if self.refusals.stopped.is_some() {
            self.position = bookmark.ok().and_then(|b| match b {
                Bookmark::At(at) => at,
                Bookmark::New => None,
            });
            return Ok(());
        }
        let cause = match bookmark {
            Err(error) => Some(error.to_string()),
            Ok(Bookmark::At(at)) if at > head => Some(format!(
                "bookmark {} is ahead of the log, whose last record is {}",
                at.map_or(0, SeqId::get),
                head.map_or(0, SeqId::get)
            )),
            Ok(Bookmark::At(at)) => {
                self.position = at;
                None
            }
            Ok(Bookmark::New) => {
                self.position = match self.host.start {
                    StartPoint::Beginning => None,
                    StartPoint::Now => {
                        if let Some(head) = head {
                            self.save(&log, head).await?;
                        }
                        head
                    }
                };
                None
            }
        };
        if let Some(cause) = cause {
            return Err(self
                .refusals
                .stop_at(
                    &self.destination,
                    &log,
                    None,
                    format!("{cause}; choose where it continues with `kyubi kokonoe bookmark`"),
                )
                .await);
        }
        if let Some(observer) = &self.observer {
            observer.delivered(self.position);
        }
        Ok(())
    }
    /// Count what the confirmed records through `through` were written without: in the store
    /// first (which counts a position once), then the log and status. The cause is one plain
    /// line cut to the host's kept-output bytes, whatever the package said.
    async fn count_lost(
        &mut self,
        log: &LogId,
        through: SeqId,
        lost: &kyubi_adapter_contract::adapter_sink::Lost,
    ) -> Result<(), Error> {
        if self.lost.through.is_some_and(|counted| through <= counted) {
            return Ok(());
        }
        let cause = lost.cause(self.host.kept_output_bytes.get());
        if let Some(store) = self.losses.clone() {
            let (name, id, values, first) = (
                self.destination.clone(),
                log.clone(),
                lost.values,
                cause.clone(),
            );
            let counted =
                refusal::on_disk(move || store.count(&name, &id, through, values, &first))
                    .await?
                    .map_err(|error| Error::Detail(error.to_string()))?;
            if !counted {
                self.lost.through = Some(through);
                return Ok(());
            }
        }
        self.lost.values = self.lost.values.saturating_add(lost.values);
        self.lost.first_cause.get_or_insert(cause);
        self.lost.through = Some(through);
        if !self.lost_said {
            self.lost_said = true;
            kyubi_fs::say!(
                "{}: {} value(s) of confirmed records written as no value, first: {}; `kyubi status` keeps the count",
                self.destination,
                self.lost.values,
                self.lost.first_cause.as_deref().unwrap_or_default()
            );
        }
        if let Some(observer) = &self.observer {
            observer.lost(&self.lost);
        }
        Ok(())
    }
    /// A batch ran out of time: cut the sizes, down to the smallest batch. One record that
    /// still does not finish after the stated tries stops the destination; it was not
    /// refused, so it is not set aside.
    async fn timed_out(&mut self, log: &LogId, from: SeqId, count: usize) -> Error {
        let smallest = self.sizes.smallest();
        self.cut(count);
        if count > smallest {
            self.slow = 0;
            return Error::Timeout;
        }
        self.slow = self.slow.saturating_add(1);
        if self.slow >= self.host.slow_tries.get() {
            return self
                .refusals
                .stop_at(
                    &self.destination,
                    log,
                    Some(from),
                    format!(
                        "record {from} was not confirmed within {} ms in {} tries",
                        self.policy.ack_timeout_ms, self.slow
                    ),
                )
                .await;
        }
        Error::Timeout
    }
    /// Multiplicative decrease after a batch of `sent` records failed.
    fn cut(&mut self, sent: usize) {
        self.sizes.cut(sent);
        self.report_sizes();
    }
    fn report_sizes(&self) {
        if let Some(observer) = &self.observer {
            observer.sizes(&self.sizes.report(self.windowed));
        }
    }
    /// Current batch size, for status and tests.
    pub fn batch_size(&self) -> usize {
        self.sizes.batch()
    }
    /// Current sizes, measured latency and rate, as status shows them.
    pub fn sizes(&self) -> kyubi_adapter_contract::operations::DeliverySizes {
        self.sizes.report(self.windowed)
    }
    /// Records before `at` are confirmed. Set `at` aside and move past it, or stop.
    async fn refused(
        &mut self,
        log: &mut dyn LogReplay,
        from: SeqId,
        at: SeqId,
        reason: String,
    ) -> Result<bool, Error> {
        if at > from {
            // Records were accepted before this one, so the refusals are no longer in a row.
            let before = SeqId::new(at.get() - 1).map_err(|_| Error::Protocol)?;
            self.save(log.log(), before).await?;
            self.refusals.in_row = 0;
        }
        let envelope = log
            .replay(at)
            .next()
            .await
            .ok_or(Error::Protocol)?
            .map_err(|error| Error::Detail(error.to_string()))?;
        if envelope.id() != at {
            return Err(Error::Protocol);
        }
        self.refusals
            .set_aside(
                &self.destination,
                log.log(),
                envelope,
                &reason,
                self.observer.as_deref(),
            )
            .await?;
        self.save(log.log(), at).await?;
        Ok(true)
    }
    /// Save the bookmark on the blocking pool, after any earlier save has landed. A newer
    /// record in force through `through` is kept with the checkpoint first, so the checkpoint
    /// never moves past a record in force it does not keep.
    async fn save(&mut self, log: &LogId, through: SeqId) -> Result<(), Error> {
        self.saved().await?;
        let keep = self.to_keep(through);
        let (positions, name, id, kept) = (
            self.positions.clone(),
            self.destination.clone(),
            log.clone(),
            keep.clone(),
        );
        self.saving = Some((
            through,
            keep,
            tokio::task::spawn_blocking(move || {
                if let Some(kept) = &kept {
                    positions.keep_in_force(&name, &id, kept)?;
                }
                positions.save(&name, &id, through)
            }),
        ));
        self.saved().await
    }
    /// What to keep with a checkpoint at `through`: the record in force through it, when it
    /// is known there and is not the one kept already (with the one kept, in force through
    /// the checkpoint now, as its prior).
    fn to_keep(&self, through: SeqId) -> Option<kyubi_adapter_contract::adapter_sink::KeptInForce> {
        let (Some(at), record) = self.in_force.as_ref()? else {
            return None;
        };
        if *at < through || record.as_ref().is_some_and(|r| r.id() > through) {
            return None;
        }
        let record = record.as_ref().map(|r| {
            (
                r.id(),
                kyubi_adapter_contract::adapter_sink::in_force_wire(r),
            )
        });
        if self
            .kept
            .as_ref()
            .is_some_and(|kept| kept.as_ref().map(|k| k.0) == record.as_ref().map(|r| r.0))
        {
            return None;
        }
        Some(kyubi_adapter_contract::adapter_sink::KeptInForce {
            record,
            prior: self.kept.clone().zip(self.position),
        })
    }
    /// What is in force through `through` once a batch from `from` stopped there: the newest
    /// record in force the batch took (through `through` when `taken`, else before it: a
    /// record set aside is never in force), else the one in force before the batch when known.
    fn in_force_through(
        &mut self,
        from: SeqId,
        through: SeqId,
        in_batch: &[kyubi_core::Envelope],
        taken: bool,
    ) {
        let before = previous(from);
        let carried = self
            .in_force
            .take()
            .and_then(|(at, record)| (at == before).then_some(record));
        let taken = in_batch
            .iter()
            .rev()
            .find(|e| e.id() < through || (taken && e.id() == through))
            .cloned();
        if let Some(record) = taken.map(Some).or(carried) {
            self.in_force = Some((Some(through), record));
        }
    }
    /// Finish a save in flight, then move the position. Cancel-safe: an unfinished save
    /// stays in `saving` for the next call.
    async fn saved(&mut self) -> Result<(), Error> {
        let Some((through, _, handle)) = &mut self.saving else {
            return Ok(());
        };
        let through = *through;
        let result = handle.await;
        let kept = self.saving.take().and_then(|(_, kept, _)| kept);
        result
            .map_err(|error| Error::Detail(format!("bookmark save ended: {error}")))?
            .map_err(|error| Error::Detail(error.to_string()))?;
        if let Some(kept) = kept {
            self.kept = Some(kept.record);
        }
        self.position = Some(through);
        if let Some(observer) = &self.observer {
            observer.delivered(Some(through));
        }
        Ok(())
    }
    /// Stopped: deliver nothing until a person resumes it (see `resend`), or shutdown.
    async fn parked(
        &mut self,
        log: &LogId,
        shutdown: &mut kyubi_core::BoxFuture<'static, ()>,
    ) -> bool {
        if let Some(observer) = &self.observer {
            observer.link(kyubi_adapter_contract::operations::LinkState::Down);
        }
        loop {
            tokio::select! {
                _ = &mut *shutdown => return false,
                _ = tokio::time::sleep(Duration::from_millis(self.policy.retry_ms.get())) => {}
            }
            if self.refusals.resumed(&self.destination, log).await {
                // A person may have chosen a new bookmark; read it again.
                self.log = None;
                return true;
            }
        }
    }
}
#[async_trait]
impl Sink for ProcessSink {
    fn position(&self) -> Option<SeqId> {
        self.position
    }
    async fn run(
        &mut self,
        log: &mut dyn LogReplay,
        mut shutdown: kyubi_core::BoxFuture<'static, ()>,
    ) -> Result<(), SinkError> {
        self.log = None;
        if let Some(observer) = &self.observer {
            observer.link(kyubi_adapter_contract::operations::LinkState::Connecting);
        }
        loop {
            if self.log.is_none() {
                match self.bind(log).await {
                    Ok(()) | Err(Error::Stopped(_)) => {}
                    Err(error) => {
                        self.failed(&error);
                        let wait = self.next_wait(&error);
                        tokio::select! {_=&mut shutdown=>return Ok(()),_=crate::wait(tokio::time::sleep(wait))=>{}}
                        continue;
                    }
                }
            }
            if let Some(reason) = self.refusals.stopped.clone() {
                if let Some(observer) = &self.observer {
                    observer.state(
                        &kyubi_adapter_contract::operations::DestinationState::Stopped {
                            cause: reason.clone(),
                        },
                    );
                }
                self.failed(&Error::Stopped(reason));
                if !self.parked(log.log(), &mut shutdown).await {
                    return Ok(());
                }
            }
            let opened = tokio::select! { _=&mut shutdown=>return Ok(()), opened=self.factory.open(log.log())=>opened };
            let mut last = None;
            if let Err(error) = &opened {
                self.failed(error);
            }
            if let Err(error @ Error::Compatibility(_)) = opened {
                return Err(SinkError::Delivery(Box::new(error)));
            }
            if let Err(error) = opened.as_ref() {
                last = Some(error.to_string());
            }
            if let Ok(mut session) = opened {
                self.reopened();
                if let Some(observer) = &self.observer {
                    observer.versions(session.peer_versions());
                    observer.link(kyubi_adapter_contract::operations::LinkState::Up);
                }
                loop {
                    let (result, stopping) = {
                        // The confirmation deadline is enforced inside `turn`, where a timeout
                        // shrinks the batch; this outer bound only guards local reads and saves.
                        let turn = tokio::time::timeout(
                            Duration::from_millis(self.policy.ack_timeout_ms.get())
                                .saturating_mul(2),
                            self.turn(log, &mut *session),
                        );
                        tokio::pin!(turn);
                        tokio::select! {
                            // Complete the correlated exchange before sending Close on
                            // the same pipe. Its existing deadline still bounds the wait.
                            _=&mut shutdown => (turn.await, true),
                            result=&mut turn => (result, false),
                        }
                    };
                    if stopping && matches!(result, Ok(Err(Error::Stopped(_)))) {
                        let _ = session.close().await;
                        return Ok(());
                    }
                    if stopping {
                        result
                            .map_err(|_| SinkError::Delivery(Box::new(Error::Timeout)))?
                            .map_err(|error| SinkError::Delivery(Box::new(error)))?;
                        return self.finish(log, &mut *session).await;
                    }
                    match result {
                        Ok(Ok(true)) => {}
                        Ok(Ok(false)) => {
                            self.answered();
                            tokio::select! {_=&mut shutdown=>{return self.finish(log,&mut *session).await;},_=tokio::time::sleep(Duration::from_millis(self.policy.idle_ms.get()))=>{}}
                        }
                        Ok(Err(error @ Error::Stopped(_))) => {
                            self.failed(&error);
                            let _ = session.close().await;
                            break;
                        }
                        // The contract no longer matches the target: hold this output's batches
                        // in order (the bookmark does not move) and look again later. Not a
                        // failure of the destination: no restart, no set-aside.
                        Ok(Err(Error::Paused(cause))) => {
                            let next_try = self.contract.as_ref().map_or(
                                Duration::from_millis(self.policy.idle_ms.get()),
                                |(c, _)| c.describe_every(),
                            );
                            if let Some(observer) = &self.observer {
                                observer.failure(&cause);
                                observer.state(
                                    &kyubi_adapter_contract::operations::DestinationState::Waiting {
                                        cause: cause.clone(),
                                        next_try,
                                    },
                                );
                            }
                            kyubi_fs::say!("{}: paused: {cause}", self.destination);
                            tokio::select! {_=&mut shutdown=>{return self.finish(log,&mut *session).await;},_=crate::wait(tokio::time::sleep(next_try))=>{}}
                        }
                        Ok(Err(error)) => {
                            self.distrust();
                            self.failed(&error);
                            last = Some(error.to_string());
                            break;
                        }
                        Err(_) => {
                            self.failed(&Error::Timeout);
                            last = Some(Error::Timeout.to_string());
                            break;
                        }
                    }
                }
            }
            if self.refusals.stopped.is_some() {
                continue;
            }
            if let Some(observer) = &self.observer {
                observer.link(kyubi_adapter_contract::operations::LinkState::Down);
            }
            let wait = self.next_wait(&Error::Detail(
                last.unwrap_or_else(|| "destination session ended".into()),
            ));
            tokio::select! {_=&mut shutdown=>return Ok(()),_=crate::wait(tokio::time::sleep(wait))=>{}}
        }
    }
}

/// Common destination qualification scenarios; absent from production builds.
#[cfg(feature = "test-support")]
pub mod conformance;

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod context_contract_tests {
    #[test]
    fn declaring_context_requires_the_host_supported_version_but_legacy_remains_valid() {
        use kyubi_adapter_contract::{
            adapter::{AdapterManifest, PackageFile, ResourceKind},
            connection_setup::SetupAdapter,
        };
        let setup = SetupAdapter {
            device_identity: Vec::new(),
            id: "fixture".into(),
            label: "Fixture".into(),
            description: "Fixture".into(),
            fields: vec![],
            actions: vec![],
        };
        let mut manifest = AdapterManifest::native(
            setup,
            PackageFile {
                path: "fixture.exe".into(),
                sha256: "0".repeat(64),
                bytes: 1,
            },
            "1.0.0",
            kyubi_adapter_contract::adapter_sink::CONTRACT,
            ResourceKind::Sink,
        )
        .unwrap();
        let policy =
            toml::from_str(include_str!("../../../config/sink-process-defaults.toml")).unwrap();
        manifest.sink = Some(kyubi_adapter_contract::adapter_sink::Declaration {
            capabilities: [
                kyubi_adapter_contract::adapter_sink::Capability::Validate,
                kyubi_adapter_contract::adapter_sink::Capability::Deliver,
            ]
            .into_iter()
            .collect(),
            policy,
        });
        // Support as the host reads it, one capability at a time: the gates of that feature's
        // owners (the host checks every owner's gate the same way).
        let rules_owners: kyubi_core::KindOwners =
            std::sync::Arc::new(kyubi_rules_contract::owners());
        let context_owners: kyubi_core::KindOwners =
            std::sync::Arc::new(kyubi_context_contract::owners());
        let rules_support = |manifest: &AdapterManifest| {
            super::Gates::new(manifest, &rules_owners).map(|gates| gates.declared.contains("rules"))
        };
        let context_support = |manifest: &AdapterManifest| {
            super::Gates::new(manifest, &context_owners)
                .map(|gates| gates.declared.contains("context"))
        };
        assert!(!rules_support(&manifest).unwrap());
        manifest
            .sink
            .as_mut()
            .unwrap()
            .capabilities
            .insert(kyubi_adapter_contract::adapter_sink::Capability::Rules);
        assert!(rules_support(&manifest).is_err());
        manifest
            .compatibility
            .speaks
            .push(kyubi_adapter_contract::adapter_versions::VersionRule {
                label: kyubi_rules_contract::rules::LABEL.into(),
                accepted: vec![kyubi_rules_contract::rules::VERSION.into()],
                minimum: None,
                maximum: None,
            });
        assert!(rules_support(&manifest).unwrap());
        manifest.compatibility.speaks[0].accepted = vec!["unsupported".into()];
        assert!(rules_support(&manifest).is_err());
        manifest.compatibility.speaks.clear();
        assert!(!context_support(&manifest).unwrap());
        manifest
            .sink
            .as_mut()
            .unwrap()
            .capabilities
            .insert(kyubi_adapter_contract::adapter_sink::Capability::Context);
        assert!(context_support(&manifest).is_err());
        manifest
            .compatibility
            .speaks
            .push(kyubi_adapter_contract::adapter_versions::VersionRule {
                label: kyubi_context_contract::context_rows::LABEL.into(),
                accepted: vec![kyubi_context_contract::context_rows::VERSION.into()],
                minimum: None,
                maximum: None,
            });
        assert!(context_support(&manifest).unwrap());
        manifest.compatibility.speaks[0].accepted = vec!["unsupported".into()];
        assert!(context_support(&manifest).is_err());
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod gate_tests {
    use kyubi_adapter_contract::adapter::{AdapterManifest, PackageFile, ResourceKind};
    use kyubi_adapter_contract::adapter_sink::Capability;
    use kyubi_core::{EdgeId, Kind, KindOwners, LogId, LogKind, Undeclared};

    fn manifest(capabilities: &[Capability]) -> AdapterManifest {
        let setup = kyubi_adapter_contract::connection_setup::SetupAdapter {
            device_identity: Vec::new(),
            id: "fixture".into(),
            label: "Fixture".into(),
            description: "Fixture".into(),
            fields: vec![],
            actions: vec![],
        };
        let mut manifest = AdapterManifest::native(
            setup,
            PackageFile {
                path: "fixture.exe".into(),
                sha256: "0".repeat(64),
                bytes: 1,
            },
            "1.0.0",
            kyubi_adapter_contract::adapter_sink::CONTRACT,
            ResourceKind::Sink,
        )
        .unwrap();
        manifest.sink = Some(kyubi_adapter_contract::adapter_sink::Declaration {
            capabilities: [Capability::Validate, Capability::Deliver]
                .into_iter()
                .chain(capabilities.iter().copied())
                .collect(),
            policy: toml::from_str(include_str!("../../../config/sink-process-defaults.toml"))
                .unwrap(),
        });
        manifest
    }

    fn owners() -> KindOwners {
        std::sync::Arc::new(
            kyubi_context_contract::owners()
                .into_iter()
                .chain(kyubi_rules_contract::owners())
                .collect(),
        )
    }

    fn log(kind: LogKind) -> LogId {
        LogId {
            edge: EdgeId::new("e1").unwrap(),
            kind,
        }
    }

    #[test]
    fn gates_come_from_the_owners_the_host_is_passed() {
        let rules = Kind::of("RuleResult", 1).unwrap();
        let snapshot = Kind::of("ContextSnapshot", 1).unwrap();
        let reading = kyubi_core::Record::DataGap(kyubi_core::DataGap {
            channel: kyubi_core::SourceChannel {
                device: kyubi_core::DeviceId::new("d").unwrap(),
                adapter: "a".into(),
                address: kyubi_core::ChannelAddress::new("x").unwrap(),
                encoding: kyubi_core::PayloadEncoding::F64Be,
            }
            .id(),
            cause: kyubi_core::GapCause::Silence,
            last_seen: kyubi_core::TimestampMs::new(0),
            detected_at: kyubi_core::TimestampMs::new(1),
            lost: None,
        })
        .kind();

        // A legacy sink: rules refused (and their logs not opened), context withheld.
        let gates = super::Gates::new(&manifest(&[]), &owners()).unwrap();
        let refused = gates.undeclared(&rules).unwrap();
        assert_eq!(
            (refused.capability, refused.undeclared),
            ("rules", Undeclared::Refuse)
        );
        let withheld = gates.undeclared(&snapshot).unwrap();
        assert_eq!(
            (withheld.capability, withheld.undeclared),
            ("context", Undeclared::Withhold)
        );
        assert!(gates.undeclared(&reading).is_none());
        assert_eq!(gates.refused_log(&log(LogKind::Rules)), Some("rules"));
        assert_eq!(gates.refused_log(&log(LogKind::Definitions)), Some("rules"));
        assert_eq!(gates.refused_log(&log(LogKind::Raw)), None);
        assert!(!gates.revisioned);
        assert_eq!(
            super::undeclared_capability(refused.capability).to_string(),
            super::Error::Detail("Package does not declare rules capability".into()).to_string()
        );

        // A sink that declares context and speaks its version takes snapshots and is revisioned.
        let mut context = manifest(&[Capability::Context]);
        context
            .compatibility
            .speaks
            .push(kyubi_adapter_contract::adapter_versions::VersionRule {
                label: kyubi_context_contract::context_rows::LABEL.into(),
                accepted: vec![kyubi_context_contract::context_rows::VERSION.into()],
                minimum: None,
                maximum: None,
            });
        let gates = super::Gates::new(&context, &owners()).unwrap();
        assert!(gates.undeclared(&snapshot).is_none());
        assert!(gates.undeclared(&rules).is_some());
        assert!(gates.revisioned);

        // The host names no feature: without owners nothing is gated.
        let gates = super::Gates::new(&manifest(&[]), &KindOwners::default()).unwrap();
        assert!(gates.undeclared(&rules).is_none());
        assert_eq!(gates.refused_log(&log(LogKind::Rules)), None);
    }
}
