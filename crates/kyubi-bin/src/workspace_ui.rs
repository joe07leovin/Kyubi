//! Workspace I/O adapter: retained draft and one cancellable discovery worker.
use super::*;
use kyubi_core::mapping_revision::ExportMetadata;
use kyubi_core::mapping_workspace::{WorkspaceConnection, WorkspaceLoad};
use kyubi_core::ports::{ConnectionPreviewDraft, ConnectionReview, WorkspaceIo};
use kyubi_core::{ChannelAddress, DeviceId, Protocol};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

const DRAFT: &str = "workspace-draft.json";
const CONNECTION_PROPOSALS: &str = "connection-proposals";
#[path = "setup_security.rs"]
mod setup_security;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Saved {
    version: u32,
    mapping: String,
    stored_mapping: String,
    collection: Collection,
    original_collection: Collection,
    collection_base: String,
    observed: Vec<(String, String)>,
}

struct Discovery {
    draft: MappingWorkspace,
    collection: Collection,
    notice: String,
}

/// Production composition; no adapter types cross into the terminal crate.
struct Backend {
    editing_settings: Option<EditingSettings>,
    policy: kyubi_core::configuration::ConfigurationPolicy,
    setup_declarations: Result<kyubi_config::setup::DeclarationRegistry, String>,
    initial_setup: Option<kyubi_core::connection_setup::SetupDraft>,
    config: PathBuf,
    storage: kyubi_core::ports::WorkspaceStoragePaths,
    storage_worker: Option<Receiver<Result<String, String>>>,
    settings_worker: Option<Receiver<Result<kyubi_core::configuration::SettingsView, String>>>,
    connection_worker: Option<Receiver<Result<String, String>>>,
    setup_action_worker:
        Option<Receiver<Result<kyubi_core::connection_setup::SetupReport, String>>>,
    observed_certificate: Arc<std::sync::Mutex<Option<setup_security::ObservedCertificate>>>,
    business_preview_worker: Option<Receiver<Result<crate::business_preview::Preview, String>>>,
    business_delivery_worker: Option<Receiver<Result<String, String>>>,
    business_delivery: Option<crate::business_preview::DeliveryPlan>,
    pending_connection: Option<ConnectionPreviewDraft>,
    verified_connection: Option<ConnectionPreviewDraft>,
    saved_connection: Option<(ConnectionPreviewDraft, PathBuf)>,
    by: Option<String>,
    diagnostics: tracing::Dispatch,
    connections: Vec<WorkspaceConnection>,
    collection: Collection,
    path: PathBuf,
    fingerprint: Option<String>,
    blocked: bool,
    worker: Option<Receiver<Result<Discovery, String>>>,
    cancel: CancellationToken,
    running: Arc<AtomicBool>,
    _lock: Option<crate::mapping_export::DestinationLock>,
}

/// Build the same application-port owner for another presentation adapter.
pub(crate) fn application(
    config: &Path,
    by: Option<String>,
) -> anyhow::Result<(Box<dyn WorkspaceIo>, bool)> {
    match Backend::new(config, by) {
        Ok(backend) => Ok((Box::new(backend), true)),
        Err(error) => Ok((
            Box::new(ReadOnly(
                Backend::construct(config, None, false)?,
                format!("{error:#}"),
            )),
            false,
        )),
    }
}

// A separate port wrapper cannot save, probe, approve or activate. It never owns
// the draft lease, so the existing editor remains the sole mutation owner.
struct ReadOnly(Backend, String);
impl WorkspaceIo for ReadOnly {
    fn connections(&self) -> Vec<WorkspaceConnection> {
        self.0.connections()
    }
    fn setup_adapters(&self) -> Result<Vec<kyubi_core::connection_setup::SetupAdapter>, String> {
        self.0.setup_adapters()
    }
    fn reference(
        &self,
        kind: kyubi_core::ports::WorkspaceReferenceKind,
    ) -> Result<kyubi_core::ports::WorkspaceReference, String> {
        self.0.reference(kind)
    }
    fn resume(&mut self) -> Result<Option<WorkspaceLoad>, String> {
        self.0.resume().map(|load| {
            load.map(|mut load| {
                load.notice = format!("{} Read-only edit ownership: {}", load.notice, self.1);
                load
            })
        })
    }
    fn browse(
        &mut self,
        _device: &DeviceId,
        _draft: Option<MappingWorkspace>,
    ) -> Result<(), String> {
        Err("Workspace is read-only while another editor owns the draft".into())
    }
    fn poll(&mut self) -> Option<Result<WorkspaceLoad, String>> {
        None
    }
    fn cancel(&mut self) {}
    fn save(&mut self, _draft: &MappingWorkspace) -> Result<(), String> {
        Err("Read-only workspace cannot save".into())
    }
    fn preview(&self, _draft: &MappingWorkspace) -> Result<String, String> {
        Err("Read-only workspace cannot prepare activation".into())
    }
    fn apply(&mut self, _draft: &MappingWorkspace) -> Result<WorkspaceLoad, String> {
        Err("Read-only workspace cannot apply".into())
    }
}

/// Open configured connections directly, resuming a retained draft if present.
pub(crate) fn open(config: &Path, by: Option<String>) -> anyhow::Result<()> {
    open_with_setup(config, by, None)
}
/// A candidate only preloads the common form; it does not connect or activate anything.
pub(crate) fn open_with_setup(
    config: &Path,
    by: Option<String>,
    candidate: Option<&Path>,
) -> anyhow::Result<()> {
    let appearance = kyubi_config::appearance::FileEdit::open(
        config.with_file_name("tui.toml"),
        crate::settings::effective(config)?
            .runtime
            .runtime_input_max_bytes,
    )
    .map_err(anyhow::Error::msg)?;
    let settings =
        kyubi_tui::theme::Settings::parse(&appearance.document).map_err(anyhow::Error::msg)?;
    let mut backend = Backend::new(config, by)?;
    if let Some(file) = candidate {
        backend.initial_setup = Some(crate::adapter_settings::load_registered(
            file,
            backend
                .setup_declarations
                .as_ref()
                .map_err(|error| anyhow!("{error}"))?,
            backend.policy.runtime.runtime_input_max_bytes,
        )?);
    }
    let policy = backend.policy;
    let settings = settings
        .with_policy(policy.ui)
        .with_inspection(policy.inspection);
    let diagnostics = backend.diagnostics.clone();
    tracing::dispatcher::with_default(&diagnostics, || {
        kyubi_tui::run::run_application(
            Box::new(backend),
            Box::new(
                crate::inspect::Backend::with_capacity(
                    config,
                    policy.runtime.inspect_index_capacity,
                    false,
                )
                .with_policy(policy.inspection),
            ),
            Box::new(
                crate::inspect::Backend::with_capacity(
                    config,
                    policy.runtime.inspect_index_capacity,
                    true,
                )
                .with_policy(policy.inspection),
            ),
            Box::new(crate::operations::Backend {
                state: crate::state::dir(config),
                max_bytes: policy.runtime.operations_max_bytes.get(),
            }),
            kyubi_tui::theme::Theme::new(
                !crate::style::enabled(crate::style::Stream::Out)
                    || std::env::var_os("NO_COLOR").is_some(),
                kyubi_tui::theme::utf8_locale(),
            ),
            settings,
        )
    })
    .map_err(anyhow::Error::from)
}

impl Backend {
    fn saved_proposal(&self, draft: &ConnectionPreviewDraft) -> Result<&Path, String> {
        self.saved_connection
            .as_ref()
            .filter(|(saved, _)| saved == draft)
            .map(|(_, path)| path.as_path())
            .ok_or_else(|| "Save these exact connection settings before review".into())
    }

    fn new(config: &Path, by: Option<String>) -> anyhow::Result<Self> {
        Self::construct(config, by, true)
    }
    fn construct(config: &Path, by: Option<String>, editable: bool) -> anyhow::Result<Self> {
        let channels = load_for_edit(config)?;
        let policy = crate::settings::load(config)?.policy;
        let store = crate::state::store(config);
        let folder = crate::state::dir(config);
        if editable {
            std::fs::create_dir_all(&folder)?;
        }
        let path = folder.join(DRAFT);
        let lock = if editable {
            Some(crate::mapping_export::lock_destination(&path)?)
        } else {
            None
        };
        let fingerprint = file_digest(&path)?;
        let diagnostics = if editable {
            let log = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(folder.join("workspace.log"))?;
            tracing::Dispatch::new(
                tracing_subscriber::fmt()
                    .with_ansi(false)
                    .with_writer(std::sync::Mutex::new(log))
                    .finish(),
            )
        } else {
            tracing::dispatcher::get_default(Clone::clone)
        };
        // Invalid metadata/budgets disable setup visibly, not the settings editor
        // needed to repair a reduced admission budget.
        let setup_declarations =
            crate::adapter_settings::registered(policy.runtime.runtime_input_max_bytes)
                .map_err(|error| error.to_string());
        Ok(Self {
            setup_declarations,
            initial_setup: None,
            editing_settings: None,
            policy,
            config: config.to_owned(),
            storage: kyubi_core::ports::WorkspaceStoragePaths {
                config: config.to_owned(),
                state: folder,
                wal: channels.log_dir(),
            },
            storage_worker: None,
            settings_worker: None,
            connection_worker: None,
            setup_action_worker: None,
            observed_certificate: Default::default(),
            business_preview_worker: None,
            business_delivery_worker: None,
            business_delivery: None,
            pending_connection: None,
            verified_connection: None,
            saved_connection: None,
            diagnostics,
            by,
            connections: channels
                .opcua
                .devices
                .iter()
                .map(|d| WorkspaceConnection {
                    id: d.id.clone(),
                    description: "OPC UA; configured, not live".into(),
                })
                .collect(),
            collection: capture(config, &store)?,
            path,
            fingerprint,
            blocked: false,
            worker: None,
            cancel: CancellationToken::new(),
            running: Arc::new(AtomicBool::new(false)),
            _lock: lock,
        })
    }

    fn doc_for(&self, draft: &MappingWorkspace, original: bool) -> anyhow::Result<Collection> {
        let enabled: BTreeSet<_> = if original {
            draft.original_collection()
        } else {
            draft.collection()
        }
        .iter()
        .map(SignalKey::of)
        .collect();
        let mut doc = self.collection.clone();
        for device in &mut doc.devices {
            for channel in &mut device.channels {
                channel.enabled = enabled.contains(&SignalKey {
                    device: DeviceId::new(device.id.clone())?,
                    address: ChannelAddress::new(
                        channel
                            .node
                            .parse::<kyubi_connectors::opcua::NodeAddress>()?
                            .to_string(),
                    )?,
                });
            }
        }
        Ok(doc)
    }

    fn candidate(
        &self,
        draft: &MappingWorkspace,
    ) -> anyhow::Result<(
        Vec<u8>,
        kyubi_core::mapping_review::SerializedReview,
        kyubi_core::mapping_workspace::WorkspaceRevision,
    )> {
        let bytes = serde_json::to_vec_pretty(&self.doc_for(draft, false)?)?;
        let active = validate_collection(&self.config, &bytes)?;
        let revision = draft.prepare(
            &active.standards,
            &active
                .enterprise
                .clone()
                .unwrap_or(Isa95Segment::new("none")?),
        )?;
        let actual: BTreeSet<_> = sources(&active).iter().map(SignalKey::of).collect();
        if actual != draft.collection().iter().map(SignalKey::of).collect() {
            return Err(anyhow!(
                "collection catalog no longer matches the draft; refresh discovery"
            ));
        }
        let serialized =
            crate::mapping_review::serialize(draft.review(), Some(&draft.base().mapping))
                .map_err(anyhow::Error::msg)?;
        let store = crate::state::store(&self.config);
        mapping_commit::verify_active(&store)?;
        mapping_commit::check_base(
            &store,
            &draft.base().mapping.base_digest,
            &serialized.mapping,
        )?;
        if collection_head(&self.config, &store)? != draft.base().collection_digest {
            return Err(anyhow!(
                "collection or connection configuration changed; reopen from a new workspace after retaining this draft"
            ));
        }
        Ok((bytes, serialized, revision))
    }

    fn resume_inner(&mut self) -> anyhow::Result<Option<WorkspaceLoad>> {
        if self.fingerprint.is_none() {
            return Ok(None);
        }
        let saved: Saved = serde_json::from_slice(&std::fs::read(&self.path)?)?;
        self.restore(saved).map(Some)
    }

    fn restore(&mut self, mut saved: Saved) -> anyhow::Result<WorkspaceLoad> {
        let store = crate::state::store(&self.config);
        let current_base = collection_head(&self.config, &store)?;
        if saved.collection_base != current_base
            && let Some(collection) = applied_draft_collection(&self.config, &saved)?
        {
            saved.collection = collection.clone();
            saved.original_collection = collection;
            saved.collection_base = current_base;
        }
        if saved.version != 1 {
            return Err(anyhow!("unsupported retained workspace version"));
        }
        let rows = kyubi_mapping_csv::read_mapping(saved.mapping.as_bytes())?;
        let metadata = kyubi_mapping_csv::read_export_metadata(saved.mapping.as_bytes())?
            .ok_or_else(|| anyhow!("retained draft has no mapping base"))?;
        let catalog = validate_collection(&self.config, &serde_json::to_vec(&saved.collection)?)?
            .mapping_catalog
            .unwrap_or_default();
        let original = sources(&validate_collection(
            &self.config,
            &serde_json::to_vec(&saved.original_collection)?,
        )?);
        let stored = kyubi_mapping_csv::read_mapping(saved.stored_mapping.as_bytes())?;
        let mut draft = MappingWorkspace::new(
            ReviewSession::new(
                rows,
                stored,
                MappingSchema::current().for_standards(
                    &validate_collection(&self.config, &serde_json::to_vec(&saved.collection)?)?
                        .standards,
                ),
            ),
            catalog,
            original,
            WorkspaceBase {
                mapping: metadata,
                collection_digest: saved.collection_base,
            },
        )?;
        set_collection(
            &mut draft,
            &sources(&validate_collection(
                &self.config,
                &serde_json::to_vec(&saved.collection)?,
            )?),
        )?;
        let observed = saved
            .observed
            .into_iter()
            .map(|(d, a)| {
                Ok(SignalKey {
                    device: DeviceId::new(d)?,
                    address: ChannelAddress::new(a)?,
                })
            })
            .collect::<anyhow::Result<BTreeSet<_>>>()?;
        draft.set_discovered(observed)?;
        self.collection = saved.collection;
        Ok(WorkspaceLoad { saved:true,workspace:draft,notice:"Retained metadata snapshot; no live readings. Both original bases retained; stale apply will be refused.".into()})
    }

    fn save_inner(&mut self, draft: &MappingWorkspace) -> anyhow::Result<()> {
        if self.blocked {
            return Err(anyhow!(
                "retained draft could not be read; move it aside explicitly and reopen before creating a replacement"
            ));
        }
        if file_digest(&self.path)? != self.fingerprint {
            return Err(anyhow!(
                "draft changed outside this TUI; save refused; retain your edits before reopening"
            ));
        }
        let serialized =
            crate::mapping_review::serialize(draft.review(), Some(&draft.base().mapping))
                .map_err(anyhow::Error::msg)?;
        let saved = Saved {
            version: 1,
            mapping: String::from_utf8(serialized.draft)?,
            stored_mapping: String::from_utf8(kyubi_mapping_csv::write_mapping(
                draft.review().stored_rows(),
            )?)?,
            collection: self.doc_for(draft, false)?,
            original_collection: self.doc_for(draft, true)?,
            collection_base: draft.base().collection_digest.clone(),
            observed: draft
                .catalog()
                .iter()
                .filter(|c| draft.was_discovered(&SignalKey::of(c)))
                .map(|c| (c.device.to_string(), c.address.to_string()))
                .collect(),
        };
        let bytes = serde_json::to_vec_pretty(&saved)?;
        crate::mapping_export::write_atomically(&self.path, &bytes)?;
        self.fingerprint = Some(mapping_commit::digest_of(&bytes));
        Ok(())
    }
}

fn start_probe<T: Send + 'static>(
    name: &str,
    work: impl FnOnce() -> anyhow::Result<T> + Send + 'static,
) -> Result<Receiver<Result<T, String>>, String> {
    let (send, receive) = mpsc::sync_channel(1);
    std::thread::Builder::new()
        .name(name.into())
        .spawn(move || {
            let _ = send.send(work().map_err(|error| format!("{error:#}")));
        })
        .map_err(|error| format!("Cannot start {name}: {error}"))?;
    Ok(receive)
}

fn poll_probe<T>(worker: &mut Option<Receiver<Result<T, String>>>) -> Option<Result<T, String>> {
    let result = match worker.as_ref()?.try_recv() {
        Ok(result) => result,
        Err(mpsc::TryRecvError::Empty) => return None,
        Err(mpsc::TryRecvError::Disconnected) => {
            Err("Check stopped before returning a result".into())
        }
    };
    *worker = None;
    Some(result)
}

fn preview_connection(config: &Path, draft: &ConnectionPreviewDraft) -> anyhow::Result<String> {
    validate_connection_endpoint(&draft.endpoint)?;
    let trust = Path::new(&draft.trust_directory);
    if !trust.is_absolute() || !trust.is_dir() {
        anyhow::bail!(
            "Enter an absolute path for PKI, or leave it blank for a managed identity. Use Ctrl+P to create or show the client certificate before testing."
        );
    }
    let identity = opcua::crypto::CertificateStore::new(trust);
    if !identity.own_certificate_path().try_exists()?
        || !identity.own_private_key_path().try_exists()?
    {
        anyhow::bail!(
            "Client identity is not ready. Use Ctrl+P → Create or show client certificate, then ask the PLC owner to trust its public certificate."
        );
    }
    let channels = crate::channels::Channels::load(config)?;
    let options = kyubi_connectors::opcua::SetupOptions::from_settings(&draft.adapter_settings)
        .map_err(anyhow::Error::msg)?;
    let device = options
        .apply(
            kyubi_connectors::opcua::OpcUaDevice::builder(&draft.id, &draft.endpoint)
                .secured_strongest(true, trust),
        )
        .build()?;
    let edge = channels.edge_id(None)?;
    preview_device(
        config,
        &device,
        &edge,
        &format!("{}\n{}", options.browse.summary(), options.tuning.summary()),
    )
}

fn preview_device(
    config: &Path,
    device: &kyubi_connectors::opcua::OpcUaDevice,
    edge: &kyubi_core::EdgeId,
    settings_summary: &str,
) -> anyhow::Result<String> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let report = runtime.block_on(browse_bounded(
        CancellationToken::new(),
        Duration::from_millis(
            crate::settings::load(config)?
                .policy
                .runtime
                .browse_timeout_ms
                .get(),
        ),
        crate::browse::with_session(device, edge, async |session| {
            Ok(kyubi_connectors::opcua::browse(
                session,
                &device.browse,
                device.read_limits.browse_options(),
            )
            .await?)
        }),
    ))?;
    let scope = if report.limits_reached.is_empty() {
        ""
    } else {
        " (browse limit reached)"
    };
    let mut summary = format!(
        "Connected. Discovered {} signals{scope}.\n{}",
        report.variables.len(),
        settings_summary
    );
    if let Some(first) = report.variables.first() {
        use std::fmt::Write as _;
        write!(
            summary,
            "\nFirst signal: {} ({})",
            first.node, first.data_type
        )?;
    }
    Ok(summary)
}

fn validate_connection_endpoint(endpoint: &str) -> anyhow::Result<()> {
    if endpoint.contains(['@', '?', '#']) {
        anyhow::bail!(
            "Enter an OPC UA endpoint without credentials, query parameters or fragments"
        );
    }
    Ok(())
}

fn write_connection_proposal(
    state: &Path,
    draft: &ConnectionPreviewDraft,
) -> anyhow::Result<PathBuf> {
    validate_connection_endpoint(&draft.endpoint)?;
    use toml::Value::{Array, String as Text, Table};
    let security = toml::Table::from_iter([("mode".into(), Text("sign_and_encrypt".into()))]);
    let options = kyubi_connectors::opcua::SetupOptions::from_settings(&draft.adapter_settings)
        .map_err(anyhow::Error::msg)?;
    let mut device = toml::Table::from_iter([
        ("id".into(), Text(draft.id.clone())),
        ("endpoint".into(), Text(draft.endpoint.clone())),
        ("pki_dir".into(), Text(draft.trust_directory.clone())),
        ("security".into(), Table(security)),
        ("browse".into(), toml::Value::try_from(&options.browse)?),
    ]);
    let tuning = toml::Value::try_from(&options.tuning)?;
    device.extend(
        tuning
            .as_table()
            .ok_or_else(|| anyhow!("Invalid adapter tuning document"))?
            .clone(),
    );
    let opcua = toml::Table::from_iter([("device".into(), Array(vec![Table(device)]))]);
    let text = toml::to_string(&toml::Table::from_iter([("opcua".into(), Table(opcua))]))?;
    crate::channels::Channels::parse(&text)?;
    let directory = state.join(CONNECTION_PROPOSALS);
    std::fs::create_dir_all(&directory)?;
    let digest = mapping_commit::digest_of(text.as_bytes());
    let path = directory.join(format!("{digest}.toml"));
    let _lock = crate::mapping_export::lock_destination(&path)?;
    if path.try_exists()? {
        if std::fs::read(&path)? != text.as_bytes() {
            anyhow::bail!(
                "Connection proposal has unexpected contents: {}",
                path.display()
            );
        }
    } else {
        crate::mapping_export::write_atomically(&path, text.as_bytes())?;
    }
    kyubi_fs::sync_dir(&directory)?;
    kyubi_fs::sync_dir(state)?;
    Ok(path)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ConnectionProposal {
    opcua: ProposedOpcUa,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProposedOpcUa {
    device: Vec<ProposedDevice>,
}

#[derive(Serialize, Deserialize)]
struct ProposedDevice {
    id: String,
    endpoint: String,
    pki_dir: String,
    security: ProposedSecurity,
    #[serde(default)]
    browse: Option<kyubi_connectors::opcua::SetupBrowse>,
    /// Format decoding only; the adapter's strict type validates every extra key.
    #[serde(flatten)]
    tuning: toml::Table,
}
impl ProposedDevice {
    fn tuning(&self) -> anyhow::Result<kyubi_connectors::opcua::SetupTuning> {
        toml::Value::Table(self.tuning.clone())
            .try_into()
            .map_err(|_| anyhow!("Invalid adapter tuning in connection proposal"))
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ProposedSecurity {
    mode: String,
}

fn read_connection_proposal(config: &Path, proposal: &Path) -> anyhow::Result<ProposedDevice> {
    let state = crate::state::dir(config);
    let directory = state.join(CONNECTION_PROPOSALS).canonicalize()?;
    let proposal = proposal.canonicalize()?;
    let text = std::fs::read_to_string(&proposal)?;
    let expected_name = format!("{}.toml", mapping_commit::digest_of(text.as_bytes()));
    if proposal.parent() != Some(directory.as_path())
        || proposal.file_name().and_then(|name| name.to_str()) != Some(expected_name.as_str())
    {
        anyhow::bail!("Use an unchanged proposal saved by this workspace");
    }
    let mut proposal: ConnectionProposal = toml::from_str(&text)?;
    let [device] = proposal.opcua.device.as_slice() else {
        anyhow::bail!("A proposal must contain exactly one OPC UA connection");
    };
    if device.security.mode != "sign_and_encrypt" {
        anyhow::bail!("A new connection must use sign-and-encrypt");
    }
    validate_connection_endpoint(&device.endpoint)?;
    device.tuning()?;
    if let Some(browse) = &device.browse {
        browse.validate().map_err(anyhow::Error::msg)?;
    }
    let trust = Path::new(&device.pki_dir);
    if !trust.is_absolute() || !trust.is_dir() {
        anyhow::bail!("The proposal's OPC UA trust directory is unavailable");
    }
    proposal
        .opcua
        .device
        .pop()
        .ok_or_else(|| anyhow!("Missing proposed connection"))
}

fn first_connection_candidate(
    config: &Path,
    proposal: &Path,
) -> anyhow::Result<(String, String, String)> {
    let device = read_connection_proposal(config, proposal)?;
    let state = crate::state::dir(config);
    let trust = Path::new(&device.pki_dir);
    let base = config_text(config)?;
    let store = crate::state::store(config);
    if !Channels::parse(&base)?.opcua.devices.is_empty()
        || mapping_bundle::current_name(&store)?.is_some()
        || mapping_bundle::read_marker(&store)?.is_some()
        || mapping_bundle::current(&store)?.mapping.try_exists()?
        || state.join(DRAFT).try_exists()?
    {
        anyhow::bail!("Adding a connection to an established workspace needs a combined revision");
    }
    let document = toml::Table::from_iter([(
        "opcua".into(),
        toml::Value::Table(toml::Table::from_iter([(
            "device".into(),
            toml::Value::Array(vec![toml::Value::try_from(&device)?]),
        )])),
    )]);
    // An explicitly empty array already owns this key. Insert into that array
    // using parser byte spans, preserving comments, strings and the surrounding
    // seed exactly. Appending another array definition would duplicate the key.
    #[derive(Deserialize)]
    struct Seed {
        opcua: Option<SeedOpcua>,
    }
    #[derive(Deserialize)]
    struct SeedOpcua {
        device: Option<toml::Spanned<Vec<toml::Value>>>,
    }
    let empty_array = toml::from_str::<Seed>(&base)?
        .opcua
        .and_then(|opcua| opcua.device);
    let candidate = if let Some(array) = empty_array {
        let span = array.span();
        anyhow::ensure!(
            base.get(span.clone())
                .is_some_and(|value| value.starts_with('[')),
            "Cannot locate the empty connection array; configuration remains unchanged"
        );
        let mut candidate = base.clone();
        candidate.insert_str(
            span.start + "[".len(),
            &toml::Value::try_from(&device)?.to_string(),
        );
        candidate
    } else {
        format!("{base}\n{}", toml::to_string(&document)?)
    };
    Channels::parse(&candidate)?;
    Ok((
        mapping_commit::digest_of(candidate.as_bytes()),
        candidate,
        format!(
            "{} at {} (PKI: {})\n{}\n{}",
            device.id,
            device.endpoint,
            trust.display(),
            device.browse.as_ref().map_or_else(
                || "Browse: legacy adapter defaults".into(),
                |browse| browse.summary()
            ),
            device.tuning()?.summary()
        ),
    ))
}

pub(crate) fn add_first_connection(
    config: &Path,
    proposal: &Path,
    confirm_base: Option<&str>,
) -> anyhow::Result<()> {
    let Some(expected) = confirm_base else {
        if established_workspace(config)? {
            let candidate = additional_connection_candidate(config, proposal)?;
            println!(
                "Proposed connection: {}\nExisting collection and mappings are preserved; new collection is disabled.\nConfirm base: {}",
                candidate.description, candidate.digest
            );
            return Ok(());
        }
        let (base, _, id) = first_connection_candidate(config, proposal)?;
        println!(
            "Proposed first connection: {id}\nCollection remains disabled.\nConfirm base: {base}"
        );
        return Ok(());
    };
    let _workspace =
        crate::mapping_export::lock_destination(&crate::state::dir(config).join(DRAFT))?;
    let id = if established_workspace(config)? {
        confirm_additional_connection(config, proposal, expected, None)?
    } else {
        confirm_connection(config, proposal, expected)?
    };
    println!("Configured {id}. Open Configure to browse and select signals.");
    Ok(())
}

fn confirm_connection(config: &Path, proposal: &Path, expected: &str) -> anyhow::Result<String> {
    let _config = crate::mapping_export::lock_destination(config)?;
    let store = crate::state::store(config);
    let _revision = crate::mapping_export::lock_destination(&store)?;
    let (base, candidate, id) = first_connection_candidate(config, proposal)?;
    if expected != base {
        anyhow::bail!("Workspace configuration or proposal changed; review the connection again");
    }
    crate::mapping_export::write_atomically(config, candidate.as_bytes())?;
    kyubi_fs::sync_dir(
        config
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
            .unwrap_or(Path::new(".")),
    )?;
    Ok(id)
}

fn established_workspace(config: &Path) -> anyhow::Result<bool> {
    let store = crate::state::store(config);
    Ok(!Channels::load(config)?.opcua.devices.is_empty()
        || mapping_bundle::current_name(&store)?.is_some()
        || mapping_bundle::current(&store)?.mapping.try_exists()?)
}

/// Rebase only an already-applied draft across empty additions or reviewed settings.
/// Saved engineer edits, mapping changes and nonempty collection changes refuse.
fn applied_draft_collection(config: &Path, saved: &Saved) -> anyhow::Result<Option<Collection>> {
    let store = crate::state::store(config);
    applied_draft_collection_at(config, saved, &store)
}

fn applied_draft_collection_at(
    config: &Path,
    saved: &Saved,
    store: &Path,
) -> anyhow::Result<Option<Collection>> {
    if saved.version != 1
        || serde_json::to_vec(&saved.collection)? != serde_json::to_vec(&saved.original_collection)?
    {
        return Ok(None);
    }
    let Some(metadata) = kyubi_mapping_csv::read_export_metadata(saved.mapping.as_bytes())? else {
        return Ok(None);
    };
    let mapping_base = mapping_commit::head_digest(store)?;
    if mapping_base == "none" || metadata.base_digest != mapping_base {
        return Ok(None);
    }
    let current_mapping = std::fs::read(mapping_bundle::current(store)?.mapping)?;
    if kyubi_mapping_csv::write_mapping(&kyubi_mapping_csv::read_mapping(
        saved.mapping.as_bytes(),
    )?)? != kyubi_mapping_csv::write_mapping(&kyubi_mapping_csv::read_mapping(
        &current_mapping,
    )?)? {
        return Ok(None);
    }
    let current = capture(config, store)?;
    let mut previous = current.clone();
    previous.opcua_settings = saved.collection.opcua_settings.clone();
    previous.component_settings = saved.collection.component_settings.clone();
    // Rebase an already-applied draft across read-settings-only commits. Keep
    // exact identity, order, encoding and collection intent in the comparison.
    for device in &mut previous.devices {
        if let Some(prior) = saved
            .collection
            .devices
            .iter()
            .find(|prior| prior.id == device.id)
        {
            for channel in &mut device.channels {
                if let Some(old) = prior.channels.iter().find(|old| old.node == channel.node) {
                    channel.sampling_interval_ms = old.sampling_interval_ms;
                    channel.queue_size = old.queue_size;
                }
            }
        }
    }
    let added: BTreeSet<_> = current
        .opcua_connections
        .iter()
        .filter(|connection| {
            !saved
                .collection
                .opcua_connections
                .iter()
                .any(|old| old.id == connection.id)
        })
        .map(|connection| connection.id.clone())
        .collect();
    if current
        .devices
        .iter()
        .any(|device| added.contains(&device.id) && !device.channels.is_empty())
    {
        return Ok(None);
    }
    previous
        .opcua_connections
        .retain(|connection| !added.contains(&connection.id));
    previous
        .devices
        .retain(|device| !added.contains(&device.id));
    if serde_json::to_vec(&previous)? != serde_json::to_vec(&saved.collection)? {
        return Ok(None);
    }
    Ok(Some(current))
}
fn additional_connection_candidate(
    config: &Path,
    proposal: &Path,
) -> anyhow::Result<AdditionalConnection> {
    let store = crate::state::store(config);
    // Capture mapping, collection and their bases from one revision. Releasing
    // this read/review lock before commit is safe: commit rechecks both bases.
    let _revision = crate::mapping_export::lock_destination(&store)?;
    mapping_commit::verify_active(&store)?;
    if mapping_bundle::read_marker(&store)?.is_some() {
        anyhow::bail!("Resolve the pending revision before adding a connection");
    }
    let retained = retained_connection_guard(config, &store)?;
    let device = read_connection_proposal(config, proposal)?;
    let active = load_for_edit(config)?;
    if active
        .opcua
        .devices
        .iter()
        .any(|configured| configured.id.as_str() == device.id)
    {
        anyhow::bail!("Connection ID already configured; choose a unique ID");
    }
    let mut collection = capture(config, &store)?;
    collection.opcua_connections.push(OpcUaConnection {
        id: device.id.clone(),
        endpoint: device.endpoint.clone(),
        pki_dir: device.pki_dir.clone(),
        browse: device.browse.clone(),
        tuning: device.tuning()?,
    });
    collection.devices.push(Device {
        id: device.id.clone(),
        channels: Vec::new(),
    });
    connection_change(
        config,
        &store,
        collection,
        retained,
        format!(
            "{} at {} (PKI: {})\n{}\n{}",
            device.id,
            device.endpoint,
            device.pki_dir,
            device.browse.as_ref().map_or_else(
                || "Browse: legacy adapter defaults".into(),
                |browse| browse.summary()
            ),
            device.tuning()?.summary()
        ),
    )
}

fn confirm_additional_connection(
    config: &Path,
    proposal: &Path,
    expected: &str,
    by: Option<&str>,
) -> anyhow::Result<String> {
    let candidate = additional_connection_candidate(config, proposal)?;
    commit_connection_change(config, candidate, expected, by)
}

fn settings_candidate(
    config: &Path,
    editing: &EditingSettings,
    draft: &kyubi_core::connection_setup::SetupDraft,
) -> anyhow::Result<(AdditionalConnection, Channels, String)> {
    prepare_settings_candidate(config, editing, draft, retained_connection_guard)
}

pub(super) fn retained_connection_guard(
    config: &Path,
    store: &Path,
) -> anyhow::Result<Option<String>> {
    let path = store.with_file_name(DRAFT);
    let retained = file_digest(&path)?;
    if retained.is_some() {
        let saved: Saved = serde_json::from_slice(&std::fs::read(&path)?)?;
        anyhow::ensure!(
            applied_draft_collection_at(config, &saved, store)?.is_some(),
            "Apply pending mapping/catalog edits first; the retained draft is unchanged"
        );
    }
    Ok(retained)
}

impl WorkspaceIo for Backend {
    fn reset_setup(&mut self) -> Result<(), String> {
        if self.connection_worker.is_some() || self.setup_action_worker.is_some() {
            return Err("Wait for the current setup operation to finish".into());
        }
        self.editing_settings = None;
        self.verified_connection = None;
        self.saved_connection = None;
        Ok(())
    }
    fn edit_connection_settings(
        &mut self,
        connection: &DeviceId,
    ) -> Result<(kyubi_core::connection_setup::SetupDraft, Vec<String>), String> {
        self.reset_setup()?;
        let result = (|| -> anyhow::Result<_> {
            Channels::load(&self.config)?;
            anyhow::ensure!(
                crate::state::dir(&self.config) == self.storage.state,
                "Workspace location changed; reopen Kyubi"
            );
            let store = self.storage.state.join(crate::state::STORE);
            let _revision = crate::mapping_export::lock_destination(&store)?;
            mapping_commit::verify_active(&store)?;
            let collection = capture(&self.config, &store)?;
            let document = connection_document(&config_text(&self.config)?, &collection)?;
            let device = document
                .get("opcua")
                .and_then(|v| v.get("device"))
                .and_then(toml::Value::as_array)
                .and_then(|devices| {
                    devices.iter().find(|device| {
                        device.get("id").and_then(toml::Value::as_str) == Some(connection.as_str())
                    })
                })
                .and_then(toml::Value::as_table)
                .ok_or_else(|| anyhow!("Connection settings are unavailable"))?;
            let schema = opcua_setup_schema(self.policy.runtime.runtime_input_max_bytes)
                .map_err(anyhow::Error::msg)?;
            let draft = kyubi_core::connection_setup::SetupDraft {
                adapter: schema.id.clone(),
                values: kyubi_connectors::opcua::SetupOptions::values_from_document(device)
                    .map_err(anyhow::Error::msg)?,
            };
            schema
                .validate_draft_details(&draft)
                .map_err(anyhow::Error::msg)?;
            let base = collection_head(&self.config, &store)?;
            Ok((draft, base))
        })()
        .map_err(|error| format!("{error:#}"))?;
        let (draft, base) = result;
        self.editing_settings = Some(EditingSettings {
            file: None,
            owner: None,
            source: None,
            store: self.storage.state.join(crate::state::STORE),
            opening: draft.clone(),
            base,
            pending: None,
            tested: None,
        });
        Ok((
            draft,
            vec!["id".into(), "endpoint".into(), "trust_directory".into()],
        ))
    }
    fn edit_source_settings(
        &mut self,
        source: &SignalKey,
    ) -> Result<kyubi_core::connection_setup::SettingsEditor, String> {
        self.reset_setup()?;
        (|| -> anyhow::Result<_> {
            Channels::load(&self.config)?;
            anyhow::ensure!(crate::state::dir(&self.config) == self.storage.state, "Workspace location changed; reopen Kyubi");
            let store = self.storage.state.join(crate::state::STORE);
            let _revision = crate::mapping_export::lock_destination(&store)?;
            mapping_commit::verify_active(&store)?;
            let mut collection = capture(&self.config, &store)?;
            let channel = source_entry_mut(&mut collection, source)?;
            let values = source_read_settings(channel)?.values();
            let enabled = channel.enabled;
            let adapter = declared_setup_schema(kyubi_connectors::opcua::SOURCE_SETUP_DECLARATION, self.policy.runtime.runtime_input_max_bytes).map_err(anyhow::Error::msg)?;
            let draft = kyubi_core::connection_setup::SetupDraft { adapter: adapter.id.clone(), values };
            adapter.validate_draft_details(&draft).map_err(anyhow::Error::msg)?;
            self.editing_settings = Some(EditingSettings { file: None, owner:None, source: Some(source.clone()), store: store.clone(), opening: draft.clone(), base: collection_head(&self.config, &store)?, pending: None, tested: None });
            Ok(kyubi_core::connection_setup::SettingsEditor { adapter, draft, context: kyubi_core::connection_setup::SetupReport {
                summary: "Edit source read settings".into(), details: vec![("Connection".into(), source.device.to_string()), ("Source (fixed)".into(), source.address.to_string()), ("Collection".into(), if enabled { "Enabled; this edit preserves selection" } else { "Disabled; this edit does not enable collection" }.into()), ("Activation".into(), "Test, review and confirm. Saving submits a revision for runtime validation and possible worker handover. Ctrl+D shows full setting and source details.".into())],
            } })
        })().map_err(|error| format!("{error:#}"))
    }
    fn setup_adapters(&self) -> Result<Vec<kyubi_core::connection_setup::SetupAdapter>, String> {
        self.setup_declarations
            .as_ref()
            .map(|registry| registry.adapters())
            .map_err(Clone::clone)
    }
    fn component_settings(
        &self,
    ) -> Result<Vec<kyubi_core::connection_setup::SetupAdapter>, String> {
        crate::adapter_settings::component_settings(&self.config)
            .and_then(|owners| {
                owners
                    .into_values()
                    .map(|registration| {
                        registration.owner.declaration().map_err(anyhow::Error::msg)
                    })
                    .collect()
            })
            .map_err(|error| format!("{error:#}"))
    }
    fn edit_component_settings(
        &mut self,
        owner: &str,
    ) -> Result<kyubi_core::connection_setup::SettingsEditor, String> {
        self.reset_setup()?;
        if crate::state::dir(&self.config) != self.storage.state {
            return Err("Workspace location changed; reopen Kyubi".into());
        }
        let (editing, editor) =
            component_edit(&self.config, owner).map_err(|error| format!("{error:#}"))?;
        self.editing_settings = Some(editing);
        Ok(editor)
    }
    fn take_setup_draft(&mut self) -> Option<kyubi_core::connection_setup::SetupDraft> {
        self.initial_setup.take()
    }
    fn start_setup_test(
        &mut self,
        draft: &kyubi_core::connection_setup::SetupDraft,
    ) -> Result<(), String> {
        if let Some(editing) = &mut self.editing_settings {
            if self.connection_worker.is_some() || self.setup_action_worker.is_some() {
                return Err("Wait for the current setup operation to finish".into());
            }
            if let Some(file) = &editing.file {
                let file = file.clone();
                let owner = crate::adapter_settings::component_owner(
                    &self.config,
                    editing.owner.as_deref().ok_or("Missing settings owner")?,
                )
                .map_err(|e| format!("{e:#}"))?
                .owner;
                let candidate = draft.clone();
                self.connection_worker =
                    Some(start_probe("kyubi-file-settings-test", move || {
                        file.review(owner.as_ref(), &candidate)
                            .map_err(anyhow::Error::msg)?;
                        Ok(
                            "Appearance checked. No connection or collector change required."
                                .into(),
                        )
                    })?);
                editing.tested = None;
                editing.pending = Some(draft.clone());
                return Ok(());
            }
            let (_, active, summary) = settings_candidate(&self.config, editing, draft)
                .map_err(|error| format!("{error:#}"))?;
            if let Some(owner) = &editing.owner {
                let registration = crate::adapter_settings::component_owner(&self.config, owner)
                    .map_err(|error| format!("{error:#}"))?;
                let config = self.config.clone();
                let diagnostics = self.diagnostics.clone();
                self.connection_worker =
                    Some(start_probe("kyubi-component-settings-test", move || {
                        let _diagnostics = tracing::dispatcher::set_default(&diagnostics);
                        (registration.probe)(&config, &active)
                            .map(|result| format!("{result}\n{summary}"))
                    })?);
                editing.tested = None;
                editing.pending = Some(draft.clone());
                return Ok(());
            }
            let id = editing
                .source
                .as_ref()
                .map(|source| source.device.as_str())
                .or_else(|| draft.values.get("id").map(String::as_str))
                .ok_or("Missing connection identity")?;
            let device = active
                .opcua
                .devices
                .iter()
                .find(|device| device.id.as_str() == id)
                .cloned()
                .ok_or("Connection is unavailable")?;
            let edge = active.edge_id(None).map_err(|error| error.to_string())?;
            let config = self.config.clone();
            let diagnostics = self.diagnostics.clone();
            self.connection_worker = Some(start_probe("kyubi-settings-test", move || {
                let _diagnostics = tracing::dispatcher::set_default(&diagnostics);
                preview_device(&config, &device, &edge, &summary)
            })?);
            editing.tested = None;
            editing.pending = Some(draft.clone());
            return Ok(());
        }
        let legacy = opcua_setup_draft(&self.config, draft)?;
        self.start_connection_preview(&legacy)
    }
    fn poll_setup_test(
        &mut self,
    ) -> Option<Result<kyubi_core::connection_setup::SetupReport, String>> {
        if let Some(editing) = &mut self.editing_settings {
            let result = poll_probe(&mut self.connection_worker)?;
            let pending = editing.pending.take();
            editing.tested = result.is_ok().then_some(pending).flatten();
            return Some(result.map(|summary| {
                kyubi_core::connection_setup::SetupReport {
                    summary: if editing.owner.is_some() {
                        "Component settings checked"
                    } else {
                        "Connection settings test passed"
                    }
                    .into(),
                    details: vec![(
                        if editing.owner.is_some() {
                            "Checks"
                        } else {
                            "Discovery"
                        }
                        .into(),
                        summary,
                    )],
                }
            }));
        }
        self.poll_connection_preview().map(|result| {
            result.map(|summary| kyubi_core::connection_setup::SetupReport {
                summary: "Connection test passed".into(),
                details: vec![("Discovery".into(), summary)],
            })
        })
    }
    fn review_setup(
        &mut self,
        draft: &kyubi_core::connection_setup::SetupDraft,
    ) -> Result<kyubi_core::connection_setup::SetupReview, String> {
        if let Some(editing) = &self.editing_settings {
            if editing.tested.as_ref() != Some(draft) {
                return Err("Test these exact settings before review".into());
            }
            if let Some(file) = &editing.file {
                let owner = crate::adapter_settings::component_owner(
                    &self.config,
                    editing.owner.as_deref().ok_or("Missing settings owner")?,
                )
                .map_err(|e| format!("{e:#}"))?
                .owner;
                let (_, digest) = file.review(owner.as_ref(), draft)?;
                return Ok(kyubi_core::connection_setup::SetupReview {
                    digest,
                    report: kyubi_core::connection_setup::SetupReport {
                        summary: "Review appearance changes".into(),
                        details: vec![
                            ("Changes".into(), owner.changes(&editing.opening, draft)?),
                            ("Activation".into(), owner.activation().notice().into()),
                        ],
                    },
                });
            }
            let (candidate, _, summary) = settings_candidate(&self.config, editing, draft)
                .map_err(|error| format!("{error:#}"))?;
            return Ok(kyubi_core::connection_setup::SetupReview {
                digest: candidate.digest,
                report: kyubi_core::connection_setup::SetupReport {
                    summary: if editing.owner.is_some() {
                        "Review component settings"
                    } else if editing.source.is_some() {
                        "Review source settings"
                    } else {
                        "Review existing connection settings"
                    }
                    .into(),
                    details: vec![
                        ("Settings".into(), summary),
                        (
                            "Activation".into(),
                            if let Some(owner) = &editing.owner {
                                component_activation_notice(&self.config, owner)
                                    .map_err(|e| format!("{e:#}"))?
                                    .into()
                            } else {
                                "Identity, trust, mappings and collection intent preserved. Runtime validates the revision before handing over affected workers; saving is not activation proof.".into()
                            },
                        ),
                    ],
                },
            });
        }
        let legacy = opcua_setup_draft(&self.config, draft)?;
        self.save_connection_proposal(&legacy)?;
        let review = self.review_first_connection(&legacy)?;
        Ok(kyubi_core::connection_setup::SetupReview {
            digest: review.digest,
            report: kyubi_core::connection_setup::SetupReport {
                summary: "Review connection configuration".into(),
                details: vec![
                    ("Connection".into(), review.summary),
                    (
                        "Collection".into(),
                        "Disabled until signals are selected and applied".into(),
                    ),
                ],
            },
        })
    }
    fn confirm_setup(
        &mut self,
        draft: &kyubi_core::connection_setup::SetupDraft,
        digest: &str,
    ) -> Result<String, String> {
        if let Some(editing) = &self.editing_settings {
            if editing.tested.as_ref() != Some(draft) {
                return Err("Test these exact settings before confirmation".into());
            }
            if let Some(file) = &editing.file {
                let owner = crate::adapter_settings::component_owner(
                    &self.config,
                    editing.owner.as_deref().ok_or("Missing settings owner")?,
                )
                .map_err(|e| format!("{e:#}"))?
                .owner;
                file.confirm(owner.as_ref(), draft, digest)?;
                let notice = owner.activation().notice().to_owned();
                self.editing_settings = None;
                return Ok(notice);
            }
            // Backend owns the workspace draft lock for its entire lifetime.
            let (candidate, _, _) = settings_candidate(&self.config, editing, draft)
                .map_err(|error| format!("{error:#}"))?;
            let activation = editing
                .owner
                .as_deref()
                .map(|owner| component_activation_notice(&self.config, owner))
                .transpose()
                .map_err(|e| format!("{e:#}"))?
                .unwrap_or(
                    "Check activation status; the next collector start also loads this revision.",
                );
            let store = candidate.store.clone();
            let result =
                commit_connection_change(&self.config, candidate, digest, self.by.as_deref())
                    .map_err(|error| format!("{error:#}"))?;
            self.collection = capture(&self.config, &store)
                .map_err(|error| format!("Settings saved; reopen to refresh: {error:#}"))?;
            self.editing_settings = None;
            return Ok(format!("Settings saved. {activation}\n{result}"));
        }
        let legacy = opcua_setup_draft(&self.config, draft)?;
        self.confirm_first_connection(&legacy, digest)
    }
    fn review_setup_action(
        &self,
        draft: &kyubi_core::connection_setup::SetupDraft,
        action: &str,
    ) -> Result<kyubi_core::connection_setup::SetupReview, String> {
        if self.editing_settings.is_some() {
            return Err("Connection settings preserve existing trust. Leave this editor to prepare certificate changes.".into());
        }
        if self.connection_worker.is_some() || self.setup_action_worker.is_some() {
            return Err("Wait for the current setup operation to finish".into());
        }
        let draft = opcua_setup_draft(&self.config, draft)?;
        let observed = self
            .observed_certificate
            .lock()
            .map_err(|_| "Certificate review unavailable")?;
        setup_security::review(&self.config, &draft, action, observed.as_ref())
            .map_err(|error| format!("{error:#}"))
    }
    fn start_setup_action(
        &mut self,
        draft: &kyubi_core::connection_setup::SetupDraft,
        action: &str,
        digest: &str,
    ) -> Result<(), String> {
        if self.editing_settings.is_some() {
            return Err("Connection settings preserve existing trust; leave the editor to prepare identity changes".into());
        }
        self.review_setup_action(draft, action)?;
        let draft = opcua_setup_draft(&self.config, draft)?;
        let observed = self
            .observed_certificate
            .lock()
            .map_err(|_| "Certificate review unavailable")?
            .clone();
        let (config, action, digest) = (self.config.clone(), action.to_owned(), digest.to_owned());
        self.verified_connection = None;
        self.setup_action_worker = Some(start_probe("kyubi-setup-security", move || {
            setup_security::execute(&config, &draft, &action, &digest, observed.as_ref())
        })?);
        Ok(())
    }
    fn poll_setup_action(
        &mut self,
    ) -> Option<Result<kyubi_core::connection_setup::SetupReport, String>> {
        poll_probe(&mut self.setup_action_worker)
    }
    fn start_settings(
        &mut self,
        edit: Option<kyubi_core::configuration::SettingsEdit>,
    ) -> Result<(), String> {
        if self.settings_worker.is_some() {
            return Err("Settings operation in progress".into());
        }
        let config = self.config.clone();
        let by = self.by.clone();
        self.settings_worker = Some(start_probe("kyubi-settings", move || {
            let snapshot = match edit {
                Some(edit) => crate::settings::update(
                    &config,
                    edit.expected,
                    &edit.name,
                    edit.value,
                    by.as_deref(),
                )?,
                None => crate::settings::load(&config)?,
            };
            crate::settings::view(snapshot)
        })?);
        Ok(())
    }
    fn poll_settings(&mut self) -> Option<Result<kyubi_core::configuration::SettingsView, String>> {
        poll_probe(&mut self.settings_worker)
    }
    fn setup_action_busy(&self) -> bool {
        self.setup_action_worker.is_some() || self.settings_worker.is_some()
    }
    fn storage_paths(&self) -> Option<kyubi_core::ports::WorkspaceStoragePaths> {
        Some(self.storage.clone())
    }

    fn start_storage_check(&mut self) -> Result<(), String> {
        if self.storage_worker.is_some() {
            return Ok(());
        }
        let wal = self.storage.wal.clone();
        self.storage_worker = Some(start_probe("kyubi-storage-check", move || {
            crate::workspace_context::check_wal_filesystem(&wal)
        })?);
        Ok(())
    }

    fn poll_storage_check(&mut self) -> Option<Result<String, String>> {
        poll_probe(&mut self.storage_worker)
    }

    fn start_business_preview(&mut self) -> Result<(), String> {
        if self.business_delivery_worker.is_some() {
            return Err("Business delivery is still running".into());
        }
        if self.business_preview_worker.is_none() {
            let config = self.config.clone();
            self.business_delivery = None;
            self.business_preview_worker =
                Some(start_probe("kyubi-business-preview", move || {
                    crate::business_preview::openmaint(&config)
                })?);
        }
        Ok(())
    }

    fn poll_business_preview(&mut self) -> Option<Result<String, String>> {
        Some(
            poll_probe(&mut self.business_preview_worker)?.map(|preview| {
                self.business_delivery = preview.delivery;
                preview.summary
            }),
        )
    }

    fn review_business_delivery(&self) -> Result<String, String> {
        self.business_delivery
            .as_ref()
            .map(|plan| plan.summary.clone())
            .ok_or_else(|| "Preview the configured business delivery before review".into())
    }

    fn start_business_delivery(&mut self) -> Result<(), String> {
        if self.business_delivery_worker.is_some() || self.business_preview_worker.is_some() {
            return Err("A business adapter operation is already running".into());
        }
        let plan = self
            .business_delivery
            .take()
            .ok_or_else(|| "Preview business delivery again".to_owned())?;
        let config = self.config.clone();
        self.business_delivery_worker = Some(start_probe("kyubi-business-delivery", move || {
            crate::business_preview::deliver(&config, plan)
        })?);
        Ok(())
    }

    fn poll_business_delivery(&mut self) -> Option<Result<String, String>> {
        poll_probe(&mut self.business_delivery_worker)
    }

    fn start_connection_preview(&mut self, draft: &ConnectionPreviewDraft) -> Result<(), String> {
        if self.connection_worker.is_some() || self.setup_action_worker.is_some() {
            return Err("Previous connection preview is still running".into());
        }
        let proposed = draft.clone();
        let config = self.config.clone();
        let diagnostics = self.diagnostics.clone();
        self.verified_connection = None;
        let observed = self.observed_certificate.clone();
        *observed
            .lock()
            .map_err(|_| "Certificate review unavailable")? = None;
        self.connection_worker = Some(start_probe("kyubi-connection-preview", move || {
            let _diagnostics = tracing::dispatcher::set_default(&diagnostics);
            let result = preview_connection(&config, &proposed);
            if let Err(error) = &result {
                let captured = setup_security::observed(&config, &proposed, error);
                let has_certificate = captured.is_some();
                *observed
                    .lock()
                    .map_err(|_| anyhow!("Certificate review unavailable"))? = captured;
                if has_certificate {
                    return result.map_err(|error|error.context("Server certificate awaits explicit review. Use Ctrl+P → Review and trust observed server certificate, compare its fingerprint independently, then test again"));
                }
            }
            result
        })?);
        self.pending_connection = Some(draft.clone());
        Ok(())
    }

    fn poll_connection_preview(&mut self) -> Option<Result<String, String>> {
        let result = poll_probe(&mut self.connection_worker)?;
        let pending = self.pending_connection.take();
        if result.is_ok() {
            self.verified_connection = pending;
        }
        Some(result)
    }

    fn save_connection_proposal(
        &mut self,
        draft: &ConnectionPreviewDraft,
    ) -> Result<String, String> {
        if self.verified_connection.as_ref() != Some(draft) {
            return Err("Test these exact connection settings before saving a proposal".into());
        }
        let path = write_connection_proposal(&self.storage.state, draft)
            .map_err(|error| format!("{error:#}"))?;
        let message = format!("Saved inactive proposal: {}", path.display());
        self.saved_connection = Some((draft.clone(), path));
        Ok(message)
    }

    fn review_first_connection(
        &self,
        draft: &ConnectionPreviewDraft,
    ) -> Result<ConnectionReview, String> {
        let path = self.saved_proposal(draft)?;
        if established_workspace(&self.config).map_err(|error| format!("{error:#}"))? {
            let candidate = additional_connection_candidate(&self.config, path)
                .map_err(|error| format!("{error:#}"))?;
            return Ok(ConnectionReview {
                digest: candidate.digest,
                summary: candidate.description,
            });
        }
        let (digest, _, summary) =
            first_connection_candidate(&self.config, path).map_err(|error| format!("{error:#}"))?;
        Ok(ConnectionReview { digest, summary })
    }

    fn confirm_first_connection(
        &mut self,
        draft: &ConnectionPreviewDraft,
        digest: &str,
    ) -> Result<String, String> {
        let path = self.saved_proposal(draft)?;
        let id = DeviceId::new(&draft.id).map_err(|error| error.to_string())?;
        let description =
            if established_workspace(&self.config).map_err(|error| format!("{error:#}"))? {
                confirm_additional_connection(&self.config, path, digest, self.by.as_deref())
            } else {
                confirm_connection(&self.config, path, digest)
            }
            .map_err(|error| format!("{error:#}"))?;
        match capture(&self.config, &crate::state::store(&self.config)) {
            Ok(collection) => {
                self.collection = collection;
                self.connections.push(WorkspaceConnection {
                    id,
                    description: "OPC UA; configured, not live".into(),
                });
                Ok(format!(
                    "Configured {description}. Browse and select signals to start collection."
                ))
            }
            Err(error) => Ok(format!(
                "Configured {description}. Reopen Kyubi to refresh the workspace: {error:#}"
            )),
        }
    }

    fn reference(
        &self,
        kind: kyubi_core::ports::WorkspaceReferenceKind,
    ) -> Result<kyubi_core::ports::WorkspaceReference, String> {
        use kyubi_core::ports::WorkspaceReferenceKind::{Model, Ontology};
        match kind {
            Model => crate::model_show::reference(&self.config),
            Ontology => crate::ontology_show::reference(&self.config),
        }
        .map_err(|error| format!("{error:#}"))
    }

    fn connections(&self) -> Vec<WorkspaceConnection> {
        self.connections.clone()
    }
    fn resume(&mut self) -> Result<Option<WorkspaceLoad>, String> {
        let result = self
            .resume_inner()
            .map_err(|e| format!("Retained draft {}: {e:#}", self.path.display()));
        if result.is_err() {
            self.blocked = true;
        }
        result
    }
    fn browse(&mut self, device: &DeviceId, draft: Option<MappingWorkspace>) -> Result<(), String> {
        if self.blocked {
            return Err("Retained draft is unreadable; move it aside explicitly and reopen before browsing a replacement.".into());
        }
        if self.running.load(Ordering::Acquire) {
            return Err(
                "Previous browse is still cancelling; try again shortly. No second worker started."
                    .into(),
            );
        }
        self.cancel();
        self.cancel = CancellationToken::new();
        let cancel = self.cancel.clone();
        let running = self.running.clone();
        running.store(true, Ordering::Release);
        let config = self.config.clone();
        let diagnostics = self.diagnostics.clone();
        let device = device.clone();
        let policy = self.policy.runtime;
        let collection = self.collection.clone();
        let (tx, rx) = mpsc::sync_channel(1);
        self.worker = Some(rx);
        std::thread::Builder::new()
            .name("workspace-browse".into())
            .spawn(move || {
                let _alive = WorkerAlive(running);
                let _diagnostics = tracing::dispatcher::set_default(&diagnostics);
                let result = (|| -> anyhow::Result<Discovery> {
                    let runtime = tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()?;
                    let result = runtime.block_on(browse_bounded(
                        cancel,
                        Duration::from_millis(policy.browse_timeout_ms.get()),
                        discover(&config, &device, draft, collection),
                    ));
                    runtime.shutdown_timeout(Duration::from_millis(
                        policy.discovery_shutdown_ms.get(),
                    ));
                    result
                })()
                .map_err(|e| format!("{e:#}"));
                let _ = tx.send(result);
            })
            .map_err(|e| {
                self.running.store(false, Ordering::Release);
                self.worker = None;
                e.to_string()
            })?;
        Ok(())
    }
    fn poll(&mut self) -> Option<Result<WorkspaceLoad, String>> {
        let result = match self.worker.as_ref()?.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(mpsc::TryRecvError::Disconnected) => {
                Err("Browse worker stopped without a result; previous draft unchanged".into())
            }
        };
        self.worker = None;
        Some(result.map(|result| {
            self.collection = result.collection;
            WorkspaceLoad {
                saved: false,
                workspace: result.draft,
                notice: result.notice,
            }
        }))
    }
    fn cancel(&mut self) {
        self.cancel.cancel();
        self.worker = None;
    }
    fn templates(&self) -> Result<Vec<String>, String> {
        crate::equipment_templates::read(
            &crate::state::dir(&self.config).join("equipment-templates.json"),
        )
        .map(|items| items.into_iter().map(|p| p.name).collect())
        .map_err(|e| format!("{e:#}"))
    }
    fn capture_template(
        &mut self,
        draft: &MappingWorkspace,
        source: &SignalKey,
        name: &str,
    ) -> Result<(), String> {
        let pattern = kyubi_core::mapping_template::capture(draft, source, name)
            .map_err(|e| e.to_string())?;
        crate::equipment_templates::store(
            &crate::state::dir(&self.config).join("equipment-templates.json"),
            pattern,
        )
        .map_err(|e| format!("{e:#}"))
    }
    fn propose_template(
        &self,
        draft: &MappingWorkspace,
        target: &SignalKey,
        name: &str,
    ) -> Result<kyubi_core::mapping_template::TemplateProposal, String> {
        let pattern = crate::equipment_templates::read(
            &crate::state::dir(&self.config).join("equipment-templates.json"),
        )
        .map_err(|e| format!("{e:#}"))?
        .into_iter()
        .find(|p| p.name == name)
        .ok_or_else(|| "equipment pattern no longer exists".to_owned())?;
        kyubi_core::mapping_template::propose(draft, &pattern, target).map_err(|e| e.to_string())
    }
    fn save(&mut self, draft: &MappingWorkspace) -> Result<(), String> {
        self.save_inner(draft).map_err(|e| format!("{e:#}"))
    }
    fn preview(&self, draft: &MappingWorkspace) -> Result<String, String> {
        (|| -> anyhow::Result<String> {
            let (_, serialized, revision) = self.candidate(draft)?;
            let mut output = Vec::new();
            use std::io::Write;
            writeln!(
                output,
                "Whole workspace: {} rows (includes hidden rows)",
                revision.mapping.rows.len()
            )?;
            writeln!(
                output,
                "Collection: {} enabled, {} disabled; {} selected for collection",
                revision.collection_changes.enabled.len(),
                revision.collection_changes.disabled.len(),
                revision.collection.len()
            )?;
            writeln!(
                output,
                "Mapping: {} Yes; publication: {} eligible",
                revision.mapping.mapped,
                revision.publishable.len()
            )?;
            crate::mapping_import::write_changes(
                &mut output,
                &crate::state::store(&self.config),
                &serialized.changes,
            )?;
            for c in &revision.collection_changes.enabled {
                writeln!(output, "Collect + {}:{}", c.device, c.address)?;
            }
            for c in &revision.collection_changes.disabled {
                writeln!(output, "Collect - {}:{}", c.device, c.address)?;
            }
            let ontology =
                crate::ontology::load_or_shipped(load_for_edit(&self.config)?.ontology.as_deref());
            for warning in
                kyubi_core::mapping_ontology::check_ontology(&ontology, &revision.mapping.rows)
                    .warnings
            {
                writeln!(output, "Warning: {warning:?}")?;
            }
            writeln!(
                output,
                "Run validates this revision live. Check activation after apply. No PLC writes."
            )?;
            Ok(String::from_utf8(output)?)
        })()
        .map_err(|e| format!("{e:#}"))
    }
    fn apply(&mut self, draft: &MappingWorkspace) -> Result<WorkspaceLoad, String> {
        (|| -> anyhow::Result<WorkspaceLoad> {
            let (collection, serialized, revision) = self.candidate(draft)?;
            let channels = validate_collection(&self.config, &collection)?;
            let change = serialized.change(
                crate::mapping_history::who(self.by.as_deref())?,
                crate::log_view::now(),
                DRAFT.into(),
            );
            let store = crate::state::store(&self.config);
            mapping_commit::commit_inner(
                &store,
                &serialized.mapping,
                None,
                &channels.edge_id(None)?,
                change,
                &revision.base.mapping.base_digest,
                Some(mapping_commit::CollectionCommit {
                    config: &self.config,
                    expected: &revision.base.collection_digest,
                    bytes: &collection,
                }),
            )?;
            self.collection = serde_json::from_slice(&collection)?;
            let rows = revision.mapping.rows;
            let stored = rows
                .iter()
                .filter(|r| MappingStatus::parse(&r.status) == Some(MappingStatus::Confirmed))
                .cloned()
                .collect();
            let active = sources(&channels);
            let observed = draft
                .catalog()
                .iter()
                .filter(|c| draft.was_discovered(&SignalKey::of(c)))
                .map(SignalKey::of)
                .collect();
            let mut workspace = MappingWorkspace::new(
                ReviewSession::new(
                    rows,
                    stored,
                    MappingSchema::current().for_standards(&channels.standards),
                ),
                draft.catalog(),
                active,
                WorkspaceBase {
                    mapping: ExportMetadata {
                        base_digest: mapping_commit::head_digest(&store)?,
                        captured_at: crate::mapping_export::utc_text(std::time::SystemTime::now()),
                    },
                    collection_digest: collection_head(&self.config, &store)?,
                },
            )?;
            workspace.set_discovered(observed)?;
            let result = self.save_inner(&workspace);
            let saved = result.is_ok();
            let notice = match result {
                Ok(()) => {
                    "Stored. Run validates mapping, collection and connection changes live; check runtime activation. Retained draft saved.".into()
                }
                Err(e) => format!("Stored. Check runtime activation. Retained draft save failed: {e:#}"),
            };
            Ok(WorkspaceLoad {
                saved,
                workspace,
                notice,
            })
        })()
        .map_err(|e| format!("{e:#}"))
    }
}

fn opcua_setup_schema(
    max_bytes: std::num::NonZeroUsize,
) -> Result<kyubi_core::connection_setup::SetupAdapter, String> {
    declared_setup_schema(kyubi_connectors::opcua::SETUP_DECLARATION, max_bytes)
}

fn opcua_setup_draft(
    config: &Path,
    draft: &kyubi_core::connection_setup::SetupDraft,
) -> Result<ConnectionPreviewDraft, String> {
    opcua_setup_schema(
        crate::settings::effective(config)
            .map_err(|error| format!("{error:#}"))?
            .runtime
            .runtime_input_max_bytes,
    )?
    .validate_draft_details(draft)?;
    let value = |key| {
        draft
            .values
            .get(key)
            .cloned()
            .ok_or_else(|| "Missing adapter setting".to_owned())
    };
    let id = value("id")?;
    let directory = value("trust_directory")?;
    let directory = if directory.is_empty() {
        crate::state::dir(config)
            .canonicalize()
            .map_err(|error| error.to_string())?
            .join("opcua-identities")
            .join(mapping_commit::digest_of(id.as_bytes()))
            .display()
            .to_string()
    } else {
        directory
    };
    let adapter_settings = draft
        .values
        .iter()
        .filter(|(key, _)| !matches!(key.as_str(), "id" | "endpoint" | "trust_directory"))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    let options = kyubi_connectors::opcua::SetupOptions::from_settings(&adapter_settings)?;
    options
        .apply(
            kyubi_connectors::opcua::OpcUaDevice::builder(&id, value("endpoint")?)
                .secured_strongest(true, &directory),
        )
        .build()
        .map_err(|error| error.to_string())?;
    Ok(ConnectionPreviewDraft {
        id,
        endpoint: value("endpoint")?,
        trust_directory: directory,
        adapter_settings,
    })
}
impl Drop for Backend {
    fn drop(&mut self) {
        self.cancel();
    }
}

fn file_digest(path: &Path) -> anyhow::Result<Option<String>> {
    match std::fs::read(path) {
        Ok(b) => Ok(Some(mapping_commit::digest_of(&b))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}
fn set_collection(draft: &mut MappingWorkspace, channels: &[SourceChannel]) -> anyhow::Result<()> {
    draft.select_filtered(&ReviewFilter::default());
    draft.collect_selected(false);
    draft.clear_selection();
    for channel in channels {
        draft.select(SignalKey::of(channel), true)?;
    }
    draft.collect_selected(true);
    draft.clear_selection();
    Ok(())
}

async fn discover(
    config: &Path,
    id: &DeviceId,
    old: Option<MappingWorkspace>,
    collection: Collection,
) -> anyhow::Result<Discovery> {
    let channels = load_for_edit(config)?;
    let config_digest = mapping_commit::digest_of(config_text(config)?.as_bytes());
    let mut collection = collection;
    let old = match old {
        Some(draft) => Some(draft),
        None => {
            let connection = crate::browse::find(&channels.opcua, id.as_str())?;
            let empty = kyubi_connectors::opcua::BrowseReport {
                root: connection.browse.root.clone(),
                variables: Vec::new(),
                nodes_found: 0,
                limits_reached: vec![kyubi_connectors::opcua::LimitReached::Nodes],
                skipped: Vec::new(),
            };
            Some(
                merge_discovery(
                    config,
                    id,
                    None,
                    &channels,
                    &empty,
                    &std::collections::HashMap::new(),
                    &mut collection,
                )?
                .draft,
            )
        }
    };
    if collection.config_digest != config_digest {
        return Err(anyhow!(
            "connection configuration changed before browse; previous draft unchanged"
        ));
    }
    let device = crate::browse::find(&channels.opcua, id.as_str())?;
    let edge = channels.edge_id(None)?;
    let (report, properties) = crate::browse::with_session(device, &edge, async |session| {
        let report = kyubi_connectors::opcua::browse(
            session,
            &device.browse,
            device.read_limits.browse_options(),
        )
        .await?;
        let nodes = report
            .variables
            .iter()
            .map(|v| v.node.clone())
            .collect::<Vec<_>>();
        let properties = kyubi_connectors::opcua::read_properties(
            session,
            &nodes,
            device.read_limits.browse_options(),
        )
        .await?;
        Ok((report, properties))
    })
    .await?;
    if mapping_commit::digest_of(config_text(config)?.as_bytes()) != config_digest {
        return Err(anyhow!(
            "connection configuration changed during browse; previous draft unchanged"
        ));
    }
    merge_discovery(
        config,
        id,
        old,
        &channels,
        &report,
        &properties,
        &mut collection,
    )
}

fn merge_discovery(
    config: &Path,
    id: &DeviceId,
    old: Option<MappingWorkspace>,
    channels: &Channels,
    report: &kyubi_connectors::opcua::BrowseReport,
    properties: &std::collections::HashMap<
        kyubi_connectors::opcua::NodeAddress,
        kyubi_connectors::opcua::EngineeringProperties,
    >,
    collection: &mut Collection,
) -> anyhow::Result<Discovery> {
    let store = crate::state::store(config);
    let lock = crate::mapping_export::lock_destination(&store)?;
    mapping_commit::reconcile(&store, &mut std::io::sink())?;
    let fresh = if old.is_none() {
        Some(validate_collection(
            config,
            &serde_json::to_vec(&capture(config, &store)?)?,
        )?)
    } else {
        None
    };
    let channels = fresh.as_ref().unwrap_or(channels);
    if old.is_none() {
        *collection = capture(config, &store)?;
    }
    let held = mapping_bundle::current(&store)?;
    let (existing, stored, base, original, desired, mut catalog, mut observed) =
        if let Some(draft) = old {
            (
                draft.review().snapshot().rows,
                draft.review().stored_rows().to_vec(),
                draft.base().clone(),
                draft.original_collection(),
                draft.collection(),
                draft.catalog(),
                draft
                    .catalog()
                    .iter()
                    .filter(|c| draft.was_discovered(&SignalKey::of(c)))
                    .map(SignalKey::of)
                    .collect::<BTreeSet<_>>(),
            )
        } else {
            let rows = match std::fs::read(&held.mapping) {
                Ok(b) => kyubi_mapping_csv::read_mapping(&b)?,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
                Err(e) => return Err(e.into()),
            };
            let stored = rows
                .iter()
                .filter(|r| MappingStatus::parse(&r.status) == Some(MappingStatus::Confirmed))
                .cloned()
                .collect();
            let original = sources(channels);
            let catalog = channels
                .mapping_catalog
                .clone()
                .unwrap_or_else(|| original.clone());
            (
                rows,
                stored,
                WorkspaceBase {
                    mapping: ExportMetadata {
                        base_digest: mapping_commit::head_digest(&store)?,
                        captured_at: crate::mapping_export::utc_text(std::time::SystemTime::now()),
                    },
                    collection_digest: collection_head(config, &store)?,
                },
                original.clone(),
                original,
                catalog,
                BTreeSet::new(),
            )
        };
    // Drop only untouched placeholders for this connection so live metadata
    // receives the normal suggestion pipeline. Never replace engineer edits.
    let mut existing = existing;
    existing.retain(|r| {
        !(r.device == id.as_str()
            && r.reason == "Configured source; not browsed"
            && r.site.is_empty()
            && r.area.is_empty()
            && r.unit.is_empty()
            && r.equipment.is_empty()
            && r.signal.is_empty()
            && r.status == "suggested")
    });
    let rules = crate::mapping_export::read_stored_rules(&held.rules)?;
    let mut rows = crate::mapping_export::workspace_rows(
        channels,
        id.as_str(),
        report,
        properties,
        existing,
        &rules,
    );
    observed.retain(|key| &key.device != id);
    let doc = collection
        .devices
        .iter_mut()
        .find(|d| d.id == id.as_str())
        .ok_or_else(|| anyhow!("connection no longer configured"))?;
    for variable in &report.variables {
        let source = SourceChannel {
            device: id.clone(),
            protocol: Protocol::OpcUa,
            address: ChannelAddress::new(variable.node.to_string())?,
            encoding: variable.suggested,
        };
        let key = SignalKey::of(&source);
        if let Some(previous) = catalog.iter().find(|c| SignalKey::of(c) == key) {
            if previous != &source {
                return Err(anyhow!(
                    "source encoding changed at {}; resolve its configured encoding before refresh",
                    source.address
                ));
            }
        } else {
            catalog.push(source.clone());
        }
        observed.insert(key);
        if !doc
            .channels
            .iter()
            .any(|c| c.node == source.address.as_str())
        {
            doc.channels.push(Channel {
                node: source.address.to_string(),
                encoding: source.encoding.name().into(),
                enabled: false,
                sampling_interval_ms: None,
                queue_size: None,
            });
        }
    }
    // Opaque/unreadable variables are retained as explicit disabled catalog
    // entries. The standard suggestion path supplies their reason/No status.
    for row in &rows {
        if row.device == id.as_str()
            && !catalog
                .iter()
                .any(|c| c.device.as_str() == row.device && c.address.as_str() == row.address)
        {
            let node: kyubi_connectors::opcua::NodeAddress = row.address.parse()?;
            let source = SourceChannel {
                device: id.clone(),
                protocol: Protocol::OpcUa,
                address: ChannelAddress::new(node.to_string())?,
                encoding: kyubi_core::PayloadEncoding::OpcUaBinary,
            };
            if !doc
                .channels
                .iter()
                .any(|c| c.node == source.address.as_str())
            {
                doc.channels.push(Channel {
                    node: source.address.to_string(),
                    encoding: source.encoding.name().into(),
                    enabled: false,
                    sampling_interval_ms: None,
                    queue_size: None,
                });
            }
            catalog.push(source);
        }
    }
    for c in &catalog {
        if !rows
            .iter()
            .any(|r| r.device == c.device.as_str() && r.address == c.address.as_str())
        {
            rows.push(RawMappingRow {
                row: rows.len() + 2,
                device: c.device.to_string(),
                address: c.address.to_string(),
                status: "suggested".into(),
                reason: "Configured source; not browsed".into(),
                ..Default::default()
            });
        }
    }
    let mut draft = MappingWorkspace::new(
        ReviewSession::new(
            rows,
            stored,
            MappingSchema::current().for_standards(&channels.standards),
        ),
        catalog,
        original,
        base,
    )?;
    set_collection(&mut draft, &desired)?;
    draft.set_discovered(observed)?;
    drop(lock);
    Ok(Discovery {
        draft,
        collection: collection.clone(),
        notice: format!(
            "Metadata snapshot: {} variables; {} unreadable; limits: {:?}. No live readings. New signals are not collected until enabled.",
            report.variables.len(),
            report.skipped.len(),
            report.limits_reached
        ),
    })
}

async fn browse_bounded<T>(
    cancel: CancellationToken,
    bound: Duration,
    work: impl std::future::Future<Output = anyhow::Result<T>>,
) -> anyhow::Result<T> {
    tokio::select! {
        biased;
        _=cancel.cancelled()=>Err(anyhow!("Browse cancelled")),
        result=tokio::time::timeout(bound,work)=>result.map_err(|_|anyhow!("Browse exceeded {:?}; previous draft unchanged",bound))?,
    }
}

struct WorkerAlive(Arc<AtomicBool>);
impl Drop for WorkerAlive {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

/// Export the retained workspace, never an implicit current-state rebase.
pub(crate) fn export_book(config: &Path, out: &Path) -> anyhow::Result<()> {
    let mut backend = Backend::new(config, None)?;
    let load = backend
        .resume_inner()?
        .ok_or_else(|| anyhow!("no retained workspace; browse and save in workspace open first"))?;
    let context = std::fs::read_to_string(&backend.path)?;
    let mut choices = Vec::new();
    for c in load.workspace.catalog() {
        choices.push(kyubi_mapping_xlsx::workspace::CollectionChoice {
            device: c.device.to_string(),
            address: c.address.to_string(),
            enabled: load.workspace.is_collected(&SignalKey::of(&c)),
        });
    }
    let data = kyubi_mapping_xlsx::WorkbookData {
        export: Some(load.workspace.base().mapping.clone()),
        rows: load.workspace.review().snapshot().rows,
        workspace: Some(kyubi_mapping_xlsx::workspace::WorkspaceBook {
            collection_base: load.workspace.base().collection_digest.clone(),
            draft_digest: mapping_commit::digest_of(context.as_bytes()),
            context,
            collection: choices,
        }),
        ..Default::default()
    };
    let channels = load_for_edit(config)?;
    let bytes = kyubi_mapping_xlsx::write_workbook_with_policy(
        &MappingSchema::current().for_standards(&channels.standards),
        &data,
        &crate::ontology::allowed_values(channels.ontology.as_deref()),
        crate::settings::presentation(config)?,
    )?;
    let _lock = crate::mapping_export::lock_destination(out)?;
    crate::mapping_export::write_atomically(out, &bytes)?;
    println!(
        "Workspace workbook written. Edit mapping answers and independent Collection choices; close the TUI before importing."
    );
    Ok(())
}

/// Import only the exported workspace snapshot; compare both stored bases and
/// the exact retained-draft fingerprint before save/apply. Legacy workbooks keep
/// their existing mapping-only import path.
pub(crate) fn import_book(
    config: &Path,
    args: &crate::cli::WorkspaceBookImportArgs,
) -> anyhow::Result<()> {
    let mut backend = Backend::new(config, args.by.clone())?;
    let channels = load_for_edit(config)?;
    let data = kyubi_mapping_xlsx::read_workbook(
        &MappingSchema::current().for_standards(&channels.standards),
        &std::fs::read(&args.file)?,
    )?;
    let context = data.workspace.ok_or_else(|| {
        anyhow!(
            "legacy mapping-only workbook: use mapping import; no collection choices were imported"
        )
    })?;
    if backend.fingerprint.as_ref() != Some(&context.draft_digest)
        || mapping_commit::digest_of(context.context.as_bytes()) != context.draft_digest
    {
        return Err(anyhow!(
            "retained workspace changed since Excel export; re-export before importing; nothing overwritten"
        ));
    }
    let mut saved: Saved = serde_json::from_str(&context.context)?;
    let original = kyubi_mapping_csv::read_mapping(saved.mapping.as_bytes())?;
    let keys = |rows: &[RawMappingRow]| {
        rows.iter()
            .map(|r| (r.device.clone(), r.address.clone()))
            .collect::<BTreeSet<_>>()
    };
    if keys(&original) != keys(&data.rows) {
        return Err(anyhow!(
            "source rows were added/removed; use mapping No and Collection No instead"
        ));
    }
    let metadata = kyubi_mapping_csv::read_export_metadata(saved.mapping.as_bytes())?;
    if data.export != metadata || context.collection_base != saved.collection_base {
        return Err(anyhow!("workspace export context changed; re-export"));
    }
    if !data.rules.is_empty() {
        return Err(anyhow!(
            "workspace workbooks edit mapping and collection only; Site rules edits must use a mapping-only workbook"
        ));
    }
    for d in &mut saved.collection.devices {
        for c in &mut d.channels {
            let choice = context
                .collection
                .iter()
                .find(|r| r.device == d.id && r.address == c.node)
                .ok_or_else(|| anyhow!("collection source missing"))?;
            c.enabled = choice.enabled;
        }
    }
    saved.mapping = String::from_utf8(kyubi_mapping_csv::write_mapping_with_metadata(
        &MappingSchema::current(),
        &data.rows,
        metadata.as_ref(),
    )?)?;
    let load = backend.restore(saved)?;
    let preview = backend
        .preview(&load.workspace)
        .map_err(anyhow::Error::msg)?;
    println!("{preview}");
    if args.yes {
        let applied = backend.apply(&load.workspace).map_err(anyhow::Error::msg)?;
        println!("{}", applied.notice);
    } else if args.save {
        backend.save(&load.workspace).map_err(anyhow::Error::msg)?;
        println!("Excel edits retained; no revision activated. Reopen workspace open to continue.");
    } else {
        println!(
            "Preview only. --save retains edits for TUI; --yes applies the combined revision."
        );
    }
    Ok(())
}

#[cfg(test)]
#[path = "../tests/support/workspace_ui.rs"]
mod tests;
