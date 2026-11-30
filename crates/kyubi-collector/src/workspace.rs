//! Durable workspace collection overlays and the composition boundary (ADR 0020).
//! Existing connection settings stay in the original configuration; reviewed
//! Package additions are kept with collection intent in immutable bundles.
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use anyhow::{Context as _, anyhow};
use kyubi_core::SourceChannel;

use serde::{Deserialize, Serialize};

use crate::channels::Channels;
use crate::{mapping_bundle, mapping_commit};

#[path = "workspace_catalog.rs"]
pub mod catalog;

/// One captured edit context and planner for read-settings transactions. The
/// terminal adapter supplies its retained-draft guard and network probing only.
pub struct EditingSettings {
    /// The file being edited, if the edit came from a file.
    pub file: Option<kyubi_config::appearance::FileEdit>,
    /// The component that owns the settings, if any.
    pub owner: Option<String>,
    pub(crate) store: PathBuf,
    /// The settings as opened.
    pub opening: kyubi_adapter_contract::connection_setup::SetupDraft,
    /// The digest the edit started from.
    pub base: String,
    /// The edited settings not yet tested.
    pub pending: Option<kyubi_adapter_contract::connection_setup::SetupDraft>,
    /// The edited settings as last tested.
    pub tested: Option<kyubi_adapter_contract::connection_setup::SetupDraft>,
}

/// Prepares a settings change as a reviewable candidate.
pub fn prepare_settings_candidate(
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
    let _revision = crate::files::lock_destination(&store)?;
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

/// Store one collection settings owner's `draft` as a reviewed revision, as `workspace settings
/// apply` does (the signed set-up Form's schema choice), under `retained_guard`. Returns false
/// when the configuration already holds it.
///
/// # Errors
/// The owner is unknown, the draft is refused, or the revision cannot be stored.
pub fn apply_settings(
    config: &Path,
    draft: &kyubi_adapter_contract::connection_setup::SetupDraft,
    retained_guard: impl FnOnce(&Path, &Path) -> anyhow::Result<Option<String>>,
    by: Option<&str>,
) -> anyhow::Result<bool> {
    let (editing, _) = component_edit(config, &draft.adapter)?;
    if &editing.opening == draft {
        return Ok(false);
    }
    let (candidate, _, _) = prepare_settings_candidate(config, &editing, draft, retained_guard)?;
    let digest = candidate.digest.clone();
    commit_connection_change(config, candidate, &digest, by)?;
    Ok(true)
}

/// Shared revision actions: UI and file workflows reuse the existing transaction.
pub struct AdditionalConnection {
    pub(crate) policy: kyubi_adapter_contract::configuration::ConfigurationPolicy,
    /// The evidence file the change writes beside the collection.
    pub evidence_name: &'static str,
    /// The mapping store.
    pub store: PathBuf,
    /// The digest a review approves.
    pub digest: String,
    /// The collection head the change was made against.
    pub collection_base: String,
    pub(crate) mapping_base: String,
    pub(crate) collection: Vec<u8>,
    pub(crate) mapping: Vec<u8>,
    pub(crate) rules: Option<Vec<u8>>,
    /// What the change does, in words.
    pub description: String,
}

/// Prepares adding or changing one connection in the collection.
pub fn connection_change(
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
/// Commits a prepared connection change.
pub fn commit_connection_change(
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
/// The collection: the configured sources and their channels, as stored.
pub struct Collection {
    /// The collection format version.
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

/// The configuration file's text.
pub fn config_text(config: &Path) -> anyhow::Result<String> {
    std::fs::read_to_string(config).with_context(|| format!("cannot read {}", config.display()))
}

/// Both active collection and external configuration are part of the CAS base.
pub fn collection_head(config: &Path, store: &Path) -> anyhow::Result<String> {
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

/// A collection from its stored bytes.
pub fn decode(bytes: &[u8]) -> anyhow::Result<Collection> {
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
        // Reading as a whole; each output alone, by its host (an output that cannot start is
        // held there and never stops loading the revision). Admitting a change checks the
        // outputs it changes (`admit_packages`).
        crate::output_checks::reading(installed)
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
            } else if source.enabled
                && source.resource != kyubi_adapter_contract::adapter::ResourceKind::Sink
            {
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

/// What a settings change changes, line by line.
pub fn settings_change_details(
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

/// The digest a settings review approves.
pub fn settings_review_digest(
    base: &str,
    collection: &[u8],
    mapping: &[u8],
) -> anyhow::Result<String> {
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
pub fn validate_collection(config: &Path, bytes: &[u8]) -> anyhow::Result<Channels> {
    validate_captured_collection(config, &config_text(config)?, bytes)
}

fn validate_captured_collection(
    config: &Path,
    text: &str,
    bytes: &[u8],
) -> anyhow::Result<Channels> {
    let doc = decode(bytes)?;
    let catalog = sources(&overlay(config, text, &doc, false)?);
    let mut active = overlay(config, text, &doc, true)?;
    active.mapping_catalog = Some(catalog);
    Ok(active)
}

/// Resolve channels from the captured configuration and the same bounded mapping bytes
/// the screen will parse. A named bundle must agree with its sealed provenance.
pub fn channels_for_mapping(
    config: &Path,
    text: &str,
    store: &Path,
    bundle: &mapping_bundle::Bundle,
    mapping: &[u8],
    limit: std::num::NonZeroUsize,
) -> anyhow::Result<(Channels, Option<String>)> {
    if bundle.mapping != store {
        let folder = bundle
            .mapping
            .parent()
            .context("mapping needs a bundle directory")?;
        let name = folder
            .file_name()
            .and_then(|n| n.to_str())
            .context("invalid mapping bundle")?;
        let optional = |path: &Path| match kyubi_fs::read_bounded(path, limit) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        };
        let collection = optional(&folder.join("collection.json"))?;
        let revision = if let Some(bytes) = &collection {
            let rules = optional(&bundle.rules)?;
            Some(kyubi_config::workspace_snapshot::revision_digest(
                mapping,
                rules.as_deref(),
                bytes,
            ))
        } else {
            None
        };
        mapping_commit::verify_captured(
            store,
            name,
            &mapping_commit::digest_of(mapping),
            revision.as_deref(),
        )?;
        if let Some(collection) = collection {
            return Ok((
                validate_captured_collection(config, text, &collection)?,
                revision,
            ));
        }
    }
    let mut channels = Channels::parse(text)?;
    channels.load_context(config)?;
    Ok((channels, None))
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
pub fn load_for_edit(config: &Path) -> anyhow::Result<Channels> {
    let store = crate::state::store(config);
    if mapping_bundle::read_marker(&store)?.is_some() {
        if let Some(parent) = store.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let _lock = crate::files::lock_destination(&store)?;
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

/// The collection as stored beside the configuration.
pub fn capture(config: &Path, store: &Path) -> anyhow::Result<Collection> {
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

/// What carrying a site's saved settings at start did ([`carry_settings`]).
#[derive(Debug, Default)]
pub struct Carried {
    /// The recorded upgrade revision's description; `None` when nothing needed carrying.
    pub revision: Option<String>,
    /// Each connection whose saved settings did not carry, with why: it is left as saved, the
    /// rest carry without it, and its output is held with this reason
    /// (`output_checks::output`).
    pub refused: Vec<(String, String)>,
}

/// One connection carried along its package's declared upgrade path: first by the package it
/// is pinned to (same version, other bytes), then by each installed later version that names
/// the version it is at in `upgrades_from`, one step at a time (the latest such version each
/// step), re-pinned to the last. What changed, in words; `None` when nothing did.
fn carry_one(
    connection: &mut kyubi_adapter_contract::installed_sources::InstalledConnection,
    packages: &[kyubi_adapter_contract::adapter::InstalledAdapter],
) -> Result<Option<String>, String> {
    use kyubi_adapter_contract::{adapter::EntryPoint, adapter_versions::compare_versions};
    let mut settings = connection.settings.clone();
    let mut said = Vec::new();
    let pinned = packages
        .iter()
        .filter(|p| p.manifest.id == connection.adapter && p.manifest.version == connection.version)
        .min_by_key(|p| p.digest != connection.digest);
    if let Some(pinned) = pinned
        && let Some((carried, words)) = pinned
            .manifest
            .compatibility
            .carry(&pinned.manifest.setup, &settings)?
    {
        settings = carried;
        said.extend(words);
    }
    let mut at = connection.version.clone();
    let mut moved = None;
    let mut walked = std::collections::BTreeSet::from([at.clone()]);
    loop {
        let next = packages
            .iter()
            .filter(|p| {
                p.manifest.id == connection.adapter
                    && !walked.contains(&p.manifest.version)
                    && p.manifest.compatibility.upgrades_from.contains(&at)
            })
            .max_by(|a, b| {
                compare_versions(&a.manifest.version, &b.manifest.version)
                    .unwrap_or_else(|| a.manifest.version.cmp(&b.manifest.version))
                    .then_with(|| a.digest.cmp(&b.digest))
            });
        let Some(next) = next else { break };
        if let Some((carried, words)) = next
            .manifest
            .compatibility
            .carry(&next.manifest.setup, &settings)?
        {
            settings = carried;
            said.extend(words);
        }
        said.push(format!(
            "{} {at} is now {}",
            connection.adapter, next.manifest.version
        ));
        at.clone_from(&next.manifest.version);
        walked.insert(at.clone());
        moved = Some(next);
    }
    if let Some(next) = moved {
        let runtime = match &next.manifest.entry {
            EntryPoint::Runtime { runtime, .. } => Some(runtime),
            EntryPoint::Native { .. } => None,
        };
        if runtime != connection.runtime.as_ref() {
            return Err(format!(
                "{} {} runs on {}, which this connection does not name",
                connection.adapter,
                next.manifest.version,
                runtime.map_or("its own program", String::as_str)
            ));
        }
        connection.version.clone_from(&next.manifest.version);
        connection.digest.clone_from(&next.digest);
    }
    if said.is_empty() {
        return Ok(None);
    }
    connection.settings = settings;
    Ok(Some(said.join("; ")))
}

/// An upgrade keeps a site's saved settings: a connection whose package now names a saved
/// setting otherwise (the contract's renames, and the package's own `carries`), or whose
/// package's later installed version declares it upgrades the pinned one (`upgrades_from`), is
/// rewritten once, re-pinned along that path, as one recorded revision by `upgrade` whose
/// parent is the one it replaces and whose description names each old setting and value and
/// each version step. The reader never takes an old name. A connection that does not carry (a
/// saved value its package does not carry, named) is left as saved and listed in
/// [`Carried::refused`]; the others carry without it.
///
/// # Errors
/// The collection, settings or installed packages do not read, or the revision cannot be
/// committed.
pub fn carry_settings(config: &Path) -> anyhow::Result<Carried> {
    use kyubi_adapter_contract::adapter::PackageRepository as _;
    let store = crate::state::store(config);
    let mut out = Carried::default();
    if mapping_bundle::read_collection(&store)?.is_none() {
        return Ok(out);
    }
    let mut collection = capture(config, &store)?;
    let Some(installed) = collection.installed.as_mut() else {
        return Ok(out);
    };
    let policy = crate::settings::effective(config)?;
    let packages = kyubi_config::packages::DirectoryPackages::in_state(
        &crate::state::dir(config),
        policy.packages,
    )
    .map_err(anyhow::Error::msg)?
    .installed()
    .map_err(anyhow::Error::msg)?;
    let mut said = Vec::new();
    for connection in &mut installed.connections {
        match carry_one(connection, &packages) {
            Ok(None) => {}
            Ok(Some(words)) => said.push(format!("{}: {words}", connection.id)),
            Err(why) => out.refused.push((connection.id.clone(), why)),
        }
    }
    if said.is_empty() {
        return Ok(out);
    }
    let description = format!("upgrade carried saved settings: {}", said.join("; "));
    let candidate = connection_change(config, &store, collection, None, description)?;
    let digest = candidate.digest.clone();
    out.revision = Some(commit_connection_change(
        config,
        candidate,
        &digest,
        Some("upgrade"),
    )?);
    Ok(out)
}

/// Shared admission for file and workspace package settings proposals; no execution.
pub fn admit_packages(
    config: &Path,
    active: &Channels,
    collection: &Collection,
) -> anyhow::Result<()> {
    if !active.installed.connections.is_empty() || !active.installed.runtimes.is_empty() {
        use kyubi_adapter_contract::adapter::PackageRepository as _;
        let policy = crate::settings::effective(config)?;
        let state = crate::state::dir(config);
        // Reading and the outputs this change touches; an unchanged output that cannot start
        // is held by its host and never refuses this change.
        let checked = crate::output_checks::admitting(config, None)(&active.installed);
        checked
            .validate_readiness(policy.runtime.handover_timeout_ms)
            .map_err(anyhow::Error::msg)?;
        let repository =
            kyubi_config::packages::DirectoryPackages::in_state(&state, policy.packages)
                .map_err(anyhow::Error::msg)?;
        let packages = repository.installed().map_err(anyhow::Error::msg)?;
        policy
            .fault_controls
            .validate_sources(&checked)
            .map_err(anyhow::Error::msg)?;
        kyubi_integration::sources::validate(&checked, &packages, policy.admission)
            .map_err(anyhow::Error::msg)?;
        let catalog = collection.package_catalog(policy.admission.max_capacity)?;
        for source in &checked.connections {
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
            &checked,
            policy.packages,
            policy.packages.executable_bytes,
        )
        .map_err(anyhow::Error::msg)?;
    }
    Ok(())
}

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
/// What activating a component's settings needs (a restart or nothing).
pub fn component_activation_notice(config: &Path, id: &str) -> anyhow::Result<&'static str> {
    Ok(crate::adapter_settings::component_owner(config, id)?
        .owner
        .activation()
        .notice())
}
/// Edits one component's settings.
pub fn component_edit(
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
    let _revision = crate::files::lock_destination(&store)?;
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

/// A component's settings declaration.
pub fn component_declaration(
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
