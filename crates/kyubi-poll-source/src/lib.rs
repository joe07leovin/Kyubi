//! Neutral consuming-source cursor and lifecycle; no SQL drivers or qualification harness.
use async_trait::async_trait;
use kyubi_core::{
    EdgeId, LogId, SeqId, adapter_sink::PositionStore, adapter_source::SourceFailure,
};
use std::{collections::BTreeMap, path::PathBuf};
/// Shared atomic position format and exclusive connection ownership.
/// A reply is only offered: commit happens only on a matching sealed-through receipt, never Read, Close or EOF.
pub struct Cursors {
    positions: kyubi_sink_process::FilePositions,
    log: LogId,
    binding: String,
    offered: BTreeMap<String, u64>,
    sealed: BTreeMap<String, u64>,
    pending: Option<String>,
    _lease: kyubi_fs::FileLease,
}
impl Cursors {
    /// Open one private connection state directory, not a WAL or a remote table.
    pub fn open(root: PathBuf, binding: String) -> Result<Self, SourceFailure> {
        if !root.is_absolute() {
            return Err(SourceFailure::Configuration);
        }
        kyubi_fs::create_dir_durable(&root).map_err(|_| SourceFailure::Unreachable)?;
        kyubi_fs::private_directory(&root).map_err(|_| SourceFailure::Unreachable)?;
        let lease = kyubi_fs::FileLease::acquire(&root.join("poll-source"))
            .map_err(|_| SourceFailure::Unreachable)?;
        Ok(Self {
            positions: kyubi_sink_process::FilePositions::new(root.join("positions")),
            log: LogId::raw(
                EdgeId::new("poll-source-position").map_err(|_| SourceFailure::Configuration)?,
            ),
            binding,
            offered: BTreeMap::new(),
            sealed: BTreeMap::new(),
            pending: None,
            _lease: lease,
        })
    }
    fn identity(&self, key: &str) -> String {
        format!("{}\0{key}", self.binding)
    }
    /// Read the durable prefix. Damaged position evidence replays from zero, never skips ahead.
    pub fn stored(&self, key: &str) -> Result<u64, SourceFailure> {
        Ok(self.sealed.get(key).copied().unwrap_or(0))
    }
    /// Include only observations actually admitted into the outgoing reply.
    pub fn offered(&mut self, key: String, through: u64) -> Result<(), SourceFailure> {
        if through == 0 || self.pending.is_some() {
            return Err(SourceFailure::Configuration);
        }
        self.offered
            .entry(key)
            .and_modify(|p| *p = (*p).max(through))
            .or_insert(through);
        Ok(())
    }
    /// Restore only the boundary supplied from verified WAL replay, not a local cache.
    pub fn resume(&mut self, token: Option<&str>) -> Result<(), SourceFailure> {
        self.sealed = token
            .map(serde_json::from_str)
            .transpose()
            .map_err(|_| SourceFailure::Configuration)?
            .unwrap_or_default();
        if self
            .sealed
            .iter()
            .any(|(key, value)| key.is_empty() || *value == 0)
        {
            return Err(SourceFailure::Configuration);
        }
        self.offered.clear();
        self.pending = None;
        Ok(())
    }
    fn candidate(&self, key: &str, through: u64) -> Result<String, SourceFailure> {
        let mut positions = self.sealed.clone();
        for (key, value) in &self.offered {
            positions.insert(key.clone(), *value);
        }
        positions
            .entry(key.into())
            .and_modify(|p| *p = (*p).max(through))
            .or_insert(through);
        serde_json::to_string(&positions).map_err(|_| SourceFailure::Configuration)
    }
    /// Freeze one complete offered boundary; no further Read is admitted until receipt.
    pub fn token(&mut self) -> Result<String, SourceFailure> {
        if self.pending.is_some() || self.offered.is_empty() {
            return Err(SourceFailure::Configuration);
        }
        let mut positions = self.sealed.clone();
        positions.extend(self.offered.clone());
        let token = serde_json::to_string(&positions).map_err(|_| SourceFailure::Configuration)?;
        self.pending = Some(token.clone());
        Ok(token)
    }
    /// Save only an exact host receipt. A failed save retains the outstanding batch.
    pub fn sealed_through(&mut self, token: &str) -> Result<(), SourceFailure> {
        if self.pending.as_deref() != Some(token) {
            return Err(SourceFailure::Configuration);
        }
        for (key, through) in &self.offered {
            self.positions
                .save(
                    &self.identity(key),
                    &self.log,
                    SeqId::new(*through).map_err(|_| SourceFailure::Configuration)?,
                )
                .map_err(|_| SourceFailure::Unreachable)?;
        }
        self.sealed.extend(std::mem::take(&mut self.offered));
        self.pending = None;
        Ok(())
    }
}

use kyubi_core::{
    adapter::*,
    adapter_source::*,
    adapter_versions::*,
    connection_setup::*,
    credentials::{CredentialDeclaration, CredentialPurpose, CredentialValues},
    operations::LinkState,
};
use kyubi_source_process::server::{Backend, ReplyBudget, RequestContext};
use std::collections::VecDeque;
/// Decode a reviewed package document with its explicit compiled default.
pub fn document<T: serde::de::DeserializeOwned>(key: &str, default: &str) -> Result<T, String> {
    kyubi_source_process::data::toml(key, default)
}
/// Source-owned inventory documents; no protocol registration list.
pub struct SourceDocuments {
    /// Typed connection form.
    pub setup: std::borrow::Cow<'static, str>,
    /// Actual peer declarations.
    pub versions: std::borrow::Cow<'static, str>,
    /// Reference rating conditions.
    pub rating: std::borrow::Cow<'static, str>,
    /// Source-owned address namespace.
    pub namespace: std::borrow::Cow<'static, str>,
    /// Existing source wire version, selected explicitly for credentials.
    pub contract: u32,
    /// Package-owned maximum opaque position bytes.
    pub position_bytes: fn() -> Result<std::num::NonZeroUsize, String>,
}
impl SourceDocuments {
    /// Parse the typed source form.
    pub fn declaration(&self) -> Result<SetupAdapter, String> {
        let mut data: toml::Value =
            document("setup.toml", &self.setup).map_err(|_| "Invalid source declaration")?;
        data.as_table_mut()
            .ok_or("Invalid source declaration")?
            .remove("credential_purposes");
        data.try_into()
            .map_err(|_| "Invalid source declaration".into())
    }
    /// Parse version admission data.
    pub fn compatibility(&self) -> Result<Compatibility, String> {
        document("versions.toml", &self.versions).map_err(|_| "Invalid source versions".into())
    }
    /// Advertise only implemented polling, discovery and validation.
    pub fn capabilities(&self) -> Vec<ReadCapability> {
        vec![
            ReadCapability::Read,
            ReadCapability::SealedThrough,
            ReadCapability::Browse,
            ReadCapability::Setup,
        ]
    }
    /// Derive transient credentials from declared reference fields.
    pub fn credentials(&self) -> Result<Vec<CredentialDeclaration>, String> {
        let data: toml::Value =
            document("setup.toml", &self.setup).map_err(|_| "Invalid source declaration")?;
        let purposes: BTreeMap<String, CredentialPurpose> = data
            .get("credential_purposes")
            .cloned()
            .map(toml::Value::try_into)
            .transpose()
            .map_err(|_| "Invalid credential purposes")?
            .unwrap_or_default();
        let fields = self.declaration()?.fields;
        if purposes.keys().any(|key| {
            !fields
                .iter()
                .any(|f| &f.id == key && matches!(f.kind, SetupValueKind::Reference))
        }) {
            return Err("Credential purpose has no reference field".into());
        }
        fields
            .into_iter()
            .filter(|f| matches!(f.kind, SetupValueKind::Reference))
            .map(|f| {
                Ok(CredentialDeclaration {
                    purpose: purposes
                        .get(&f.id)
                        .cloned()
                        .ok_or("Reference field needs a credential purpose")?,
                    field: f.id,
                    value_max_bytes: f.max_bytes,
                })
            })
            .collect()
    }

    /// Build the installed source inventory using the existing native contract.
    pub fn manifest(
        &self,
        path: String,
        sha256: String,
        bytes: u64,
    ) -> Result<AdapterManifest, String> {
        let mut m = AdapterManifest::native(
            self.declaration()?,
            PackageFile {
                path,
                sha256,
                bytes,
            },
            env!("CARGO_PKG_VERSION"),
            if self.contract == CREDENTIAL_SOURCE_VERSION {
                "source-v4"
            } else {
                "source-v3"
            },
            ResourceKind::Signals,
        )?;
        if self.contract == CREDENTIAL_SOURCE_VERSION {
            m.format_version = kyubi_core::adapter::CREDENTIAL_PACKAGE_VERSION;
        }
        m.compatibility = self.compatibility()?;
        m.protocols = vec![self.namespace.to_string()];
        m.capabilities = self.capabilities();
        m.position_bytes = Some((self.position_bytes)()?);
        m.credentials = self.credentials()?;
        m.performance =
            Some(document("rating.toml", &self.rating).map_err(|_| "Invalid source rating")?);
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
    /// Canonical JSON row channel supplied by the package, not the engine.
    pub fn channel(&self, address: &str) -> WireChannel {
        WireChannel {
            settings: BTreeMap::new(),
            protocol: WireProtocol {
                namespace: self.namespace.to_string(),
            },
            address: address.into(),
            encoding: "json".into(),
        }
    }
}
/// One pending observation and the source cursor it may advance only after sealing.
pub struct Observation {
    /// Immutable remote resource identity; never a secret.
    pub resource: String,
    /// Positive source key or physical CSV record start line.
    pub position: u64,
    /// Stable row bytes and original source clock.
    pub sample: WireSample,
}
/// Read-only connection port implemented by each source package.
#[async_trait]
pub trait PollSource: Send + Sized + 'static {
    /// Immutable package metadata.
    fn documents() -> &'static SourceDocuments;
    /// Typed field, identifier and resource validation without device I/O.
    fn validate(settings: &SetupDraft) -> Result<(), SourceFailure>;
    /// Declared source channels.
    fn channels(settings: &SetupDraft) -> Result<Vec<WireChannel>, SourceFailure>;
    /// Connect without modifying the remote source.
    async fn connect(
        settings: &SetupDraft,
        secrets: &CredentialValues,
    ) -> Result<(Self, Vec<PeerVersion>), SourceFailure>;
    /// Read an ordered bounded prefix; do not advance durable state or remote offsets.
    async fn poll(
        &mut self,
        cursors: &Cursors,
        selected: &[WireChannel],
        limit: usize,
    ) -> Result<Vec<Observation>, SourceFailure>;
}
/// Shared polled-source lifecycle and the sealed-through cursor handoff.
pub struct Polling<S> {
    reader: Option<S>,
    settings: Option<SetupDraft>,
    selected: Vec<WireChannel>,
    pending: VecDeque<Observation>,
    cursors: Option<Cursors>,
    secrets: CredentialValues,
    peers: Vec<PeerVersion>,
    stopped: bool,
}
impl<S> Default for Polling<S> {
    fn default() -> Self {
        Self {
            reader: None,
            settings: None,
            selected: vec![],
            pending: VecDeque::new(),
            cursors: None,
            secrets: CredentialValues::new(),
            peers: vec![],
            stopped: false,
        }
    }
}
impl<S: PollSource> Polling<S> {
    async fn dispatch(
        &mut self,
        op: SourceOperation,
        c: RequestContext,
    ) -> Result<SourceResult, SourceFailure> {
        let docs = S::documents();
        match op {
            SourceOperation::Describe {} => Ok(SourceResult::Described {
                id: docs
                    .declaration()
                    .map_err(|_| SourceFailure::Configuration)?
                    .id,
                version: env!("CARGO_PKG_VERSION").into(),
                capabilities: docs.capabilities(),
                protocols: vec![WireProtocol {
                    namespace: docs.namespace.to_string(),
                }],
                credentials: docs
                    .credentials()
                    .map_err(|_| SourceFailure::Configuration)?,
            }),
            SourceOperation::Validate { settings } => {
                S::validate(&settings)?;
                Ok(SourceResult::Validated {
                    report: SetupReport {
                        summary: "Read-only polling settings accepted; not activated".into(),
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
            } => {
                self.reader = None;
                self.cursors = None;
                self.pending.clear();
                self.stopped = false;
                S::validate(&settings)?;
                let declared = S::channels(&settings)?;
                if channels.iter().any(|ch| !declared.contains(ch))
                    || channels
                        .iter()
                        .enumerate()
                        .any(|(i, ch)| channels[..i].contains(ch))
                {
                    return Err(SourceFailure::Configuration);
                }
                let (reader, mut peers) = S::connect(&settings, &self.secrets).await?;
                peers.retain(|peer| peer.label != POSITION_LABEL);
                peers.push(PeerVersion {
                    label: POSITION_LABEL.into(),
                    version: Some(POSITION_VERSION.into()),
                });
                docs.compatibility()
                    .map_err(|_| SourceFailure::Configuration)?
                    .check_peer(&peers)
                    .map_err(|_| SourceFailure::Configuration)?;
                if purpose == SourcePurpose::Collect {
                    let root = std::env::var_os(DATA_DIRECTORY_ENV)
                        .map(PathBuf::from)
                        .ok_or(SourceFailure::Configuration)?;
                    let binding = serde_json::to_string(&(connection, &settings))
                        .map_err(|_| SourceFailure::Configuration)?;
                    let maximum = (docs.position_bytes)()
                        .map_err(|_| SourceFailure::Configuration)?
                        .get();
                    if let Some(token) = resume.as_deref() {
                        kyubi_core::source_position::validate_token(token, maximum)
                            .map_err(|_| SourceFailure::Configuration)?;
                    }
                    let mut cursors = Cursors::open(root, binding)?;
                    cursors.resume(resume.as_deref())?;
                    self.cursors = Some(cursors);
                }
                self.reader = Some(reader);
                self.settings = Some(settings);
                self.selected = channels;
                self.peers = peers;
                Ok(SourceResult::Opened {
                    link: LinkState::Up,
                })
            }
            SourceOperation::Browse { cursor, limit } => {
                if limit == 0 {
                    return Err(SourceFailure::Configuration);
                }
                let channels =
                    S::channels(self.settings.as_ref().ok_or(SourceFailure::Disconnected)?)?;
                let start = cursor
                    .map(|s| s.parse::<usize>())
                    .transpose()
                    .map_err(|_| SourceFailure::Configuration)?
                    .unwrap_or(0);
                if start > channels.len() {
                    return Err(SourceFailure::Configuration);
                }
                let mut budget = ReplyBudget::new(
                    c,
                    SourceResult::Browsed {
                        channels: vec![],
                        names: vec![],
                        issues: vec![],
                        next: Some(channels.len().to_string()),
                        complete: false,
                    },
                )?;
                let mut page = vec![];
                for ch in channels.iter().skip(start).take(limit) {
                    if !budget.admit(ch) {
                        if page.is_empty() {
                            return Err(SourceFailure::Budget);
                        }
                        break;
                    }
                    page.push(ch.clone());
                }
                let end = start + page.len();
                Ok(SourceResult::Browsed {
                    channels: page,
                    names: vec![],
                    issues: vec![],
                    next: (end < channels.len()).then(|| end.to_string()),
                    complete: true,
                })
            }
            SourceOperation::Read { limit } => {
                if limit == 0 {
                    return Err(SourceFailure::Configuration);
                }
                let cursors = self.cursors.as_mut().ok_or(SourceFailure::Unsupported)?;
                if cursors.pending.is_some() {
                    return Err(SourceFailure::Configuration);
                }
                let maximum = (docs.position_bytes)()
                    .map_err(|_| SourceFailure::Configuration)?
                    .get();
                if self.pending.is_empty() && !self.stopped && !self.selected.is_empty() {
                    self.pending = self
                        .reader
                        .as_mut()
                        .ok_or(SourceFailure::Disconnected)?
                        .poll(cursors, &self.selected, limit)
                        .await?
                        .into();
                }
                let mut budget = ReplyBudget::new(
                    c,
                    SourceResult::Positioned {
                        batch: Box::new(SourceResult::Read { samples: vec![] }),
                        token: "\\".repeat(maximum),
                    },
                )?;
                let mut samples = vec![];
                while let Some(next) = self.pending.front() {
                    if samples.len() == limit {
                        break;
                    }
                    let token = cursors.candidate(&next.resource, next.position)?;
                    if kyubi_core::source_position::validate_token(&token, maximum).is_err()
                        || !budget.admit(&next.sample)
                    {
                        if samples.is_empty() {
                            return Err(SourceFailure::Budget);
                        }
                        break;
                    }
                    if let Some(next) = self.pending.pop_front() {
                        cursors.offered(next.resource, next.position)?;
                        samples.push(next.sample);
                    }
                }
                let batch = SourceResult::Read { samples };
                if cursors.offered.is_empty() {
                    Ok(batch)
                } else {
                    Ok(SourceResult::Positioned {
                        batch: Box::new(batch),
                        token: cursors.token()?,
                    })
                }
            }
            SourceOperation::SealedThrough { token } => {
                self.cursors
                    .as_mut()
                    .ok_or(SourceFailure::Configuration)?
                    .sealed_through(&token)?;
                Ok(SourceResult::SealedThrough {})
            }
            SourceOperation::StopIntake {} => {
                self.stopped = true;
                Ok(SourceResult::IntakeStopped {})
            }
            SourceOperation::Close {} => {
                self.reader = None;
                self.cursors = None;
                self.pending.clear();
                self.secrets.clear();
                Ok(SourceResult::Closed {})
            }
            _ => Err(SourceFailure::Unsupported),
        }
    }
}
#[async_trait]
impl<S: PollSource> Backend for Polling<S> {
    fn wire_version(&self) -> u32 {
        S::documents().contract
    }
    fn peer_versions(&self) -> Vec<PeerVersion> {
        self.peers.clone()
    }
    fn open_credentials(&mut self, values: CredentialValues) -> Result<(), SourceFailure> {
        let allowed = S::documents()
            .credentials()
            .map_err(|_| SourceFailure::Configuration)?;
        if values
            .keys()
            .any(|key| !allowed.iter().any(|f| &f.field == key))
        {
            return Err(SourceFailure::Configuration);
        }
        self.secrets = values;
        Ok(())
    }
    async fn handle(&mut self, op: SourceOperation, c: RequestContext) -> SourceResult {
        self.dispatch(op, c)
            .await
            .unwrap_or_else(|reason| SourceResult::Failed { reason })
    }
    async fn shutdown(&mut self) -> Result<(), SourceFailure> {
        self.reader = None;
        self.cursors = None;
        self.pending.clear();
        self.secrets.clear();
        Ok(())
    }
}

/// Convert a declared clock without overflow, local-time guesses, or submillisecond truncation.
pub fn parse_time(text: &str, format: &str) -> Result<i64, SourceFailure> {
    let timestamp = match format {
        "unix_ms" => return text.parse().map_err(|_| SourceFailure::Configuration),
        "unix_s" => {
            return text
                .parse::<i64>()
                .map_err(|_| SourceFailure::Configuration)?
                .checked_mul(1000)
                .ok_or(SourceFailure::Configuration);
        }
        "rfc3339" => {
            chrono::DateTime::parse_from_rfc3339(text).map(|t| t.with_timezone(&chrono::Utc))
        }
        format => chrono::DateTime::parse_from_str(text, format)
            .map(|t| t.with_timezone(&chrono::Utc))
            .or_else(|_| chrono::NaiveDateTime::parse_from_str(text, format).map(|t| t.and_utc())),
    }
    .map_err(|_| SourceFailure::Configuration)?;
    if timestamp.timestamp_subsec_nanos() % 1_000_000 != 0 {
        return Err(SourceFailure::Configuration);
    }
    Ok(timestamp.timestamp_millis())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    #[test]
    fn credential_roles_are_declared_even_for_unrelated_field_names() {
        let docs = SourceDocuments {
            setup: std::borrow::Cow::Borrowed(
                r#"credential_purposes={account_ref="username",secret_ref="password"}
id="fixture"
label="Fixture"
description="Fixture"
actions=[]
[[fields]]
id="account_ref"
label="Account"
help="Reference"
required=true
max_bytes=64
default="env:ACCOUNT"
[fields.kind]
type="reference"
[[fields]]
id="secret_ref"
label="Password"
help="Reference"
required=true
max_bytes=64
default="env:SECRET"
[fields.kind]
type="reference"
"#,
            ),
            versions: std::borrow::Cow::Borrowed(""),
            rating: std::borrow::Cow::Borrowed(""),
            namespace: std::borrow::Cow::Borrowed("fixture"),
            contract: CREDENTIAL_SOURCE_VERSION,
            position_bytes: || Ok(64.try_into().unwrap()),
        };
        let credentials = docs.credentials().unwrap();
        assert_eq!(credentials[0].field, "account_ref");
        assert_eq!(credentials[0].purpose, CredentialPurpose::Username);
        assert_eq!(credentials[1].purpose, CredentialPurpose::Password);
    }
    #[test]
    fn only_exact_sealed_receipt_advances_and_resume_uses_wal_not_cache() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("private");
        let mut c = Cursors::open(root.clone(), "connection".into()).unwrap();
        assert_eq!(c.stored("table").unwrap(), 0);
        c.offered("table".into(), 1).unwrap();
        drop(c);
        let mut c = Cursors::open(root.clone(), "connection".into()).unwrap();
        assert_eq!(c.stored("table").unwrap(), 0);
        c.offered("table".into(), 1).unwrap();
        let token = c.token().unwrap();
        assert!(c.sealed_through("wrong").is_err());
        assert_eq!(c.stored("table").unwrap(), 0);
        c.sealed_through(&token).unwrap();
        assert!(c.sealed_through(&token).is_err());
        c.offered("table".into(), 2).unwrap();
        drop(c);
        let mut c = Cursors::open(root.clone(), "connection".into()).unwrap();
        assert_eq!(c.stored("table").unwrap(), 0);
        c.resume(Some(&token)).unwrap();
        assert_eq!(c.stored("table").unwrap(), 1);
        assert_eq!(c.stored("other-table").unwrap(), 0);
        drop(c);
        let c = Cursors::open(root, "other-connection".into()).unwrap();
        assert_eq!(c.stored("table").unwrap(), 0);
    }
    #[test]
    fn cumulative_multi_resource_token_and_no_checkpoint_before_receipt() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("private");
        let mut c = Cursors::open(root.clone(), "owner".into()).unwrap();
        c.offered("a".into(), 1).unwrap();
        c.offered("b".into(), 2).unwrap();
        let token = c.token().unwrap();
        assert!(!root.join("positions").exists());
        assert!(c.offered("a".into(), 3).is_err());
        assert!(c.sealed_through("wrong").is_err());
        assert!(!root.join("positions").exists());
        c.sealed_through(&token).unwrap();
        c.offered("a".into(), 3).unwrap();
        let unsealed = c.token().unwrap();
        assert_ne!(unsealed, token);
        drop(c);
        let mut c = Cursors::open(root, "owner".into()).unwrap();
        c.resume(Some(&token)).unwrap();
        assert_eq!(c.stored("a").unwrap(), 1);
        assert_eq!(c.stored("b").unwrap(), 2);
    }
    #[test]
    fn competing_collectors_cannot_own_the_same_checkpoint() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("private");
        let first = Cursors::open(root.clone(), "same".into()).unwrap();
        assert!(Cursors::open(root.clone(), "same".into()).is_err());
        drop(first);
        assert!(Cursors::open(root, "same".into()).is_ok());
    }
}
