//! Durable workspace collection overlays and the composition boundary (ADR 0020).
//! Existing connection settings stay in the original configuration; reviewed
//! Package additions are kept with collection intent in immutable bundles.
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use anyhow::{Context as _, anyhow};
use kyubi_context::mapping_review::{ReviewFilter, ReviewSession};
use kyubi_context::mapping_rules::{MappingStatus, RawMappingRow};
use kyubi_context::mapping_workspace::{MappingWorkspace, SignalKey, WorkspaceBase};
use kyubi_core::SourceChannel;

use serde::{Deserialize, Serialize};

use crate::channels::Channels;
use crate::{mapping_bundle, mapping_commit};

#[path = "workspace_catalog.rs"]
mod catalog;

// One captured edit context and planner for read-settings transactions. The
// terminal adapter supplies its retained-draft guard and network probing only.
struct EditingSettings {
    file: Option<kyubi_config::appearance::FileEdit>,
    owner: Option<String>,
    store: PathBuf,
    opening: kyubi_adapter_contract::connection_setup::SetupDraft,
    base: String,
    pending: Option<kyubi_adapter_contract::connection_setup::SetupDraft>,
    tested: Option<kyubi_adapter_contract::connection_setup::SetupDraft>,
}

fn prepare_settings_candidate(
    config: &Path,
    editing: &EditingSettings,
    draft: &kyubi_adapter_contract::connection_setup::SetupDraft,
    retained_guard: impl FnOnce(&Path, &Path) -> anyhow::Result<Option<String>>,
) -> anyhow::Result<(AdditionalConnection, Channels, String)> {
    Channels::load(config)?;
    anyhow::ensure!(
        crate::state::store(config) == editing.store,
        "Workspace location changed; reopen the settings editor"
    );
    let store = editing.store.clone();
    let _revision = crate::mapping_export::lock_destination(&store)?;
    mapping_commit::verify_active(&store)?;
    anyhow::ensure!(
        mapping_bundle::read_marker(&store)?.is_none(),
        "Resolve the pending revision before editing settings"
    );
    anyhow::ensure!(
        collection_head(config, &store)? == editing.base,
        "Connection configuration changed; reopen the settings editor"
    );
    let retained = retained_guard(config, &store)?;
    let mut collection = capture(config, &store)?;
    let summary = if let Some(owner_id) = &editing.owner {
        let registration = crate::adapter_settings::component_owner(config, owner_id)?;
        let document = toml::to_string(&connection_document(&config_text(config)?, &collection)?)?;
        let before = registration
            .owner
            .read(&document)
            .map_err(anyhow::Error::msg)?;
        let overlaid = registration
            .owner
            .overlay(&document, draft)
            .map_err(anyhow::Error::msg)?;
        let after = registration
            .owner
            .read(&overlaid)
            .map_err(anyhow::Error::msg)?;
        let details = registration
            .owner
            .changes(&before, &after)
            .map_err(anyhow::Error::msg)?;
        anyhow::ensure!(!details.is_empty(), "No settings changed");
        let base = registration
            .owner
            .read(&config_text(config)?)
            .map_err(anyhow::Error::msg)?;
        collection
            .component_settings
            .retain(|settings| &settings.adapter != owner_id);
        let inheritance = if after == base {
            "Restore the base configuration's settings; no component override remains"
        } else {
            collection.component_settings.push(after);
            "Reviewed component settings override the bound base configuration"
        };
        format!(
            "{}\n{details}\n{inheritance}",
            registration
                .owner
                .declaration()
                .map_err(anyhow::Error::msg)?
                .label
        )
    } else {
        anyhow::bail!("Missing component settings owner");
    };
    anyhow::ensure!(!summary.is_empty(), "No settings changed");
    let mut candidate = connection_change(config, &store, collection, retained, summary.clone())?;
    if editing.owner.is_some() {
        candidate.evidence_name = "component-settings.toml";
    }
    let active = validate_collection(config, &candidate.collection)?;
    Ok((candidate, active, summary))
}

// Shared revision actions: UI and file workflows reuse the existing transaction.
pub(crate) struct AdditionalConnection {
    policy: kyubi_adapter_contract::configuration::ConfigurationPolicy,
    evidence_name: &'static str,
    store: PathBuf,
    pub(crate) digest: String,
    pub(crate) collection_base: String,
    mapping_base: String,
    collection: Vec<u8>,
    mapping: Vec<u8>,
    rules: Option<Vec<u8>>,
    description: String,
}

pub(crate) fn connection_change(
    config: &Path,
    store: &Path,
    collection: Collection,
    retained: Option<String>,
    description: String,
) -> anyhow::Result<AdditionalConnection> {
    let collection = serde_json::to_vec_pretty(&collection)?;
    anyhow::ensure!(
        collection.len()
            <= crate::settings::effective(config)?
                .runtime
                .runtime_input_max_bytes
                .get(),
        "Reviewed collection plus submitted evidence exceeds the configured input budget; split the selection or raise its reviewed budget"
    );
    let active = validate_collection(config, &collection)?;
    let mapping_base = mapping_commit::head_digest(store)?;
    let mapping = if mapping_base == "none" {
        kyubi_mapping_csv::write_mapping(&active.context.mapping_schema()?, &[])?
    } else {
        std::fs::read(mapping_bundle::current(store)?.mapping)?
    };
    let rules = match std::fs::read(mapping_bundle::current(store)?.rules) {
        Ok(bytes) => Some(bytes),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => return Err(error.into()),
    };
    let collection_base = collection_head(config, store)?;
    let policy = crate::settings::effective(config)?;
    let digest = mapping_commit::digest_of(&serde_json::to_vec(&(
        &mapping_base,
        &collection_base,
        &collection,
        &rules,
        &retained,
        policy,
    ))?);
    Ok(AdditionalConnection {
        policy,
        evidence_name: "connection-proposal.toml",
        store: store.to_owned(),
        digest,
        mapping_base,
        collection_base,
        mapping,
        rules,
        collection,
        description,
    })
}
pub(crate) fn commit_connection_change(
    config: &Path,
    candidate: AdditionalConnection,
    expected: &str,
    by: Option<&str>,
) -> anyhow::Result<String> {
    if candidate.digest != expected {
        anyhow::bail!("Workspace configuration or proposal changed; review the connection again");
    }
    let store = &candidate.store;
    let active = validate_collection(config, &candidate.collection)?;
    let change = kyubi_context_contract::context_audit::MappingChange {
        by: crate::mapping_history::who(by)?,
        at: crate::log_view::now(),
        file: candidate.evidence_name.into(),
        added: 0,
        changed: 0,
        removed: 0,
        approved: Default::default(),
        provenance: None,
    };
    mapping_commit::commit_inner_checked(
        &active.context.mapping_schema()?,
        store,
        &candidate.mapping,
        candidate.rules.as_deref(),
        &active.edge_id(None)?,
        change,
        &candidate.mapping_base,
        Some(mapping_commit::CollectionCommit {
            config,
            expected: &candidate.collection_base,
            bytes: &candidate.collection,
        }),
        || {
            anyhow::ensure!(
                crate::settings::effective(config)? == candidate.policy,
                "Workspace policy changed; review the proposal again"
            );
            Ok(())
        },
    )?;
    Ok(candidate.description)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Collection {
    pub version: u32,
    /// Required package source configuration; native revision formats are retired.
    pub installed: Option<kyubi_adapter_contract::installed_sources::InstalledSources>,
    /// Retained package metadata, including addresses not selected for collection.
    /// Never passed to a running source as an implicit selection.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub source_catalog: BTreeMap<String, Vec<kyubi_adapter_contract::adapter_source::WireChannel>>,
    /// Binds non-channel adapter settings without copying credentials to a draft.
    pub config_digest: String,
    /// Credential-free requests supplied by registered configuration owners.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub component_settings: Vec<kyubi_adapter_contract::connection_setup::SetupDraft>,
}

fn config_text(config: &Path) -> anyhow::Result<String> {
    std::fs::read_to_string(config).with_context(|| format!("cannot read {}", config.display()))
}

/// Both active collection and external configuration are part of the CAS base.
pub(crate) fn collection_head(config: &Path, store: &Path) -> anyhow::Result<String> {
    let rules = match std::fs::read(mapping_bundle::current(store)?.rules) {
        Ok(bytes) => Some(bytes),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.into()),
    };
    let mut bytes = b"\x73elvedge-collection-base-v1\0".to_vec();
    for part in [
        Some(config_text(config)?.into_bytes()),
        mapping_bundle::read_collection(store)?,
        rules,
    ] {
        bytes.push(u8::from(part.is_some()));
        let part = part.unwrap_or_default();
        bytes.extend_from_slice(&(part.len() as u64).to_be_bytes());
        bytes.extend_from_slice(&part);
    }
    Ok(mapping_commit::digest_of(&bytes))
}

fn decode(bytes: &[u8]) -> anyhow::Result<Collection> {
    let collection: Collection =
        serde_json::from_slice(bytes).context("invalid collection JSON")?;
    if collection.version != 2 || collection.installed.is_none() {
        return Err(anyhow!(
            "unsupported collection version {}; refresh the workspace",
            collection.version
        ));
    }
    Ok(collection)
}

/// Preserve base connector settings, insert reviewed secured additions, then
/// rebuild channel lists. Every candidate uses the existing connector validator.
fn overlay(
    config: &Path,
    text: &str,
    collection: &Collection,
    enabled_only: bool,
) -> anyhow::Result<Channels> {
    let document = connection_document(text, collection)?;
    parse_collection_document(config, &document, collection, enabled_only)
}

/// Resolve settings without copying identity or credential fields into revisions.
fn connection_document(text: &str, collection: &Collection) -> anyhow::Result<toml::Value> {
    if collection.config_digest != mapping_commit::digest_of(text.as_bytes()) {
        return Err(anyhow!(
            "connection configuration changed; refresh and apply the workspace before run"
        ));
    }
    let mut document: toml::Value = toml::from_str(text).map_err(|_| {
        anyhow!("Invalid connection configuration; validate channels.toml and reopen")
    })?;
    let mut owners = BTreeSet::new();
    for requested in &collection.component_settings {
        anyhow::ensure!(
            owners.insert(&requested.adapter),
            "Duplicate component settings owner"
        );
        let registration = crate::adapter_settings::collection_settings()?
            .remove(&requested.adapter)
            .ok_or_else(|| anyhow!("Unknown collection settings owner"))?;
        let serialized = registration
            .owner
            .restore_saved(&toml::to_string(&document)?, requested)
            .map_err(anyhow::Error::msg)?;
        document = toml::from_str(&serialized)
            .map_err(|_| anyhow!("Component settings owner returned an invalid configuration"))?;
    }
    Ok(document)
}

fn parse_collection_document(
    config: &Path,
    document: &toml::Value,
    collection: &Collection,
    enabled_only: bool,
) -> anyhow::Result<Channels> {
    let mut channels = Channels::parse(&toml::to_string(document)?)?;
    channels.load_context(config)?;
    if let Some(installed) = &collection.installed {
        let policy = crate::settings::effective(config)?;
        installed
            .validate(policy.admission)
            .map_err(anyhow::Error::msg)?;
        channels.installed = installed.clone();
        channels.kokonoe = crate::kokonoe_config::destinations(installed);
        channels.installed_channels.clear();
        policy
            .fault_controls
            .validate_sources(installed)
            .map_err(anyhow::Error::msg)?;
        let catalog = collection.package_catalog(policy.admission.max_capacity)?;
        for source in &installed.connections {
            if !enabled_only {
                let device = kyubi_core::DeviceId::new(&source.id)?;
                for channel in &catalog[&source.id] {
                    channels
                        .installed_channels
                        .push(channel.source_channel(&device)?);
                }
            } else if source.enabled {
                channels.installed_channels.extend(
                    source
                        .validate(policy.admission)
                        .map_err(anyhow::Error::msg)?,
                );
            }
        }
    }
    Ok(channels)
}

/// Compare portable source/runtime snapshots without interpreting any adapter
/// option. Only field paths are rendered; opaque values and runtime arguments
/// remain in the exact candidate bound by the existing confirmation digest.
fn source_configuration_changes(
    before: &kyubi_adapter_contract::installed_sources::InstalledSources,
    after: &kyubi_adapter_contract::installed_sources::InstalledSources,
) -> anyhow::Result<Vec<(String, String)>> {
    fn paths(
        prefix: &str,
        before: &serde_json::Value,
        after: &serde_json::Value,
        changed: &mut Vec<String>,
    ) {
        if before == after {
            return;
        }
        if let (Some(before), Some(after)) = (before.as_object(), after.as_object()) {
            let keys: BTreeSet<_> = before.keys().chain(after.keys()).collect();
            for key in keys {
                let field = if prefix.is_empty() {
                    key.clone()
                } else {
                    format!("{prefix}.{key}")
                };
                match (before.get(key), after.get(key)) {
                    (Some(before), Some(after)) => paths(&field, before, after, changed),
                    _ => changed.push(field),
                }
            }
        } else {
            changed.push(prefix.to_owned());
        }
    }
    fn entries<T: Serialize>(values: &[T]) -> anyhow::Result<BTreeMap<String, serde_json::Value>> {
        let mut entries = BTreeMap::new();
        for value in values {
            let value = serde_json::to_value(value)?;
            let id = value
                .get("id")
                .and_then(serde_json::Value::as_str)
                .ok_or_else(|| anyhow!("Configuration entry has no stable identity"))?
                .to_owned();
            anyhow::ensure!(
                entries.insert(id, value).is_none(),
                "Duplicate configuration identity; repair the source catalogue before review"
            );
        }
        Ok(entries)
    }
    fn compare<T: Serialize>(
        kind: &str,
        before: &[T],
        after: &[T],
        changes: &mut Vec<(String, String)>,
    ) -> anyhow::Result<()> {
        let before = entries(before)?;
        let after = entries(after)?;
        let ids: BTreeSet<_> = before.keys().chain(after.keys()).collect();
        for id in ids {
            let summary = match (before.get(id), after.get(id)) {
                (Some(before), Some(after)) => {
                    let mut changed = Vec::new();
                    paths("", before, after, &mut changed);
                    if changed.is_empty() { continue; }
                    format!("Fields changed: {}. Review their exact values in the candidate; values are not reproduced here.", changed.join(", "))
                },
                (None, Some(_)) => "Added; review the exact package, settings, channels and execution ownership in the candidate.".into(),
                (Some(_), None) => "Removed from the desired catalogue; runtime activation remains separate.".into(),
                (None, None) => continue,
            };
            changes.push((format!("{kind} {id}"), summary));
        }
        Ok(())
    }
    let mut changes = Vec::new();
    compare(
        "Source",
        &before.connections,
        &after.connections,
        &mut changes,
    )?;
    compare("Runtime", &before.runtimes, &after.runtimes, &mut changes)?;
    Ok(changes)
}

fn settings_change_details(
    config: &Path,
    before: &Collection,
    after: &Collection,
) -> anyhow::Result<Vec<(String, String)>> {
    let base = Channels::load(config)?.installed;
    let mut changes = source_configuration_changes(
        before.installed.as_ref().unwrap_or(&base),
        after.installed.as_ref().unwrap_or(&base),
    )?;
    let owners: BTreeSet<_> = before
        .source_catalog
        .keys()
        .chain(after.source_catalog.keys())
        .collect();
    for owner in owners {
        if before.source_catalog.get(owner) != after.source_catalog.get(owner) {
            changes.push((format!("Catalogue {owner}"),
                "Retained address membership, representation or read options changed; exact values are bound by the settings review".into()));
        }
    }
    let before_components = &before.component_settings;
    let after_components = &after.component_settings;
    let text = config_text(config)?;
    let before = connection_document(&text, before)?;
    let after = connection_document(&text, after)?;
    let owners: BTreeSet<_> = before_components
        .iter()
        .chain(after_components.iter())
        .map(|settings| settings.adapter.as_str())
        .collect();
    for id in owners {
        let registration = crate::adapter_settings::component_owner(config, id)?;
        let prior = registration
            .owner
            .read(&toml::to_string(&before)?)
            .map_err(anyhow::Error::msg)?;
        let next = registration
            .owner
            .read(&toml::to_string(&after)?)
            .map_err(anyhow::Error::msg)?;
        let details = registration
            .owner
            .changes(&prior, &next)
            .map_err(anyhow::Error::msg)?;
        if !details.is_empty() {
            changes.push((
                registration
                    .owner
                    .declaration()
                    .map_err(anyhow::Error::msg)?
                    .label,
                details,
            ));
        }
    }
    Ok(changes)
}

fn settings_review_digest(base: &str, collection: &[u8], mapping: &[u8]) -> anyhow::Result<String> {
    Ok(mapping_commit::digest_of(&serde_json::to_vec(&(
        "kyubi-connection-settings-review-v1",
        base,
        collection,
        mapping,
    ))?))
}

/// The configured source channels.
pub fn sources(channels: &Channels) -> Vec<SourceChannel> {
    channels.installed_channels.clone()
}

/// Validates both enabled and disabled catalog entries; a bad disabled entry
/// must not lie dormant until a later enable operation.
pub(crate) fn validate_collection(config: &Path, bytes: &[u8]) -> anyhow::Result<Channels> {
    let doc = decode(bytes)?;
    let text = config_text(config)?;
    let catalog = sources(&overlay(config, &text, &doc, false)?);
    let mut active = overlay(config, &text, &doc, true)?;
    active.mapping_catalog = Some(catalog);
    Ok(active)
}

/// Loads the current overlay. run holds the common transaction lock through
/// startup, so mapping, collection, names and both Kokonoe faces pin one bundle.
pub fn load(config: &Path) -> anyhow::Result<Channels> {
    let store = crate::state::store(config);
    mapping_commit::verify_active(&store)?;
    match mapping_bundle::read_collection(&store)? {
        None => Channels::load(config),
        Some(bytes) => validate_collection(config, &bytes),
    }
}

/// Recover before loading for an edit command; read-only views never recover.
pub(crate) fn load_for_edit(config: &Path) -> anyhow::Result<Channels> {
    let store = crate::state::store(config);
    if mapping_bundle::read_marker(&store)?.is_some() {
        if let Some(parent) = store.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let _lock = crate::mapping_export::lock_destination(&store)?;
        mapping_commit::reconcile(&store, &mut std::io::stderr())?;
    }
    mapping_commit::verify_active(&store)?;
    // Editing validates the existing catalog against the current configuration.
    // Run still requires the exact applied digest. Retained drafts keep their
    // original bases and cannot silently rebase across a configuration change.
    if mapping_bundle::read_collection(&store)?.is_none() {
        return Channels::load(config);
    }
    validate_collection(config, &serde_json::to_vec(&capture(config, &store)?)?)
}

pub(crate) fn capture(config: &Path, store: &Path) -> anyhow::Result<Collection> {
    if let Some(bytes) = mapping_bundle::read_collection(store)? {
        let mut doc = decode(&bytes)?;
        doc.config_digest = mapping_commit::digest_of(config_text(config)?.as_bytes());
        return Ok(doc);
    }
    let channels = Channels::load(config)?;
    Ok(Collection {
        version: 2,
        installed: Some(channels.installed.clone()),
        source_catalog: channels
            .installed
            .connections
            .iter()
            .map(|source| (source.id.clone(), source.channels.clone()))
            .collect(),
        component_settings: Vec::new(),
        config_digest: mapping_commit::digest_of(config_text(config)?.as_bytes()),
    })
}

pub(crate) fn export(config: &Path, out: &Path) -> anyhow::Result<()> {
    // A malformed supplied configuration must never select the read fallback
    // directory for a write or lock operation.
    Channels::load(config)?;
    let store = crate::state::store(config);
    if let Some(parent) = store.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let _lock = crate::mapping_export::lock_destination(&store)?;
    mapping_commit::reconcile(&store, &mut std::io::stdout())?;
    mapping_commit::verify_active(&store)?;
    let bytes = serde_json::to_vec_pretty(&capture(config, &store)?)?;
    let _out_lock = crate::mapping_export::lock_destination(out)?;
    crate::mapping_export::write_atomically(out, &bytes)?;
    println!(
        "Mapping base: {}\nCollection base: {}",
        mapping_commit::head_digest(&store)?,
        collection_head(config, &store)?
    );
    Ok(())
}

/// Shared admission for file and workspace package settings proposals; no execution.
fn admit_packages(config: &Path, active: &Channels, collection: &Collection) -> anyhow::Result<()> {
    if !active.installed.connections.is_empty() || !active.installed.runtimes.is_empty() {
        use kyubi_adapter_contract::adapter::PackageRepository as _;
        let policy = crate::settings::effective(config)?;
        let state = crate::state::dir(config);
        active
            .installed
            .validate_readiness(policy.runtime.handover_timeout_ms)
            .map_err(anyhow::Error::msg)?;
        let repository =
            kyubi_config::packages::DirectoryPackages::in_state(&state, policy.packages)
                .map_err(anyhow::Error::msg)?;
        let packages = repository.installed().map_err(anyhow::Error::msg)?;
        policy
            .fault_controls
            .validate_sources(&active.installed)
            .map_err(anyhow::Error::msg)?;
        kyubi_integration::sources::validate(&active.installed, &packages, policy.admission)
            .map_err(anyhow::Error::msg)?;
        let catalog = collection.package_catalog(policy.admission.max_capacity)?;
        for source in &active.installed.connections {
            let package = packages
                .iter()
                .find(|package| {
                    package.manifest.id == source.adapter
                        && package.manifest.version == source.version
                        && package.digest == source.digest
                })
                .ok_or_else(|| anyhow!("Pinned catalogue owner is unavailable"))?;
            kyubi_integration::sources::validate_catalog_channels(package, &catalog[&source.id])
                .map_err(anyhow::Error::msg)?;
        }
        // Same exact artifact/runtime admission as connections review. Resolving
        // launches does not execute them or imply successful runtime activation.
        kyubi_config::installed_sources::resolve_all(
            &state,
            &active.installed,
            policy.packages,
            policy.packages.executable_bytes,
        )
        .map_err(anyhow::Error::msg)?;
    }
    Ok(())
}

/// Build one canonical candidate, preview it, and optionally atomically apply.
/// Reuses the shared revision transaction rather than another serializer.
pub(crate) fn apply(config: &Path, args: &crate::cli::WorkspaceApplyArgs) -> anyhow::Result<()> {
    Channels::load(config)?;
    let store = crate::state::store(config);
    if let Some(parent) = store.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let lock = crate::mapping_export::lock_destination(&store)?;
    mapping_commit::reconcile(&store, &mut std::io::stdout())?;
    mapping_commit::verify_active(&store)?;
    let collection = std::fs::read(&args.collection)?;
    let active = validate_collection(config, &collection)?;
    admit_packages(config, &active, &decode(&collection)?)?;
    let previous = load(config).or_else(|_| {
        // A refreshed connection file can be applied, but catalog/configuration
        // errors are still caught by candidate validation and the two-base CAS.
        match mapping_bundle::read_collection(&store)? {
            Some(bytes) => {
                let mut doc = decode(&bytes)?;
                doc.config_digest = mapping_commit::digest_of(config_text(config)?.as_bytes());
                validate_collection(config, &serde_json::to_vec(&doc)?)
            }
            None => Channels::load(config),
        }
    })?;
    let bytes = std::fs::read(&args.mapping)?;
    let metadata = kyubi_mapping_csv::read_export_metadata(&bytes)?
        .ok_or_else(|| anyhow!("workspace apply requires an exported mapping base; re-export"))?;
    let schema = active.context.mapping_schema()?;
    let mut rows = kyubi_mapping_csv::read_mapping_with(&schema, &bytes)?;
    let catalog = active.mapping_catalog.clone().unwrap_or_default();
    // Collection without a mapping decision is explicit, not silently dropped.
    for source in catalog.iter().chain(sources(&previous).iter()) {
        if !rows
            .iter()
            .any(|r| r.device == source.device.as_str() && r.address == source.address.as_str())
        {
            rows.push(RawMappingRow {
                row: rows.len() + 2,
                device: source.device.to_string(),
                address: source.address.to_string(),
                status: MappingStatus::Suggested.as_str().into(),
                ..Default::default()
            });
        }
    }
    let held = mapping_bundle::current(&store)?;
    let stored = match std::fs::read(&held.mapping) {
        Ok(b) => kyubi_mapping_csv::read_mapping_with(&schema, &b)?
            .into_iter()
            .filter(|r| MappingStatus::parse(&r.status) == Some(MappingStatus::Confirmed))
            .collect(),
        Err(e)
            if e.kind() == std::io::ErrorKind::NotFound
                && mapping_bundle::current_name(&store)?.is_none() =>
        {
            Vec::new()
        }
        Err(e) => return Err(e.into()),
    };
    let mut workspace = MappingWorkspace::new(
        ReviewSession::new(rows, stored, schema.clone()),
        catalog,
        sources(&previous),
        WorkspaceBase {
            mapping: metadata,
            collection_digest: args.collection_base.clone(),
        },
    )?;
    workspace.select_filtered(&ReviewFilter::default());
    workspace.collect_selected(false);
    workspace.clear_selection();
    for source in sources(&active) {
        workspace.select(SignalKey::of(&source), true)?;
    }
    workspace.collect_selected(true);
    let revision = workspace.prepare_context(&active.context)?;
    let prepared =
        crate::mapping_review::serialize(workspace.review(), None).map_err(anyhow::Error::msg)?;
    mapping_commit::check_base(
        &schema,
        &store,
        &revision.base.mapping.base_digest,
        &prepared.mapping,
    )?;
    if collection_head(config, &store)? != args.collection_base {
        return Err(anyhow!(
            "collection configuration changed; refresh the workspace"
        ));
    }
    println!(
        "Collection: {} enabled, {} disabled; {} total. Mapping: {} approved. Publication: {} eligible.",
        revision.collection_changes.enabled.len(),
        revision.collection_changes.disabled.len(),
        revision.collection.len(),
        revision.mapping.mapped,
        revision.publishable.len()
    );
    crate::mapping_import::write_changes(&mut std::io::stdout(), &store, &prepared.changes)?;
    for channel in &revision.collection_changes.enabled {
        println!("  Collect + {}:{}", channel.device, channel.address);
    }
    for channel in &revision.collection_changes.disabled {
        println!("  Collect - {}:{}", channel.device, channel.address);
    }
    let settings_changes =
        settings_change_details(config, &capture(config, &store)?, &decode(&collection)?)?;
    for (connection, summary) in &settings_changes {
        println!("Connection settings ~ {connection}\n{summary}");
    }
    let settings_digest = settings_review_digest(&args.collection_base, &collection, &bytes)?;
    if !settings_changes.is_empty() {
        println!("Settings review: {settings_digest}");
    }
    if !args.yes {
        println!(
            "Preview only. Pass --yes to store the revision; a running collector validates it before activation."
        );
        return Ok(());
    }
    anyhow::ensure!(
        settings_changes.is_empty()
            || args.settings_review.as_deref() == Some(settings_digest.as_str()),
        "Settings changed; preview the exact files and pass --settings-review with its digest"
    );
    let actor = crate::mapping_history::who(args.by.as_deref())?;
    let change = prepared.change(
        actor,
        crate::log_view::now(),
        args.mapping
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
    );
    let edge = active.edge_id(None)?;
    drop(lock);
    mapping_commit::commit_inner(
        &schema,
        &store,
        &prepared.mapping,
        None,
        &edge,
        change,
        &revision.base.mapping.base_digest,
        Some(mapping_commit::CollectionCommit {
            config,
            expected: &args.collection_base,
            bytes: &collection,
        }),
    )?;
    println!(
        "Workspace revision stored. A running collector validates mapping, collection and connection changes live; inspect runtime-status.json for the activation decision. Fixed edge/storage settings require restart."
    );
    Ok(())
}

#[path = "workspace_ui.rs"]
pub(crate) mod ui;

/// Capture restart-bound owner policies through their declared port, not identity switches.
pub(crate) fn restart_component_settings(
    config: &Path,
) -> anyhow::Result<
    std::collections::BTreeMap<String, kyubi_adapter_contract::connection_setup::SetupDraft>,
> {
    let store = crate::state::store(config);
    let collection = capture(config, &store)?;
    let document = toml::to_string(&connection_document(&config_text(config)?, &collection)?)?;
    crate::adapter_settings::component_settings(config)?
        .into_iter()
        .filter(|(_, registration)| {
            registration.owner.activation()
                == kyubi_adapter_contract::connection_setup::SettingsActivation::CollectorRestart
        })
        .map(|(id, registration)| {
            Ok((
                id,
                registration
                    .owner
                    .read(&document)
                    .map_err(anyhow::Error::msg)?,
            ))
        })
        .collect()
}
pub(crate) fn component_activation_notice(config: &Path, id: &str) -> anyhow::Result<&'static str> {
    Ok(crate::adapter_settings::component_owner(config, id)?
        .owner
        .activation()
        .notice())
}
fn component_edit(
    config: &Path,
    id: &str,
) -> anyhow::Result<(
    EditingSettings,
    kyubi_adapter_contract::connection_setup::SettingsEditor,
)> {
    Channels::load(config)?;
    let registration = crate::adapter_settings::component_owner(config, id)?;
    if let Some(name) = registration.file {
        let file = kyubi_config::appearance::FileEdit::open(
            config.with_file_name(name),
            crate::settings::effective(config)?
                .runtime
                .runtime_input_max_bytes,
        )
        .map_err(anyhow::Error::msg)?;
        let opening = registration
            .owner
            .read(&file.document)
            .map_err(anyhow::Error::msg)?;
        let adapter = registration
            .owner
            .declaration()
            .map_err(anyhow::Error::msg)?;
        let context = kyubi_adapter_contract::connection_setup::SetupReport {
            summary: "Workspace appearance".into(),
            details: vec![
                (
                    "Authority".into(),
                    config.with_file_name(name).display().to_string(),
                ),
                (
                    "Activation".into(),
                    registration.owner.activation().notice().into(),
                ),
            ],
        };
        return Ok((
            EditingSettings {
                base: file.revision.clone(),
                file: Some(file),
                owner: Some(id.into()),
                store: crate::state::store(config),
                opening: opening.clone(),
                pending: None,
                tested: None,
            },
            kyubi_adapter_contract::connection_setup::SettingsEditor {
                adapter,
                draft: opening,
                context,
            },
        ));
    }
    let store = crate::state::store(config);
    if let Some(parent) = store.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let _revision = crate::mapping_export::lock_destination(&store)?;
    mapping_commit::verify_active(&store)?;
    let collection = capture(config, &store)?;
    let document = toml::to_string(&connection_document(&config_text(config)?, &collection)?)?;
    let opening = registration
        .owner
        .read(&document)
        .map_err(anyhow::Error::msg)?;
    let adapter = registration
        .owner
        .declaration()
        .map_err(anyhow::Error::msg)?;
    adapter
        .validate_draft_details(&opening)
        .map_err(anyhow::Error::msg)?;
    let base = collection_head(config, &store)?;
    let context=kyubi_adapter_contract::connection_setup::SetupReport {summary:"Edit adapter operating settings".into(),details:vec![
        ("Owner".into(),adapter.label.clone()),
        ("Scope".into(),"Requested policy only; endpoints, credentials, trust, sources and mappings stay fixed".into()),
        ("Activation".into(),registration.owner.activation().notice().into())
    ]};
    Ok((
        EditingSettings {
            file: None,
            owner: Some(id.into()),
            store,
            opening: opening.clone(),
            base,
            pending: None,
            tested: None,
        },
        kyubi_adapter_contract::connection_setup::SettingsEditor {
            adapter,
            draft: opening,
            context,
        },
    ))
}

fn component_declaration(
    config: &Path,
    owner: &dyn kyubi_adapter_contract::connection_setup::ConfigurationSettingsOwner,
) -> anyhow::Result<kyubi_config::setup::Declaration> {
    let model = kyubi_adapter_contract::connection_setup::SetupDeclaration {
        format_version: kyubi_adapter_contract::connection_setup::DECLARATION_VERSION,
        adapter: owner.declaration().map_err(anyhow::Error::msg)?,
    };
    Ok(kyubi_config::setup::declaration_toml(
        toml::to_string(&model)?.as_bytes(),
        crate::settings::effective(config)?
            .runtime
            .runtime_input_max_bytes,
    )?)
}
/// File and terminal edits share capture, owner validation and the same revision transaction.
pub(crate) fn component_settings_command(
    config: &Path,
    command: &crate::cli::ComponentSettingsCommand,
) -> anyhow::Result<()> {
    use crate::cli::ComponentSettingsCommand;
    match command {
        ComponentSettingsCommand::List => {
            let mut table = crate::style::table(&["Implementation", "Configuration owner"]);
            for (id, registration) in crate::adapter_settings::component_settings(config)? {
                table.add_row([
                    id,
                    registration
                        .owner
                        .declaration()
                        .map_err(anyhow::Error::msg)?
                        .label,
                ]);
            }
            println!(
                "{table}\nConfiguration owners only. No package was installed and no connection was added."
            );
        }
        ComponentSettingsCommand::Export { owner, out } => {
            let (editing, editor) = component_edit(config, owner)?;
            let registration = crate::adapter_settings::component_owner(config, owner)?;
            let declaration = component_declaration(config, registration.owner.as_ref())?;
            let mut file = kyubi_config::setup::DraftDocument::new(&declaration)?;
            file.expected_revision = Some(editing.base);
            file.draft = editor.draft;
            let encoded = file.encode(
                crate::settings::effective(config)?
                    .runtime
                    .runtime_input_max_bytes,
            )?;
            crate::adapter_settings::write_new(out, &encoded)?;
            println!(
                "Exported current component policy with schema and workspace revision bindings. Edit, then preview with workspace settings apply. Nothing was activated."
            );
        }
        ComponentSettingsCommand::Apply { file, confirm, by } => {
            Channels::load(config)?;
            let budget = crate::settings::effective(config)?
                .runtime
                .runtime_input_max_bytes;
            let bytes = crate::adapter_settings::read(file, budget)?;
            let envelope: kyubi_config::setup::DraftDocument = toml::from_str(
                std::str::from_utf8(&bytes)
                    .map_err(|_| anyhow!("Component settings file must be UTF-8"))?,
            )
            .map_err(|_| anyhow!("Invalid component settings file schema"))?;
            let registration =
                crate::adapter_settings::component_owner(config, &envelope.draft.adapter)?;
            let declaration = component_declaration(config, registration.owner.as_ref())?;
            let file = kyubi_config::setup::DraftDocument::parse(&bytes, &declaration, budget)?;
            let (editing, _) = component_edit(config, &file.draft.adapter)?;
            anyhow::ensure!(
                file.expected_revision.as_deref() == Some(editing.base.as_str()),
                "Workspace configuration changed or revision binding is missing; export and review again"
            );
            if let Some(appearance) = &editing.file {
                let (_, candidate_review) = appearance
                    .review(registration.owner.as_ref(), &file.draft)
                    .map_err(anyhow::Error::msg)?;
                let details = registration
                    .owner
                    .changes(&editing.opening, &file.draft)
                    .map_err(anyhow::Error::msg)?;
                let review = mapping_commit::digest_of(&serde_json::to_vec(&(
                    "kyubi-component-settings-file-v1",
                    &bytes,
                    &candidate_review,
                ))?);
                println!("{details}\nSettings review: {review}");
                if let Some(expected) = confirm {
                    anyhow::ensure!(expected == &review, "Settings file changed; preview again");
                    appearance
                        .confirm(registration.owner.as_ref(), &file.draft, &candidate_review)
                        .map_err(anyhow::Error::msg)?;
                    println!("{}", registration.owner.activation().notice());
                } else {
                    println!(
                        "Preview only. Pass --confirm with the settings-review digest to save."
                    );
                }
                return Ok(());
            }
            let (candidate, _, details) = prepare_settings_candidate(
                config,
                &editing,
                &file.draft,
                ui::retained_connection_guard,
            )?;
            let review = mapping_commit::digest_of(&serde_json::to_vec(&(
                "kyubi-component-settings-file-v1",
                &bytes,
                &candidate.digest,
            ))?);
            println!("{details}\nSettings review: {review}");
            if let Some(expected) = confirm {
                anyhow::ensure!(
                    expected == &review,
                    "Settings file or workspace changed; preview these exact bytes again"
                );
                let digest = candidate.digest.clone();
                let activation = component_activation_notice(config, &file.draft.adapter)?;
                commit_connection_change(config, candidate, &digest, by.as_deref())?;
                println!("Component policy stored. {activation}");
            } else {
                println!(
                    "Preview only. Pass --confirm with the settings-review digest to store these exact requested bytes."
                );
            }
        }
    }
    Ok(())
}
