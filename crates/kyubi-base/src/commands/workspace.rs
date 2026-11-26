//! The `workspace` command handlers (refactor R1: commands apart from the engine library).
use anyhow::anyhow;
use kyubi_collector::channels::Channels;
use kyubi_collector::workspace::*;
use kyubi_collector::{mapping_bundle, mapping_commit};
use kyubi_context::mapping_review::{ReviewFilter, ReviewSession};
use kyubi_context::mapping_rules::{MappingStatus, RawMappingRow};
use kyubi_context::mapping_workspace::{MappingWorkspace, SignalKey, WorkspaceBase};

use std::path::Path;

/// Build one canonical candidate, preview it, and optionally atomically apply.
/// Reuses the shared revision transaction rather than another serializer.
pub(crate) fn apply(config: &Path, args: &crate::cli::WorkspaceApplyArgs) -> anyhow::Result<()> {
    Channels::load(config)?;
    let store = kyubi_collector::state::store(config);
    if let Some(parent) = store.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let lock = kyubi_collector::files::lock_destination(&store)?;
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
    let prepared = kyubi_collector::mapping_history::serialize(workspace.review(), None)
        .map_err(anyhow::Error::msg)?;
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
    crate::commands::mapping_import::write_changes(
        &mut std::io::stdout(),
        &store,
        &prepared.changes,
    )?;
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
    let actor = kyubi_collector::mapping_history::who(args.by.as_deref())?;
    let change = prepared.change(
        actor,
        kyubi_collector::log_view::now(),
        args.mapping
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
    );
    let edge = active.edge_id(None)?;
    // The lock taken before the revision was read is held through the write: no gap between
    // the review and the commit.
    mapping_commit::commit_holding(
        &lock,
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
        || Ok(()),
    )?;
    println!(
        "Workspace revision stored. A running collector validates mapping, collection and connection changes live; inspect runtime-status.json for the activation decision. Fixed edge/storage settings require restart."
    );
    Ok(())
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
            for (id, registration) in kyubi_collector::adapter_settings::component_settings(config)?
            {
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
            let registration = kyubi_collector::adapter_settings::component_owner(config, owner)?;
            let declaration = component_declaration(config, registration.owner.as_ref())?;
            let mut file = kyubi_config::setup::DraftDocument::new(&declaration)?;
            file.expected_revision = Some(editing.base);
            file.draft = editor.draft;
            let encoded = file.encode(
                kyubi_collector::settings::effective(config)?
                    .runtime
                    .runtime_input_max_bytes,
            )?;
            kyubi_collector::adapter_settings::write_new(out, &encoded)?;
            println!(
                "Exported current component policy with schema and workspace revision bindings. Edit, then preview with workspace settings apply. Nothing was activated."
            );
        }
        ComponentSettingsCommand::Apply { file, confirm, by } => {
            Channels::load(config)?;
            let budget = kyubi_collector::settings::effective(config)?
                .runtime
                .runtime_input_max_bytes;
            let bytes = kyubi_collector::adapter_settings::read(file, budget)?;
            let envelope: kyubi_config::setup::DraftDocument = toml::from_str(
                std::str::from_utf8(&bytes)
                    .map_err(|_| anyhow!("Component settings file must be UTF-8"))?,
            )
            .map_err(|_| anyhow!("Invalid component settings file schema"))?;
            let registration = kyubi_collector::adapter_settings::component_owner(
                config,
                &envelope.draft.adapter,
            )?;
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
                crate::commands::workspace_ui::retained_connection_guard,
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

/// `kyubi workspace export`: the collection, written to `out` under its lock.
pub(crate) fn export(config: &std::path::Path, out: &std::path::Path) -> anyhow::Result<()> {
    // A malformed supplied configuration must never select the read fallback
    // directory for a write or lock operation.
    kyubi_collector::channels::Channels::load(config)?;
    let store = kyubi_collector::state::store(config);
    if let Some(parent) = store.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let _lock = kyubi_collector::files::lock_destination(&store)?;
    kyubi_collector::mapping_commit::reconcile(&store, &mut std::io::stdout())?;
    kyubi_collector::mapping_commit::verify_active(&store)?;
    let bytes = serde_json::to_vec_pretty(&kyubi_collector::workspace::capture(config, &store)?)?;
    let _out_lock = kyubi_collector::files::lock_destination(out)?;
    kyubi_collector::files::save(out, &bytes)?;
    println!(
        "Mapping base: {}\nCollection base: {}",
        kyubi_collector::mapping_commit::head_digest(&store)?,
        kyubi_collector::workspace::collection_head(config, &store)?
    );
    Ok(())
}
