//! Workspace I/O adapter: retained draft and one cancellable discovery worker.
use anyhow::anyhow;
use kyubi_collector::channels::Channels;
use kyubi_collector::workspace::*;
use kyubi_collector::{mapping_bundle, mapping_commit};
use kyubi_context::mapping_review::{ReviewFilter, ReviewSession};
use kyubi_context::mapping_rules::{MappingStatus, RawMappingRow};
use kyubi_context::mapping_workspace::{MappingWorkspace, SignalKey, WorkspaceBase};
use kyubi_core::SourceChannel;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use kyubi_context::mapping_revision::ExportMetadata;
use kyubi_context::mapping_workspace::{WorkspaceConnection, WorkspaceLoad};
use kyubi_context::ports::WorkspaceIo;
use kyubi_core::{ChannelAddress, DeviceId};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

const DRAFT: &str = "workspace-draft.json";
#[path = "workspace_discovery.rs"]
mod package_discovery;
#[path = "workspace_package_setup.rs"]
mod package_setup;

pub(crate) fn new_setup_adapters(
    config: &Path,
) -> anyhow::Result<Vec<kyubi_adapter_contract::connection_setup::SetupAdapter>> {
    package_setup::new_adapters(config)
}

pub(crate) fn prefill_setup(
    config: &Path,
    package: &kyubi_adapter_contract::adapter::InstalledAdapter,
    draft: kyubi_adapter_contract::connection_setup::SetupDraft,
) -> anyhow::Result<kyubi_adapter_contract::connection_setup::SetupDraft> {
    package_setup::prefill(config, package, draft)
}

pub(crate) struct Services {
    pub credentials: Arc<dyn kyubi_credentials::CredentialProvider>,
    pub browse: Arc<dyn kyubi_adapter_contract::adapter_capabilities::BrowseFactory>,
    pub setup: Arc<dyn kyubi_adapter_contract::adapter_capabilities::SetupFactory>,
}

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
    #[serde(default)]
    browse_evidence: package_discovery::Evidence,
}

struct Discovery {
    draft: MappingWorkspace,
    collection: Collection,
    notice: String,
    evidence: package_discovery::Evidence,
}

/// Production composition; no adapter types cross into the terminal crate.
struct Backend {
    setup_factory: Option<Arc<dyn kyubi_adapter_contract::adapter_capabilities::SetupFactory>>,
    credentials: Option<Arc<dyn kyubi_credentials::CredentialProvider>>,
    package_editing: Option<package_setup::Edit>,
    package_test_worker:
        Option<Receiver<Result<kyubi_adapter_contract::connection_setup::SetupReport, String>>>,
    browse_factory: Option<Arc<dyn kyubi_adapter_contract::adapter_capabilities::BrowseFactory>>,
    browse_evidence: package_discovery::Evidence,
    editing_settings: Option<EditingSettings>,
    policy: kyubi_adapter_contract::configuration::ConfigurationPolicy,
    setup_declarations: Result<kyubi_config::setup::DeclarationRegistry, String>,
    initial_setup: Option<kyubi_adapter_contract::connection_setup::SetupDraft>,
    config: PathBuf,
    storage: kyubi_core::WorkspaceStoragePaths,
    storage_worker: Option<Receiver<Result<String, String>>>,
    settings_worker:
        Option<Receiver<Result<kyubi_adapter_contract::configuration::SettingsView, String>>>,
    connection_worker: Option<Receiver<Result<String, String>>>,
    setup_action_worker:
        Option<Receiver<Result<kyubi_adapter_contract::connection_setup::SetupReport, String>>>,
    business_preview_worker: Option<Receiver<Result<crate::business_preview::Preview, String>>>,
    business_delivery_worker: Option<Receiver<Result<String, String>>>,
    business_delivery: Option<crate::business_preview::DeliveryPlan>,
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
    _lock: Option<kyubi_collector::files::DestinationLock>,
}

/// Open configured connections directly, resuming a retained draft if present.
pub(crate) fn open(
    ports: &crate::role::RolePorts,
    config: &Path,
    by: Option<String>,
    owners: &kyubi_core::KindOwners,
    build: impl FnOnce(
        kyubi_core::EdgeId,
        kyubi_adapter_contract::configuration::ConfigurationPolicy,
    ) -> anyhow::Result<Services>,
) -> anyhow::Result<()> {
    open_with_setup(ports, config, by, None, owners, build)
}
/// A candidate only preloads the common form; it does not connect or activate anything.
pub(crate) fn open_with_setup(
    ports: &crate::role::RolePorts,
    config: &Path,
    by: Option<String>,
    candidate: Option<&Path>,
    owners: &kyubi_core::KindOwners,
    build: impl FnOnce(
        kyubi_core::EdgeId,
        kyubi_adapter_contract::configuration::ConfigurationPolicy,
    ) -> anyhow::Result<Services>,
) -> anyhow::Result<()> {
    let terminal = ports.terminal()?;
    let appearance = kyubi_config::appearance::FileEdit::open(
        config.with_file_name("tui.toml"),
        kyubi_collector::settings::effective(config)?
            .runtime
            .runtime_input_max_bytes,
    )
    .map_err(anyhow::Error::msg)?;
    let mut backend = Backend::new(config, by)?;
    if let Some(edge) = load_for_edit(config)?.edge {
        let services = build(edge, backend.policy)?;
        backend.credentials = Some(services.credentials);
        backend.browse_factory = Some(services.browse);
        backend.setup_factory = Some(services.setup);
    }
    if let Some(file) = candidate {
        backend.initial_setup = Some(load_registered(
            config,
            file,
            backend
                .setup_declarations
                .as_ref()
                .map_err(|error| anyhow!("{error}"))?,
            backend.policy.runtime.runtime_input_max_bytes,
        )?);
    }
    let policy = backend.policy;
    let diagnostics = backend.diagnostics.clone();
    tracing::dispatcher::with_default(&diagnostics, || {
        terminal.workspace(crate::role::WorkspaceScreens {
            io: Box::new(backend),
            evidence: Box::new(
                crate::inspect::Backend::with_capacity(
                    config,
                    policy.runtime.inspect_index_capacity,
                    false,
                )
                .with_policy(policy.inspection)
                .with_owners(owners.clone()),
            ),
            business_evidence: Box::new(
                crate::inspect::Backend::with_capacity(
                    config,
                    policy.runtime.inspect_index_capacity,
                    true,
                )
                .with_policy(policy.inspection)
                .with_owners(owners.clone()),
            ),
            status: Box::new(kyubi_collector::operations::Backend {
                state: kyubi_collector::state::dir(config),
                max_bytes: policy.runtime.operations_max_bytes.get(),
            }),
            appearance: appearance.document,
            ui: policy.ui,
            inspection: policy.inspection,
            plain: !crate::style::enabled(crate::style::Stream::Out)
                || std::env::var_os("NO_COLOR").is_some(),
        })
    })
}

impl Backend {
    fn new(config: &Path, by: Option<String>) -> anyhow::Result<Self> {
        Self::construct(config, by, true)
    }
    fn construct(config: &Path, by: Option<String>, editable: bool) -> anyhow::Result<Self> {
        let channels = load_for_edit(config)?;
        let policy = kyubi_collector::settings::load(config)?.policy;
        let store = kyubi_collector::state::store(config);
        let folder = kyubi_collector::state::dir(config);
        if editable {
            std::fs::create_dir_all(&folder)?;
        }
        let path = folder.join(DRAFT);
        let lock = if editable {
            Some(kyubi_collector::files::lock_destination(&path)?)
        } else {
            None
        };
        let fingerprint = file_digest(&path)?;
        let diagnostics = if editable {
            let log = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(folder.join("workspace.log"))?;
            // The same never-failing, size-bounded output as the program's own (hole 57).
            let output = crate::output::Output::new(
                crate::output::Sink::File(log),
                &kyubi_adapter_contract::configuration::LoggingPolicy::default(),
            );
            tracing::Dispatch::new(
                tracing_subscriber::fmt()
                    .with_ansi(false)
                    .with_writer(move || output.writer())
                    .log_internal_errors(false)
                    .finish(),
            )
        } else {
            tracing::dispatcher::get_default(Clone::clone)
        };
        // Invalid metadata/budgets disable setup visibly, not the settings editor
        // needed to repair a reduced admission budget.
        let setup_declarations = registered(config, policy.runtime.runtime_input_max_bytes)
            .map_err(|error| error.to_string());
        Ok(Self {
            setup_factory: None,
            credentials: None,
            package_editing: None,
            package_test_worker: None,
            browse_factory: None,
            browse_evidence: BTreeMap::new(),
            setup_declarations,
            initial_setup: None,
            editing_settings: None,
            policy,
            config: config.to_owned(),
            storage: kyubi_core::WorkspaceStoragePaths {
                config: config.to_owned(),
                state: folder,
                wal: channels.log_dir(),
            },
            storage_worker: None,
            settings_worker: None,
            connection_worker: None,
            setup_action_worker: None,
            business_preview_worker: None,
            business_delivery_worker: None,
            business_delivery: None,
            diagnostics,
            by,
            connections: channels
                .installed
                .connections
                .iter()
                .map(|d| {
                    Ok(WorkspaceConnection {
                        id: DeviceId::new(&d.id)?,
                        description: format!("{} {}; configured, not live", d.adapter, d.version),
                    })
                })
                .collect::<anyhow::Result<_>>()?,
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
        doc.select_package_channels(&enabled)?;
        Ok(doc)
    }

    fn candidate(
        &self,
        draft: &MappingWorkspace,
    ) -> anyhow::Result<(
        Vec<u8>,
        kyubi_context::mapping_review::SerializedReview,
        kyubi_context::mapping_workspace::WorkspaceRevision,
    )> {
        let bytes = serde_json::to_vec_pretty(&self.doc_for(draft, false)?)?;
        let active = validate_collection(&self.config, &bytes)?;
        let revision = draft.prepare_context(&active.context)?;
        let actual: BTreeSet<_> = sources(&active).iter().map(SignalKey::of).collect();
        if actual != draft.collection().iter().map(SignalKey::of).collect() {
            return Err(anyhow!(
                "collection catalog no longer matches the draft; refresh discovery"
            ));
        }
        let serialized = kyubi_collector::mapping_history::serialize(
            draft.review(),
            Some(&draft.base().mapping),
        )
        .map_err(anyhow::Error::msg)?;
        let store = kyubi_collector::state::store(&self.config);
        mapping_commit::verify_active(&store)?;
        mapping_commit::check_base(
            draft.review().schema(),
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
        let saved: Saved = serde_json::from_slice(&kyubi_config::input::read_bounded(
            &self.path,
            self.policy.runtime.runtime_input_max_bytes,
        )?)?;
        self.restore(saved).map(Some)
    }

    fn restore(&mut self, mut saved: Saved) -> anyhow::Result<WorkspaceLoad> {
        let store = kyubi_collector::state::store(&self.config);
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
        let schema = validate_collection(&self.config, &serde_json::to_vec(&saved.collection)?)?
            .context
            .mapping_schema()?;
        let rows = kyubi_mapping_csv::read_mapping_with(&schema, saved.mapping.as_bytes())?;
        let metadata = kyubi_mapping_csv::read_export_metadata(saved.mapping.as_bytes())?
            .ok_or_else(|| anyhow!("retained draft has no mapping base"))?;
        let catalog = validate_collection(&self.config, &serde_json::to_vec(&saved.collection)?)?
            .mapping_catalog
            .unwrap_or_default();
        let original = sources(&validate_collection(
            &self.config,
            &serde_json::to_vec(&saved.original_collection)?,
        )?);
        let stored =
            kyubi_mapping_csv::read_mapping_with(&schema, saved.stored_mapping.as_bytes())?;
        let mut draft = MappingWorkspace::new(
            ReviewSession::new(rows, stored, schema),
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
        self.browse_evidence = saved.browse_evidence;
        Ok(WorkspaceLoad { saved:true,workspace:draft,notice:package_discovery::notice("Retained metadata snapshot; no live readings. Both original bases retained; stale apply will be refused.".into(), &self.browse_evidence)})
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
        let serialized = kyubi_collector::mapping_history::serialize(
            draft.review(),
            Some(&draft.base().mapping),
        )
        .map_err(anyhow::Error::msg)?;
        let saved = Saved {
            browse_evidence: self.browse_evidence.clone(),
            version: 1,
            mapping: String::from_utf8(serialized.draft)?,
            stored_mapping: String::from_utf8(kyubi_mapping_csv::write_mapping(
                draft.review().schema(),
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
        anyhow::ensure!(
            bytes.len() <= self.policy.runtime.runtime_input_max_bytes.get(),
            "Retained workspace exceeds runtime.runtime_input_max_bytes; previous draft unchanged"
        );
        kyubi_collector::files::save(&self.path, &bytes)?;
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

/// Rebase only an already-applied draft across empty additions or reviewed settings.
/// Saved engineer edits, mapping changes and nonempty collection changes refuse.
fn applied_draft_collection(config: &Path, saved: &Saved) -> anyhow::Result<Option<Collection>> {
    let store = kyubi_collector::state::store(config);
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
    let schema = kyubi_collector::workspace::load_for_edit(config)?
        .context
        .mapping_schema()?;
    if kyubi_mapping_csv::write_mapping(
        &schema,
        &kyubi_mapping_csv::read_mapping(&schema, saved.mapping.as_bytes())?,
    )? != kyubi_mapping_csv::write_mapping(
        &schema,
        &kyubi_mapping_csv::read_mapping(&schema, &current_mapping)?,
    )? {
        return Ok(None);
    }
    let current = capture(config, store)?;
    let mut previous = current.clone();
    previous.component_settings = saved.collection.component_settings.clone();
    fn restore_options(
        entries: &mut [kyubi_adapter_contract::adapter_source::WireChannel],
        old: &[kyubi_adapter_contract::adapter_source::WireChannel],
    ) {
        let options: BTreeMap<_, _> = old
            .iter()
            .map(|wire| {
                (
                    (&wire.protocol.namespace, &wire.address, &wire.encoding),
                    &wire.settings,
                )
            })
            .collect();
        for wire in entries {
            if let Some(prior) =
                options.get(&(&wire.protocol.namespace, &wire.address, &wire.encoding))
            {
                wire.settings = (*prior).clone();
            }
        }
    }
    if let (Some(current), Some(prior)) = (&mut previous.installed, &saved.collection.installed) {
        for connection in &mut current.connections {
            if let Some(old) = prior.connections.iter().find(|old| old.id == connection.id) {
                restore_options(&mut connection.channels, &old.channels);
            }
        }
    }
    for (id, entries) in &mut previous.source_catalog {
        if let Some(old) = saved.collection.source_catalog.get(id) {
            restore_options(entries, old);
        }
    }
    if serde_json::to_vec(&previous)? != serde_json::to_vec(&saved.collection)? {
        return Ok(None);
    }
    Ok(Some(current))
}
fn settings_candidate(
    config: &Path,
    editing: &EditingSettings,
    draft: &kyubi_adapter_contract::connection_setup::SetupDraft,
) -> anyhow::Result<(AdditionalConnection, Channels, String)> {
    prepare_settings_candidate(config, editing, draft, retained_connection_guard)
}

/// Refuses a settings change while a retained connection draft is not yet applied.
pub fn retained_connection_guard(config: &Path, store: &Path) -> anyhow::Result<Option<String>> {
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
        if self.connection_worker.is_some()
            || self.setup_action_worker.is_some()
            || self.package_test_worker.is_some()
        {
            return Err("Wait for the current setup operation to finish".into());
        }
        self.editing_settings = None;
        self.package_editing = None;
        Ok(())
    }
    fn edit_connection_settings(
        &mut self,
        connection: &DeviceId,
    ) -> Result<
        (
            kyubi_adapter_contract::connection_setup::SetupDraft,
            Vec<String>,
        ),
        String,
    > {
        self.reset_setup()?;
        if load_for_edit(&self.config)
            .map_err(|e| format!("{e:#}"))?
            .installed
            .connections
            .iter()
            .any(|source| source.id == connection.as_str())
        {
            let edit = package_setup::Edit::open(
                &self.config,
                connection,
                package_setup::Target::Connection,
                self.by.as_deref(),
                self.policy,
            )
            .map_err(|e| format!("{e:#}"))?;
            let draft = edit.opening.clone();
            self.package_editing = Some(edit);
            return Ok((draft, Vec::new()));
        }
        Err("Unknown installed connection".into())
    }
    fn edit_source_settings(
        &mut self,
        source: &SignalKey,
    ) -> Result<kyubi_adapter_contract::connection_setup::SettingsEditor, String> {
        self.reset_setup()?;
        if load_for_edit(&self.config)
            .map_err(|e| format!("{e:#}"))?
            .installed
            .connections
            .iter()
            .any(|item| item.id == source.device.as_str())
        {
            let edit = package_setup::Edit::open(
                &self.config,
                &source.device,
                package_setup::Target::Channel(source.clone()),
                self.by.as_deref(),
                self.policy,
            )
            .map_err(|e| format!("{e:#}"))?;
            let editor = kyubi_adapter_contract::connection_setup::SettingsEditor {
                adapter: edit.schema.clone(),
                draft: edit.opening.clone(),
                context: edit.report(),
            };
            self.package_editing = Some(edit);
            return Ok(editor);
        }
        Err("Unknown installed source".into())
    }
    fn setup_adapters(
        &self,
    ) -> Result<Vec<kyubi_adapter_contract::connection_setup::SetupAdapter>, String> {
        if let Some(edit) = &self.package_editing {
            return Ok(vec![edit.display_schema()]);
        }
        self.setup_declarations
            .as_ref()
            .map(|registry| registry.adapters())
            .map_err(Clone::clone)
    }
    fn component_settings(
        &self,
    ) -> Result<Vec<kyubi_adapter_contract::connection_setup::SetupAdapter>, String> {
        kyubi_collector::adapter_settings::component_settings(&self.config)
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
    ) -> Result<kyubi_adapter_contract::connection_setup::SettingsEditor, String> {
        self.reset_setup()?;
        if kyubi_collector::state::dir(&self.config) != self.storage.state {
            return Err("Workspace location changed; reopen Kyubi".into());
        }
        let (editing, editor) =
            component_edit(&self.config, owner).map_err(|error| format!("{error:#}"))?;
        self.editing_settings = Some(editing);
        Ok(editor)
    }
    fn take_setup_draft(&mut self) -> Option<kyubi_adapter_contract::connection_setup::SetupDraft> {
        self.initial_setup.take()
    }
    fn start_setup_test(
        &mut self,
        draft: &kyubi_adapter_contract::connection_setup::SetupDraft,
    ) -> Result<(), String> {
        if self.editing_settings.is_none()
            && self
                .package_editing
                .as_ref()
                .is_none_or(|edit| edit.is_new())
        {
            if self.setup_action_busy() {
                return Err("Wait for setup to finish".into());
            }
            self.package_editing = Some(
                package_setup::Edit::open_new(&self.config, draft, self.by.as_deref(), self.policy)
                    .map_err(|e| format!("{e:#}"))?,
            );
        }
        if let Some(edit) = &mut self.package_editing {
            if self.connection_worker.is_some()
                || self.setup_action_worker.is_some()
                || self.package_test_worker.is_some()
            {
                return Err("Wait for the current setup operation to finish".into());
            }
            edit.candidate(&self.config, draft)
                .map_err(|e| format!("{e:#}"))?;
            let factory = self.setup_factory.clone().ok_or(
                "Installed package Setup capability is unavailable; reopen this workspace",
            )?;
            let (config, captured, proposed) = (self.config.clone(), edit.clone(), draft.clone());
            self.package_test_worker =
                Some(start_probe("kyubi-package-settings-test", move || {
                    tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()?
                        .block_on(captured.test(&config, proposed, factory.as_ref()))
                })?);
            edit.tested = None;
            edit.pending = Some(draft.clone());
            return Ok(());
        }
        if let Some(editing) = &mut self.editing_settings {
            if self.connection_worker.is_some() || self.setup_action_worker.is_some() {
                return Err("Wait for the current setup operation to finish".into());
            }
            if let Some(file) = &editing.file {
                let file = file.clone();
                let owner = kyubi_collector::adapter_settings::component_owner(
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
                let registration =
                    kyubi_collector::adapter_settings::component_owner(&self.config, owner)
                        .map_err(|error| format!("{error:#}"))?;
                let config = self.config.clone();
                let diagnostics = self.diagnostics.clone();
                let credentials = self
                    .credentials
                    .clone()
                    .ok_or("Credential provider was not injected")?;
                self.connection_worker =
                    Some(start_probe("kyubi-component-settings-test", move || {
                        let _diagnostics = tracing::dispatcher::set_default(&diagnostics);
                        (registration.probe)(&config, &active, credentials.as_ref())
                            .map(|result| format!("{result}\n{summary}"))
                    })?);
                editing.tested = None;
                editing.pending = Some(draft.clone());
                return Ok(());
            }
            return Err("Missing component settings owner".into());
        }
        Err("Choose an installed adapter".into())
    }
    fn poll_setup_test(
        &mut self,
    ) -> Option<Result<kyubi_adapter_contract::connection_setup::SetupReport, String>> {
        if self.package_test_worker.is_some() {
            let result = poll_probe(&mut self.package_test_worker)?;
            if let Some(edit) = &mut self.package_editing {
                edit.tested = if result.is_ok() {
                    edit.pending.take()
                } else {
                    edit.pending = None;
                    None
                };
            }
            return Some(result);
        }
        if let Some(editing) = &mut self.editing_settings {
            let result = poll_probe(&mut self.connection_worker)?;
            let pending = editing.pending.take();
            editing.tested = result.is_ok().then_some(pending).flatten();
            return Some(result.map(|summary| {
                kyubi_adapter_contract::connection_setup::SetupReport {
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
        None
    }
    fn review_setup(
        &mut self,
        draft: &kyubi_adapter_contract::connection_setup::SetupDraft,
    ) -> Result<kyubi_adapter_contract::connection_setup::SetupReview, String> {
        if let Some(edit) = &self.package_editing {
            if edit.tested.as_ref() != Some(draft) || self.setup_action_worker.is_some() {
                return Err("Validate these exact settings before review".into());
            }
            if draft == &edit.opening {
                return Err("No settings changed; local preparation does not require a configuration revision".into());
            }
            let candidate = edit
                .candidate(&self.config, draft)
                .map_err(|e| format!("{e:#}"))?;
            let mut report = edit.report();
            report.summary = candidate.description;
            return Ok(kyubi_adapter_contract::connection_setup::SetupReview {
                digest: candidate.digest,
                report,
            });
        }
        if let Some(editing) = &self.editing_settings {
            if editing.tested.as_ref() != Some(draft) {
                return Err("Test these exact settings before review".into());
            }
            if let Some(file) = &editing.file {
                let owner = kyubi_collector::adapter_settings::component_owner(
                    &self.config,
                    editing.owner.as_deref().ok_or("Missing settings owner")?,
                )
                .map_err(|e| format!("{e:#}"))?
                .owner;
                let (_, digest) = file.review(owner.as_ref(), draft)?;
                return Ok(kyubi_adapter_contract::connection_setup::SetupReview {
                    digest,
                    report: kyubi_adapter_contract::connection_setup::SetupReport {
                        summary: "Review appearance changes".into(),
                        details: vec![
                            (
                                "Changes".into(),
                                owner
                                    .changes(&editing.opening, draft)
                                    .map_err(|error| error.to_string())?,
                            ),
                            ("Activation".into(), owner.activation().notice().into()),
                        ],
                    },
                });
            }
            let (candidate, _, summary) = settings_candidate(&self.config, editing, draft)
                .map_err(|error| format!("{error:#}"))?;
            return Ok(kyubi_adapter_contract::connection_setup::SetupReview {
                digest: candidate.digest,
                report: kyubi_adapter_contract::connection_setup::SetupReport {
                    summary: if editing.owner.is_some() {
                        "Review component settings"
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
        Err("Choose an installed adapter".into())
    }
    fn confirm_setup(
        &mut self,
        draft: &kyubi_adapter_contract::connection_setup::SetupDraft,
        digest: &str,
    ) -> Result<String, String> {
        if let Some(edit) = &self.package_editing {
            if edit.tested.as_ref() != Some(draft) || self.setup_action_worker.is_some() {
                return Err("Validate these exact settings before confirmation".into());
            }
            if draft == &edit.opening {
                return Err("No settings changed".into());
            }
            let candidate = edit
                .candidate(&self.config, draft)
                .map_err(|e| format!("{e:#}"))?;
            let result =
                commit_connection_change(&self.config, candidate, digest, self.by.as_deref())
                    .map_err(|e| format!("{e:#}"))?;
            self.collection = capture(&self.config, &kyubi_collector::state::store(&self.config))
                .map_err(|e| format!("Settings stored; reopen to refresh: {e:#}"))?;
            self.connections = self
                .collection
                .installed
                .as_ref()
                .into_iter()
                .flat_map(|sources| &sources.connections)
                .map(|source| {
                    Ok(WorkspaceConnection {
                        id: DeviceId::new(&source.id)?,
                        description: format!(
                            "{} {}; configured, not live",
                            source.adapter, source.version
                        ),
                    })
                })
                .collect::<anyhow::Result<_>>()
                .map_err(|e| e.to_string())?;
            self.package_editing = None;
            return Ok(format!("Settings stored. {result}"));
        }
        if let Some(editing) = &self.editing_settings {
            if editing.tested.as_ref() != Some(draft) {
                return Err("Test these exact settings before confirmation".into());
            }
            if let Some(file) = &editing.file {
                let owner = kyubi_collector::adapter_settings::component_owner(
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
        Err("Choose an installed adapter".into())
    }
    fn review_setup_action(
        &self,
        draft: &kyubi_adapter_contract::connection_setup::SetupDraft,
        action: &str,
    ) -> Result<kyubi_adapter_contract::connection_setup::SetupReview, String> {
        let fresh;
        let edit = if let Some(edit) = &self.package_editing {
            edit
        } else {
            fresh =
                package_setup::Edit::open_new(&self.config, draft, self.by.as_deref(), self.policy)
                    .map_err(|e| format!("{e:#}"))?;
            &fresh
        };
        {
            if self.package_test_worker.is_some() || self.setup_action_worker.is_some() {
                return Err("Wait for the current setup operation to finish".into());
            }
            let factory = self
                .setup_factory
                .as_ref()
                .ok_or("Package Setup capability is unavailable")?;
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|e| e.to_string())?
                .block_on(edit.preparation(
                    &self.config,
                    draft.clone(),
                    action.into(),
                    None,
                    factory.as_ref(),
                ))
                .map_err(|e| format!("{e:#}"))
        }
    }
    fn start_setup_action(
        &mut self,
        draft: &kyubi_adapter_contract::connection_setup::SetupDraft,
        action: &str,
        digest: &str,
    ) -> Result<(), String> {
        if self.package_editing.is_none() {
            self.package_editing = Some(
                package_setup::Edit::open_new(&self.config, draft, self.by.as_deref(), self.policy)
                    .map_err(|e| format!("{e:#}"))?,
            );
        }
        if let Some(edit) = &mut self.package_editing {
            if self.package_test_worker.is_some() || self.setup_action_worker.is_some() {
                return Err("Wait for the current setup operation to finish".into());
            }
            let factory = self
                .setup_factory
                .clone()
                .ok_or("Package Setup capability is unavailable")?;
            let (config, captured, draft, action, digest) = (
                self.config.clone(),
                edit.clone(),
                draft.clone(),
                action.to_owned(),
                digest.to_owned(),
            );
            self.setup_action_worker = Some(start_probe("kyubi-package-preparation", move || {
                tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()?
                    .block_on(captured.preparation(
                        &config,
                        draft,
                        action,
                        Some(digest),
                        factory.as_ref(),
                    ))
                    .map(|review| review.report)
            })?);
            edit.tested = None;
            return Ok(());
        }
        Err("Choose a package preparation action".into())
    }
    fn poll_setup_action(
        &mut self,
    ) -> Option<Result<kyubi_adapter_contract::connection_setup::SetupReport, String>> {
        poll_probe(&mut self.setup_action_worker)
    }
    fn start_settings(
        &mut self,
        edit: Option<kyubi_adapter_contract::configuration::SettingsEdit>,
    ) -> Result<(), String> {
        if self.settings_worker.is_some() {
            return Err("Settings operation in progress".into());
        }
        let config = self.config.clone();
        let by = self.by.clone();
        self.settings_worker = Some(start_probe("kyubi-settings", move || {
            let snapshot = match edit {
                Some(edit) => kyubi_collector::settings::update(
                    &config,
                    edit.expected,
                    &edit.name,
                    edit.value,
                    by.as_deref(),
                )?,
                None => kyubi_collector::settings::load(&config)?,
            };
            kyubi_collector::settings::view(snapshot)
        })?);
        Ok(())
    }
    fn poll_settings(
        &mut self,
    ) -> Option<Result<kyubi_adapter_contract::configuration::SettingsView, String>> {
        poll_probe(&mut self.settings_worker)
    }
    fn setup_action_busy(&self) -> bool {
        self.setup_action_worker.is_some()
            || self.settings_worker.is_some()
            || self.package_test_worker.is_some()
    }
    fn storage_paths(&self) -> Option<kyubi_core::WorkspaceStoragePaths> {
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
                    crate::business_preview::preview(&config)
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

    fn reference(
        &self,
        kind: kyubi_core::WorkspaceReferenceKind,
    ) -> Result<kyubi_core::WorkspaceReference, String> {
        use kyubi_core::WorkspaceReferenceKind::{Model, Ontology};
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
        let factory = self
            .browse_factory
            .clone()
            .ok_or("Set the collector identity and reopen to enable installed-package browsing")?;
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
        let evidence = self.browse_evidence.clone();
        let captured_policy = self.policy;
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
                        package_discovery::discover(
                            &config,
                            &device,
                            package_discovery::State {
                                draft,
                                collection,
                                evidence,
                            },
                            factory.as_ref(),
                            captured_policy,
                        ),
                    ));
                    runtime.shutdown_timeout(Duration::from_millis(
                        policy.discovery_shutdown_ms.get(),
                    ));
                    result
                })()
                .map_err(|e| format!("{e:#}"));
                drop(_alive);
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
            self.browse_evidence = result.evidence;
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
            &kyubi_collector::state::dir(&self.config).join("equipment-templates.json"),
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
        let pattern = kyubi_context::mapping_template::capture(draft, source, name)
            .map_err(|e| e.to_string())?;
        crate::equipment_templates::store(
            &kyubi_collector::state::dir(&self.config).join("equipment-templates.json"),
            pattern,
        )
        .map_err(|e| format!("{e:#}"))
    }
    fn propose_template(
        &self,
        draft: &MappingWorkspace,
        target: &SignalKey,
        name: &str,
    ) -> Result<kyubi_context::mapping_template::TemplateProposal, String> {
        let pattern = crate::equipment_templates::read(
            &kyubi_collector::state::dir(&self.config).join("equipment-templates.json"),
        )
        .map_err(|e| format!("{e:#}"))?
        .into_iter()
        .find(|p| p.name == name)
        .ok_or_else(|| "equipment pattern no longer exists".to_owned())?;
        kyubi_context::mapping_template::propose(draft, &pattern, target).map_err(|e| e.to_string())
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
            crate::commands::mapping_import::write_changes(
                &mut output,
                &kyubi_collector::state::store(&self.config),
                &serialized.changes,
            )?;
            for c in &revision.collection_changes.enabled {
                writeln!(output, "Collect + {}:{}", c.device, c.address)?;
            }
            for c in &revision.collection_changes.disabled {
                writeln!(output, "Collect - {}:{}", c.device, c.address)?;
            }
            let ontology =
                kyubi_collector::ontology::selected(load_for_edit(&self.config)?.ontology.as_ref());
            for warning in
                kyubi_context::mapping_ontology::check_ontology(&ontology, &revision.mapping.rows)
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
            admit_packages(&self.config, &channels, &decode(&collection)?)?;
            let change = serialized.change(
                kyubi_collector::mapping_history::who(self.by.as_deref())?,
                kyubi_collector::log_view::now(),
                DRAFT.into(),
            );
            let store = kyubi_collector::state::store(&self.config);
            mapping_commit::commit_inner(
                draft.review().schema(),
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
                    channels.context.mapping_schema()?,
                ),
                draft.catalog(),
                active,
                WorkspaceBase {
                    mapping: ExportMetadata {
                        base_digest: mapping_commit::head_digest(&store)?,
                        captured_at: kyubi_collector::log_view::utc_text(std::time::SystemTime::now()),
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
pub(crate) fn export_book(
    ports: &crate::role::RolePorts,
    config: &Path,
    out: &Path,
) -> anyhow::Result<()> {
    let mut backend = Backend::new(config, None)?;
    let load = backend
        .resume_inner()?
        .ok_or_else(|| anyhow!("no retained workspace; browse and save in workspace open first"))?;
    let context = std::fs::read_to_string(&backend.path)?;
    let mut choices = Vec::new();
    for c in load.workspace.catalog() {
        choices.push(kyubi_context::mapping_workbook::CollectionChoice {
            device: c.device.to_string(),
            address: c.address.to_string(),
            enabled: load.workspace.is_collected(&SignalKey::of(&c)),
        });
    }
    let data = kyubi_context::mapping_workbook::WorkbookData {
        export: Some(load.workspace.base().mapping.clone()),
        rows: load.workspace.review().snapshot().rows,
        workspace: Some(kyubi_context::mapping_workbook::WorkspaceBook {
            collection_base: load.workspace.base().collection_digest.clone(),
            draft_digest: mapping_commit::digest_of(context.as_bytes()),
            context,
            collection: choices,
        }),
        ..Default::default()
    };
    let channels = load_for_edit(config)?;
    let bytes = ports
        .format("xlsx")?
        .write(
            &channels.context.mapping_schema()?,
            &data,
            &kyubi_collector::ontology::allowed_values(channels.ontology.as_ref()),
            kyubi_collector::settings::presentation(config)?,
        )
        .map_err(anyhow::Error::from_boxed)?;
    let _lock = kyubi_collector::files::lock_destination(out)?;
    kyubi_collector::files::save(out, &bytes)?;
    println!(
        "Workspace workbook written. Edit mapping answers and independent Collection choices; close the TUI before importing."
    );
    Ok(())
}

/// Import only the exported workspace snapshot; compare both stored bases and
/// the exact retained-draft fingerprint before save/apply. Legacy workbooks keep
/// their existing mapping-only import path.
pub(crate) fn import_book(
    ports: &crate::role::RolePorts,
    config: &Path,
    args: &crate::cli::WorkspaceBookImportArgs,
) -> anyhow::Result<()> {
    let mut backend = Backend::new(config, args.by.clone())?;
    let channels = load_for_edit(config)?;
    // A workbook from outside: held and scanned before it is parsed (scan.rs).
    let bytes = crate::scan::outside_file(config, &args.file)?;
    let data = ports
        .format("xlsx")?
        .read(&channels.context.mapping_schema()?, &bytes)
        .map_err(anyhow::Error::from_boxed)?;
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
    let original = kyubi_mapping_csv::read_mapping(
        &channels.context.mapping_schema()?,
        saved.mapping.as_bytes(),
    )?;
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
            "workspace workbooks edit mapping and collection only; Pattern rules edits must use a mapping-only workbook"
        ));
    }
    saved.collection.select_package_channels(
        &context
            .collection
            .iter()
            .filter(|choice| choice.enabled)
            .map(|choice| {
                Ok(SignalKey {
                    device: DeviceId::new(&choice.device)?,
                    address: ChannelAddress::new(&choice.address)?,
                })
            })
            .collect::<anyhow::Result<BTreeSet<_>>>()?,
    )?;
    saved.mapping = String::from_utf8(kyubi_mapping_csv::write_mapping_with_metadata(
        &channels.context.mapping_schema()?,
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
#[path = "../../tests/support/workspace_package_setup.rs"]
mod package_setup_tests;
#[cfg(test)]
#[path = "../../tests/support/workspace_package_browse.rs"]
mod package_tests;

/// Registry is derived only from verified package versions and host-owned fields.
pub(crate) fn registered(
    config: &Path,
    limit: std::num::NonZeroUsize,
) -> anyhow::Result<kyubi_config::setup::DeclarationRegistry> {
    let adapters = new_setup_adapters(config)?;
    let declarations = adapters
        .into_iter()
        .map(|adapter| kyubi_config::setup::installed_declaration(adapter, limit))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(kyubi_config::setup::DeclarationRegistry::new(declarations)?)
}
pub(crate) fn load_registered(
    config: &Path,
    path: &Path,
    registry: &kyubi_config::setup::DeclarationRegistry,
    limit: std::num::NonZeroUsize,
) -> anyhow::Result<kyubi_adapter_contract::connection_setup::SetupDraft> {
    let bytes = kyubi_collector::adapter_settings::read(path, limit)?;
    if let Ok(draft) = registry.parse_draft(&bytes, limit) {
        return Ok(draft);
    }
    let mut choices = Vec::new();
    for package in kyubi_collector::adapter_settings::installed_packages(config)? {
        let declaration =
            kyubi_config::setup::installed_declaration(package.manifest.setup.clone(), limit)?;
        if let Ok(candidate) =
            kyubi_config::setup::DraftDocument::parse(&bytes, &declaration, limit)
        {
            choices.push(prefill_setup(config, &package, candidate.draft)?);
        }
    }
    anyhow::ensure!(
        choices.len() == 1,
        "Candidate must bind one installed package declaration; choose the exact version in Add connection when metadata is ambiguous"
    );
    choices
        .pop()
        .ok_or_else(|| anyhow!("Installed setup declaration is unavailable"))
}
