//! The `names` command handlers (refactor R1: commands apart from the engine library).
use anyhow::{Context as _, Result};
use kyubi_adapter_contract::{
    adapter_capabilities::BrowseFactory, configuration::ConfigurationPolicy,
};
use kyubi_collector::names::*;

use std::{path::Path, sync::Arc};

pub(crate) fn command(
    ports: &kyubi_role_interface::RolePorts,
    config: &Path,
    args: &crate::cli::NamesCommand,
    owners: &kyubi_core::KindOwners,
    build: impl FnOnce(kyubi_core::EdgeId, ConfigurationPolicy) -> Result<Arc<dyn BrowseFactory>>,
) -> Result<()> {
    use crate::cli::NamesCommand;
    if let NamesCommand::Behaviour { key } = args {
        return kyubi_collector::behaviour::report(
            config,
            key.as_deref(),
            &mut std::io::stdout().lock(),
            owners,
        );
    }
    let channels = kyubi_collector::workspace::load_for_edit(config)?;
    let policy = kyubi_collector::settings::effective(config)?;
    match args {
        NamesCommand::Behaviour { .. } => {}
        NamesCommand::Import {
            reader,
            device,
            source,
            file,
        } => {
            let definition = definition(config, reader, policy)?;
            let source = source
                .clone()
                .unwrap_or(std::path::absolute(file)?.to_string_lossy().into());
            let bytes = kyubi_fs::read_bounded(file, policy.runtime.runtime_input_max_bytes)?;
            let factory = build(channels.edge_id(None)?, policy)?;
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?;
            if !runtime.block_on(import(
                config,
                definition,
                device,
                &source,
                file,
                bytes,
                factory.as_ref(),
            ))? {
                println!("Already captured; proposals and existing review edits unchanged");
            }
        }
        NamesCommand::Show => {
            println!(
                "Device | Address | Source | Name | Comment | Type | Unit | Scaling | Sort | Origin | State | Evidence SHA-256"
            );
            for p in read(config, policy)?.book.proposals() {
                let state = if p.vanished {
                    "Vanished; kept"
                } else if p.changed {
                    "Changed; proposal"
                } else {
                    "Proposal"
                };
                let metadata = kyubi_context::source_names::metadata(p.point);
                println!(
                    "{} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {state} | {}",
                    p.capture.device.escape_debug(),
                    p.point.channel.address.escape_debug(),
                    p.capture.source.escape_debug(),
                    p.point.name.escape_debug(),
                    metadata.comment.as_deref().unwrap_or("").escape_debug(),
                    metadata.data_type.as_deref().unwrap_or("").escape_debug(),
                    metadata.unit.as_deref().unwrap_or("").escape_debug(),
                    metadata.scaling.as_deref().unwrap_or("").escape_debug(),
                    metadata.sort.as_deref().unwrap_or("").escape_debug(),
                    metadata.origin.as_deref().unwrap_or("").escape_debug(),
                    p.capture.digest
                );
            }
        }
        NamesCommand::Candidates => {
            for (source, name, comment) in read(config, policy)?.book.candidates() {
                println!(
                    "{} | {} | {} | candidate only",
                    source.escape_debug(),
                    name.escape_debug(),
                    comment.escape_debug()
                );
            }
        }
        NamesCommand::Review { by } => {
            let saved = read(config, policy)?;
            let file = directory(config).join(
                saved
                    .review
                    .context("No names review draft; import a file first")?,
            );
            crate::commands::mapping_review::run(
                ports,
                config,
                &crate::cli::MappingReviewArgs {
                    allow_unprotected: false,
                    file,
                    into: None,
                    by: by.clone(),
                    demo_plant: false,
                    edge: None,
                },
            )?;
        }
        NamesCommand::Feedback => {
            if !directory(config).is_dir() {
                println!("No captured names to count; import a file first");
                return Ok(());
            }
            let _lock = kyubi_collector::files::lock_destination(&directory(config).join(STATE))?;
            let mut saved = read(config, policy)?;
            let store = kyubi_collector::state::store(config);
            let _mapping = kyubi_collector::files::lock_destination(&store)?;
            let head = kyubi_collector::mapping_commit::head_digest(&store)?;
            let held = kyubi_collector::mapping_bundle::current(&store)?;
            let rows = if held.mapping.is_file() {
                kyubi_mapping_csv::read_mapping(
                    &channels.context.mapping_schema()?,
                    &kyubi_fs::read_bounded(&held.mapping, policy.runtime.runtime_input_max_bytes)?,
                )?
            } else {
                vec![]
            };
            let counts = saved.book.feedback(&rows);
            for (source, (confirmed, corrected)) in &counts {
                println!(
                    "{} | confirmed {confirmed} | corrected {corrected}",
                    source.escape_debug()
                );
            }
            if let std::collections::btree_map::Entry::Vacant(entry) = saved.feedback.entry(head) {
                entry.insert(counts);
                write(
                    &directory(config).join(STATE),
                    &serde_json::to_vec(&saved)?,
                    policy,
                )?;
            }
        }
    }
    Ok(())
}
