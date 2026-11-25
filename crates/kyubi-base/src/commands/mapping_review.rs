//! The `mapping_review` command handlers (refactor R1: commands apart from the engine library).
use crate::mapping_review::*;
use anyhow::anyhow;
use std::path::Path;

use crate::cli::MappingReviewArgs;
use kyubi_collector::files::lock_destination;
use kyubi_collector::mapping_commit::head_digest;

/// Runs `mapping review` on the terminal.
pub fn run(
    ports: &kyubi_role_interface::RolePorts,
    config: &Path,
    args: &MappingReviewArgs,
) -> anyhow::Result<()> {
    // CSV only; xlsx gives a clear message.
    if args
        .file
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("xlsx"))
    {
        return Err(anyhow!(
            "{} is an xlsx file; export a CSV first:\n  kyubi mapping export --out {}.csv",
            args.file.display(),
            args.file.with_extension("").display()
        ));
    }

    let terminal = ports.terminal()?;
    let channels = kyubi_collector::workspace::load_for_edit(config)?;
    let schema = channels.context.mapping_schema()?;
    let store = args
        .into
        .clone()
        .unwrap_or_else(|| kyubi_collector::state::store(config));

    // Take the draft lock before reading the file so no other TUI or export races us.
    let _draft_lock = lock_destination(&args.file)?;

    // Read the draft using the same parser as mapping import.
    // An edited draft comes back from outside: held and scanned before it is parsed.
    let bytes = crate::scan::outside_file(config, &args.file)?;
    let data = crate::commands::mapping_export::read_state_context_bytes(
        ports, &schema, &args.file, &bytes,
    )?;
    let metadata = data.export;
    let rows = data.rows;
    if metadata.is_none() {
        eprintln!("warning: this draft has no base digest; the Removed list is not protected.");
        if head_digest(&store)? != "none" && !args.allow_unprotected {
            return Err(anyhow!(
                "re-export the draft or pass --allow-unprotected to explicitly accept this legacy file"
            ));
        }
    }

    // Preserve the export-time base. Only explicitly accepted legacy drafts
    // use an open-time head to protect the review session itself.
    let open_digest = metadata
        .as_ref()
        .map(|m| m.base_digest.clone())
        .unwrap_or(head_digest(&store)?);
    let draft_meta = std::fs::metadata(&args.file)
        .map(|m| (m.modified().ok(), m.len()))
        .unwrap_or((None, 0));

    // Build the stored mapping's current yes-rows for the diff baseline.
    let held = kyubi_collector::mapping_bundle::current(&store)?;
    let stored_rows = read_stored_rows(&schema, &held.mapping)?;

    let session =
        kyubi_context::mapping_review::ReviewSession::new(rows, stored_rows, schema.clone());

    let applier = BinMappingApply {
        config: config.to_owned(),
        store: store.clone(),
        demo: args.demo_plant,
        edge_name: args.edge.clone(),
    };
    let saver = BinDraftSave(metadata);

    terminal.review(kyubi_role_interface::MappingReview {
        session,
        open_digest,
        draft_meta,
        file: args.file.clone(),
        by: args.by.clone(),
        applier: Box::new(applier),
        saver: Box::new(saver),
    })
}
