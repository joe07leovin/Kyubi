//! Durable workspace collection overlays and the composition boundary (ADR 0020).
//! Existing connection settings stay in the original configuration; reviewed
//! OPC UA additions are kept with collection intent in immutable bundles.
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use anyhow::{Context as _, anyhow};
use kyubi_core::mapping_review::{ReviewFilter, ReviewSession};
use kyubi_core::mapping_rules::{MappingStatus, RawMappingRow};
use kyubi_core::mapping_schema::MappingSchema;
use kyubi_core::mapping_workspace::{MappingWorkspace, SignalKey, WorkspaceBase};
use kyubi_core::{Isa95Segment, SourceChannel};
use serde::{Deserialize, Serialize};

use crate::channels::Channels;
use crate::{mapping_bundle, mapping_commit};

// One captured edit context and planner for read-settings transactions. The
// terminal adapter supplies its retained-draft guard and network probing only.
struct EditingSettings {
    file: Option<kyubi_config::appearance::FileEdit>,
    owner: Option<String>,
    source: Option<SignalKey>,
    store: PathBuf,
    opening: kyubi_core::connection_setup::SetupDraft,
    base: String,
    pending: Option<kyubi_core::connection_setup::SetupDraft>,
    tested: Option<kyubi_core::connection_setup::SetupDraft>,
}

fn source_entry_mut<'a>(
    collection: &'a mut Collection,
    source: &SignalKey,
) -> anyhow::Result<&'a mut Channel> {
    let device = collection
        .devices
        .iter_mut()
        .find(|device| device.id == source.device.as_str())
        .ok_or_else(|| anyhow!("Source connection is unavailable"))?;
    device.channels.iter_mut().find(|channel| channel.node.parse::<kyubi_connectors::opcua::NodeAddress>()
        .is_ok_and(|node| node.to_string() == source.address.as_str()))
        .ok_or_else(|| anyhow!("Source is not in the applied catalog; save/apply the catalog before editing read settings"))
}

fn prepare_settings_candidate(
    config: &Path,
    editing: &EditingSettings,
    draft: &kyubi_core::connection_setup::SetupDraft,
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
    } else if let Some(source) = &editing.source {
        let schema = declared_setup_schema(
            kyubi_connectors::opcua::SOURCE_SETUP_DECLARATION,
            crate::settings::effective(config)?
                .runtime
                .runtime_input_max_bytes,
        )
        .map_err(anyhow::Error::msg)?;
        schema
            .validate_draft_details(draft)
            .map_err(anyhow::Error::msg)?;
        let settings = kyubi_connectors::opcua::SourceReadSettings::from_settings(&draft.values)
            .map_err(anyhow::Error::msg)?;
        let channel = source_entry_mut(&mut collection, source)?;
        let before = source_read_settings(channel)?;
        channel.sampling_interval_ms = settings.sampling_interval_ms;
        channel.queue_size = settings.queue_size;
        let details = before
            .describe_changes(settings)
            .map_err(anyhow::Error::msg)?;
        anyhow::ensure!(!details.is_empty(), "No settings changed");
        format!("{} / {}\n{details}", source.device, source.address)
    } else {
        for key in ["id", "endpoint", "trust_directory"] {
            anyhow::ensure!(
                draft.values.get(key) == editing.opening.values.get(key),
                "Connection identity and trust cannot change in the settings editor"
            );
        }
        let schema = declared_setup_schema(
            kyubi_connectors::opcua::SETUP_DECLARATION,
            crate::settings::effective(config)?
                .runtime
                .runtime_input_max_bytes,
        )
        .map_err(anyhow::Error::msg)?;
        schema
            .validate_draft_details(draft)
            .map_err(anyhow::Error::msg)?;
        let values = draft
            .values
            .iter()
            .filter(|(key, _)| !matches!(key.as_str(), "id" | "endpoint" | "trust_directory"))
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();
        let options = kyubi_connectors::opcua::SetupOptions::from_settings(&values)
            .map_err(anyhow::Error::msg)?;
        let id = draft
            .values
            .get("id")
            .ok_or_else(|| anyhow!("Missing connection identity"))?;
        collection
            .opcua_settings
            .retain(|settings| &settings.id != id);
        collection.opcua_settings.push(OpcUaSettings {
            id: id.clone(),
            browse: options.browse.clone(),
            tuning: options.tuning.clone(),
        });
        kyubi_connectors::opcua::SetupOptions::describe_changes(
            &editing.opening.values,
            &draft.values,
        )
        .map_err(anyhow::Error::msg)?
    };
    anyhow::ensure!(!summary.is_empty(), "No settings changed");
    let mut candidate = connection_change(config, &store, collection, retained, summary.clone())?;
    if editing.owner.is_some() {
        candidate.evidence_name = "component-settings.toml";
    }
    let active = validate_collection(config, &candidate.collection)?;
    Ok((candidate, active, summary))
}

fn declared_setup_schema(
    declaration: &str,
    max_bytes: std::num::NonZeroUsize,
) -> Result<kyubi_core::connection_setup::SetupAdapter, String> {
    kyubi_config::setup::declaration_toml(declaration.as_bytes(), max_bytes)
        .map(|declaration| declaration.adapter().clone())
        .map_err(|error| error.to_string())
}

// Shared revision actions: UI and file workflows reuse the existing transaction.
pub(crate) struct AdditionalConnection {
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
    validate_collection(config, &collection)?;
    let mapping_base = mapping_commit::head_digest(store)?;
    let mapping = if mapping_base == "none" {
        kyubi_mapping_csv::write_mapping(&[])?
    } else {
        std::fs::read(mapping_bundle::current(store)?.mapping)?
    };
    let rules = match std::fs::read(mapping_bundle::current(store)?.rules) {
        Ok(bytes) => Some(bytes),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => return Err(error.into()),
    };
    let collection_base = collection_head(config, store)?;
    let digest = mapping_commit::digest_of(&serde_json::to_vec(&(
        &mapping_base,
        &collection_base,
        &collection,
        &rules,
        &retained,
    ))?);
    Ok(AdditionalConnection {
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
    let change = kyubi_core::MappingChange {
        by: crate::mapping_history::who(by)?,
        at: crate::log_view::now(),
        file: candidate.evidence_name.into(),
        added: 0,
        changed: 0,
        removed: 0,
        approved: Default::default(),
        provenance: None,
    };
    mapping_commit::commit_inner(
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
    )?;
    Ok(candidate.description)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Collection {
    pub version: u32,
    /// Version-two installed sources; absent preserves version-one bytes and meaning.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub installed: Option<kyubi_core::installed_sources::InstalledSources>,
    /// Binds non-channel adapter settings without copying credentials to a draft.
    pub config_digest: String,
    /// Credential-free requests supplied by registered configuration owners.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub component_settings: Vec<kyubi_core::connection_setup::SetupDraft>,
    pub devices: Vec<Device>,
    /// Reviewed OPC UA additions live with collection intent in the same bundle.
    /// Absent in older revisions; empty additions preserve their serialized shape.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub opcua_connections: Vec<OpcUaConnection>,
    /// Reviewed non-identity settings; absent historical revisions stay unchanged.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub opcua_settings: Vec<OpcUaSettings>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct OpcUaSettings {
    pub id: String,
    pub browse: kyubi_connectors::opcua::SetupBrowse,
    pub tuning: kyubi_connectors::opcua::SetupTuning,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct OpcUaConnection {
    pub id: String,
    pub endpoint: String,
    pub pki_dir: String,
    /// Absent historical entries retain their exact serialization and defaults.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub browse: Option<kyubi_connectors::opcua::SetupBrowse>,
    /// Absent historical tuning preserves its original serialized shape.
    #[serde(
        default,
        skip_serializing_if = "kyubi_connectors::opcua::SetupTuning::is_empty"
    )]
    pub tuning: kyubi_connectors::opcua::SetupTuning,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Device {
    pub id: String,
    pub channels: Vec<Channel>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Channel {
    pub node: String,
    pub encoding: String,
    /// Required: missing intent must never turn into an enabled default.
    pub enabled: bool,
    pub sampling_interval_ms: Option<u64>,
    pub queue_size: Option<u32>,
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
    if !matches!(collection.version, 1 | 2)
        || (collection.version == 1 && collection.installed.is_some())
        || (collection.version == 2 && collection.installed.is_none())
    {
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
    let mut document = connection_document(text, collection)?;
    overlay_channels(config, &mut document, collection, enabled_only)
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
    if !collection.opcua_connections.is_empty() {
        let opcua = document
            .as_table_mut()
            .ok_or_else(|| anyhow!("invalid configuration"))?
            .entry("opcua")
            .or_insert_with(|| toml::Value::Table(toml::Table::new()));
        let devices = opcua
            .as_table_mut()
            .ok_or_else(|| anyhow!("invalid OPC UA configuration"))?
            .entry("device")
            .or_insert_with(|| toml::Value::Array(Vec::new()))
            .as_array_mut()
            .ok_or_else(|| anyhow!("invalid OPC UA connections"))?;
        for connection in &collection.opcua_connections {
            if !Path::new(&connection.pki_dir).is_absolute() {
                return Err(anyhow!(
                    "additional connection needs an absolute PKI trust directory"
                ));
            }
            if devices.iter().any(|device| {
                device.get("id").and_then(toml::Value::as_str) == Some(connection.id.as_str())
            }) {
                return Err(anyhow!(
                    "connection ID already configured: {}",
                    connection.id
                ));
            }
            let mut device = toml::Table::new();
            device.insert("id".into(), toml::Value::String(connection.id.clone()));
            device.insert(
                "endpoint".into(),
                toml::Value::String(connection.endpoint.clone()),
            );
            device.insert(
                "pki_dir".into(),
                toml::Value::String(connection.pki_dir.clone()),
            );
            device.insert(
                "security".into(),
                toml::Value::Table(
                    [(
                        "mode".into(),
                        toml::Value::String("sign_and_encrypt".into()),
                    )]
                    .into_iter()
                    .collect(),
                ),
            );
            if let Some(browse) = &connection.browse {
                browse.validate().map_err(anyhow::Error::msg)?;
                device.insert("browse".into(), toml::Value::try_from(browse)?);
            }
            let tuning = toml::Value::try_from(&connection.tuning)?;
            device.extend(
                tuning
                    .as_table()
                    .ok_or_else(|| anyhow!("Invalid adapter tuning document"))?
                    .clone(),
            );
            devices.push(toml::Value::Table(device));
        }
    }
    let mut seen = BTreeSet::new();
    for settings in &collection.opcua_settings {
        anyhow::ensure!(seen.insert(&settings.id), "Duplicate connection settings");
        let device = document
            .get_mut("opcua")
            .and_then(|value| value.get_mut("device"))
            .and_then(toml::Value::as_array_mut)
            .and_then(|devices| {
                devices.iter_mut().find(|device| {
                    device.get("id").and_then(toml::Value::as_str) == Some(&settings.id)
                })
            })
            .and_then(toml::Value::as_table_mut)
            .ok_or_else(|| anyhow!("Settings reference an unavailable connection"))?;
        kyubi_connectors::opcua::SetupOptions {
            browse: settings.browse.clone(),
            tuning: settings.tuning.clone(),
        }
        .apply_to_document(device)
        .map_err(anyhow::Error::msg)?;
    }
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

fn overlay_channels(
    config: &Path,
    document: &mut toml::Value,
    collection: &Collection,
    enabled_only: bool,
) -> anyhow::Result<Channels> {
    let Some(devices) = document
        .get_mut("opcua")
        .and_then(|v| v.get_mut("device"))
        .and_then(toml::Value::as_array_mut)
    else {
        anyhow::ensure!(
            collection.devices.is_empty(),
            "Collection references unconfigured sources; reopen and review"
        );
        return parse_collection_document(config, document, collection, enabled_only);
    };
    let mut requested = BTreeMap::new();
    for device in &collection.devices {
        if requested
            .insert(device.id.as_str(), &device.channels)
            .is_some()
        {
            return Err(anyhow!("duplicate collection connection {}", device.id));
        }
    }
    for device in devices {
        let id = device
            .get("id")
            .and_then(toml::Value::as_str)
            .ok_or_else(|| anyhow!("connection has no id"))?
            .to_owned();
        let entries = requested
            .remove(id.as_str())
            .map(Vec::as_slice)
            .unwrap_or_default();
        let mut nodes = BTreeSet::new();
        let mut selected = Vec::new();
        for entry in entries {
            let node: kyubi_connectors::opcua::NodeAddress = entry.node.parse()?;
            if !nodes.insert(node.to_string()) {
                return Err(anyhow!(
                    "duplicate collection node {} on {}",
                    entry.node,
                    id
                ));
            }
            if enabled_only && !entry.enabled {
                continue;
            }
            let mut channel = toml::Table::new();
            channel.insert("node".into(), toml::Value::String(node.to_string()));
            channel.insert(
                "encoding".into(),
                toml::Value::String(entry.encoding.clone()),
            );
            if let Some(ms) = entry.sampling_interval_ms {
                channel.insert(
                    "sampling_interval_ms".into(),
                    toml::Value::Integer(i64::try_from(ms)?),
                );
            }
            if let Some(size) = entry.queue_size {
                channel.insert("queue_size".into(), toml::Value::Integer(i64::from(size)));
            }
            selected.push(toml::Value::Table(channel));
        }
        if !enabled_only {
            // Catalog-only entries do not consume runtime delivery queue slots.
            // Validate their channel fields here; validate the unchanged queue
            // policy against the enabled set in the second overlay pass.
            device
                .as_table_mut()
                .ok_or_else(|| anyhow!("invalid connection"))?
                .remove("delivery_queue_size");
        }
        device
            .as_table_mut()
            .ok_or_else(|| anyhow!("invalid connection"))?
            .insert("channel".into(), toml::Value::Array(selected));
    }
    if let Some((id, _)) = requested.first_key_value() {
        return Err(anyhow!("unknown collection connection {id}"));
    }
    parse_collection_document(config, document, collection, enabled_only)
}
fn parse_collection_document(
    config: &Path,
    document: &toml::Value,
    collection: &Collection,
    enabled_only: bool,
) -> anyhow::Result<Channels> {
    let mut channels = Channels::parse(&toml::to_string(document)?)?;
    if let Some(installed) = &collection.installed {
        let policy = crate::settings::effective(config)?;
        installed
            .validate(policy.admission)
            .map_err(anyhow::Error::msg)?;
        anyhow::ensure!(
            !installed.connections.iter().any(|s| channels
                .opcua
                .devices
                .iter()
                .any(|n| n.id.as_str() == s.id)),
            "Installed and native connection IDs must be distinct"
        );
        channels.installed = installed.clone();
        for source in &installed.connections {
            if !enabled_only || source.enabled {
                channels.installed_channels.extend(
                    source
                        .validate(policy.admission)
                        .map_err(anyhow::Error::msg)?,
                );
            }
        }
    }
    // Keep established native diagnostics first, then enforce the same declared
    // source-field schema as the editor, including disabled catalog entries.
    for device in &collection.devices {
        for channel in &device.channels {
            source_read_settings(channel)?;
        }
    }
    if let Some(ontology) = &channels.ontology {
        channels.ontology = Some(config.with_file_name(ontology));
    }
    Ok(channels)
}

fn source_read_settings(
    channel: &Channel,
) -> anyhow::Result<kyubi_connectors::opcua::SourceReadSettings> {
    let requested = kyubi_connectors::opcua::SourceReadSettings {
        sampling_interval_ms: channel.sampling_interval_ms,
        queue_size: channel.queue_size,
    };
    kyubi_connectors::opcua::SourceReadSettings::from_settings(&requested.values())
        .map_err(anyhow::Error::msg)
}

fn settings_change_details(
    config: &Path,
    before: &Collection,
    after: &Collection,
) -> anyhow::Result<Vec<(String, String)>> {
    let before_components = &before.component_settings;
    let after_components = &after.component_settings;
    let prior_channels = &before.devices;
    let next_channels = &after.devices;
    let text = config_text(config)?;
    let before = connection_document(&text, before)?;
    let after = connection_document(&text, after)?;
    let devices = |document: &toml::Value| -> Vec<toml::Table> {
        document
            .get("opcua")
            .and_then(|value| value.get("device"))
            .and_then(toml::Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(toml::Value::as_table)
            .cloned()
            .collect()
    };
    let old = devices(&before);
    let mut changes = Vec::new();
    for device in devices(&after) {
        let Some(id) = device.get("id").and_then(toml::Value::as_str) else {
            continue;
        };
        let Some(previous) = old
            .iter()
            .find(|previous| previous.get("id").and_then(toml::Value::as_str) == Some(id))
        else {
            continue;
        };
        let before = kyubi_connectors::opcua::SetupOptions::values_from_document(previous)
            .map_err(anyhow::Error::msg)?;
        let after = kyubi_connectors::opcua::SetupOptions::values_from_document(&device)
            .map_err(anyhow::Error::msg)?;
        let summary = kyubi_connectors::opcua::SetupOptions::describe_changes(&before, &after)
            .map_err(anyhow::Error::msg)?;
        if !summary.is_empty() {
            changes.push((id.to_owned(), summary));
        }
    }
    let mut previous = BTreeMap::new();
    for device in prior_channels {
        for channel in &device.channels {
            let node = channel
                .node
                .parse::<kyubi_connectors::opcua::NodeAddress>()?
                .to_string();
            previous.insert((device.id.as_str(), node), source_read_settings(channel)?);
        }
    }
    for device in next_channels {
        for channel in &device.channels {
            let node = channel
                .node
                .parse::<kyubi_connectors::opcua::NodeAddress>()?
                .to_string();
            let before = previous
                .get(&(device.id.as_str(), node.clone()))
                .copied()
                .unwrap_or(kyubi_connectors::opcua::SourceReadSettings {
                    sampling_interval_ms: None,
                    queue_size: None,
                });
            let summary = before
                .describe_changes(source_read_settings(channel)?)
                .map_err(anyhow::Error::msg)?;
            if !summary.is_empty() {
                changes.push((format!("{} / {node}", device.id), summary));
            }
        }
    }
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

pub(crate) fn sources(channels: &Channels) -> Vec<SourceChannel> {
    channels
        .opcua
        .devices
        .iter()
        .flat_map(|d| d.channels.iter().map(|c| c.source_channel(&d.id)))
        .chain(channels.installed_channels.iter().cloned())
        .collect()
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
pub(crate) fn load(config: &Path) -> anyhow::Result<Channels> {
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
        version: 1,
        installed: None,
        opcua_connections: Vec::new(),
        opcua_settings: Vec::new(),
        component_settings: Vec::new(),
        config_digest: mapping_commit::digest_of(config_text(config)?.as_bytes()),
        devices: channels
            .opcua
            .devices
            .iter()
            .map(|d| Device {
                id: d.id.to_string(),
                channels: d
                    .channels
                    .iter()
                    .map(|c| Channel {
                        node: c.node.to_string(),
                        encoding: c.encoding.name().into(),
                        enabled: true,
                        sampling_interval_ms: Some(c.sampling_interval.as_millis() as u64),
                        queue_size: (c.queue_size_origin
                            == kyubi_connectors::opcua::QueueSizeOrigin::Configured)
                            .then_some(c.queue_size.get()),
                    })
                    .collect(),
            })
            .collect(),
    })
}

/// Save a credential-free collection draft and show both opening bases.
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

/// Build one canonical candidate, preview it, and optionally atomically apply.
/// The command is a composition seam for the next TUI milestone, not a second
/// serializer or an alternative transaction implementation.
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
    let mut rows = kyubi_mapping_csv::read_mapping(&bytes)?;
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
        Ok(b) => kyubi_mapping_csv::read_mapping(&b)?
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
    let schema = MappingSchema::current().for_standards(&active.standards);
    let mut workspace = MappingWorkspace::new(
        ReviewSession::new(rows, stored, schema),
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
    let enterprise = active
        .enterprise
        .clone()
        .unwrap_or(Isa95Segment::new("none")?);
    let revision = workspace.prepare(&active.standards, &enterprise)?;
    let prepared =
        crate::mapping_review::serialize(workspace.review(), None).map_err(anyhow::Error::msg)?;
    mapping_commit::check_base(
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
    for device in &active.opcua.devices {
        if let Some(old) = previous.opcua.devices.iter().find(|d| d.id == device.id) {
            for channel in &device.channels {
                if let Some(before) = old.channels.iter().find(|c| c.address == channel.address)
                    && before != channel
                {
                    println!(
                        "  Settings ~ {}:{} sampling {} -> {} ms, queue {} -> {}",
                        device.id,
                        channel.address,
                        before.sampling_interval.as_millis(),
                        channel.sampling_interval.as_millis(),
                        before.queue_size,
                        channel.queue_size
                    );
                }
            }
        }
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

#[cfg(test)]
#[path = "../tests/support/workspace_revision.rs"]
mod tests;

#[path = "workspace_ui.rs"]
pub(crate) mod ui;

/// Capture restart-bound owner policies through their declared port, not identity switches.
pub(crate) fn restart_component_settings(
    config: &Path,
) -> anyhow::Result<std::collections::BTreeMap<String, kyubi_core::connection_setup::SetupDraft>> {
    let store = crate::state::store(config);
    let collection = capture(config, &store)?;
    let document = toml::to_string(&connection_document(&config_text(config)?, &collection)?)?;
    crate::adapter_settings::component_settings(config)?
        .into_iter()
        .filter(|(_, registration)| {
            registration.owner.activation()
                == kyubi_core::connection_setup::SettingsActivation::CollectorRestart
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
    kyubi_core::connection_setup::SettingsEditor,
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
        let context = kyubi_core::connection_setup::SetupReport {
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
                source: None,
                store: crate::state::store(config),
                opening: opening.clone(),
                pending: None,
                tested: None,
            },
            kyubi_core::connection_setup::SettingsEditor {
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
    let context=kyubi_core::connection_setup::SetupReport {summary:"Edit adapter operating settings".into(),details:vec![
        ("Owner".into(),adapter.label.clone()),
        ("Scope".into(),"Requested policy only; endpoints, credentials, trust, sources and mappings stay fixed".into()),
        ("Activation".into(),registration.owner.activation().notice().into())
    ]};
    Ok((
        EditingSettings {
            file: None,
            owner: Some(id.into()),
            source: None,
            store,
            opening: opening.clone(),
            base,
            pending: None,
            tested: None,
        },
        kyubi_core::connection_setup::SettingsEditor {
            adapter,
            draft: opening,
            context,
        },
    ))
}

fn component_declaration(
    config: &Path,
    owner: &dyn kyubi_core::connection_setup::ConfigurationSettingsOwner,
) -> anyhow::Result<kyubi_config::setup::Declaration> {
    let model = kyubi_core::connection_setup::SetupDeclaration {
        format_version: kyubi_core::connection_setup::DECLARATION_VERSION,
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
