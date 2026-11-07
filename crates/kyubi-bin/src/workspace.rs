//! Durable workspace collection overlays and the composition boundary (ADR 0020).
//! Existing connection settings stay in the original configuration; reviewed
//! OPC UA additions are kept with collection intent in immutable bundles.
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use anyhow::{Context as _, anyhow};
use kyubi_core::mapping_review::{ReviewFilter, ReviewSession};
use kyubi_core::mapping_rules::{MappingStatus, RawMappingRow};
use kyubi_core::mapping_schema::MappingSchema;
use kyubi_core::mapping_workspace::{MappingWorkspace, SignalKey, WorkspaceBase};
use kyubi_core::{Isa95Segment, SourceChannel};
use serde::{Deserialize, Serialize};

use crate::channels::Channels;
use crate::{mapping_bundle, mapping_commit};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Collection {
    pub version: u32,
    /// Binds non-channel adapter settings without copying credentials to a draft.
    pub config_digest: String,
    pub devices: Vec<Device>,
    /// Reviewed OPC UA additions live with collection intent in the same bundle.
    /// Absent in older revisions; empty additions preserve their serialized shape.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub opcua_connections: Vec<OpcUaConnection>,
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
    if collection.version != 1 {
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
    if collection.config_digest != mapping_commit::digest_of(text.as_bytes()) {
        return Err(anyhow!(
            "connection configuration changed; refresh and apply the workspace before run"
        ));
    }
    let mut document: toml::Value = toml::from_str(text)?;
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
    let devices = document
        .get_mut("opcua")
        .and_then(|v| v.get_mut("device"))
        .and_then(toml::Value::as_array_mut)
        .ok_or_else(|| anyhow!("collection needs configured OPC UA connections"))?;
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
    let mut channels = Channels::parse(&toml::to_string(&document)?)?;
    if let Some(ontology) = &channels.ontology {
        channels.ontology = Some(config.with_file_name(ontology));
    }
    Ok(channels)
}

fn sources(channels: &Channels) -> Vec<SourceChannel> {
    channels
        .opcua
        .devices
        .iter()
        .flat_map(|d| d.channels.iter().map(|c| c.source_channel(&d.id)))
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
/// startup, so mapping, collection, names and both Weft faces pin one bundle.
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
        opcua_connections: Vec::new(),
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
    if !args.yes {
        println!("Preview only. Pass --yes to apply; run will require a restart.");
        return Ok(());
    }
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
