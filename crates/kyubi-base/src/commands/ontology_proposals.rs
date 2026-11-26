//! The `ontology_proposals` command handlers (refactor R1: commands apart from the engine library).
use crate::cli::{OntologyProposalsArgs, OntologyRuleProposalsArgs};
use crate::ontology_proposals::*;
use kyubi_collector::channels::Channels;

use std::path::Path;

/// Runs `kyubi ontology proposals` on the terminal.
pub fn run(config: &Path, args: &OntologyProposalsArgs) -> anyhow::Result<()> {
    let file = args
        .file
        .clone()
        .unwrap_or_else(|| file_beside(&kyubi_collector::state::store(config)));
    show(&file, &mut std::io::stdout())?;
    if args.file.is_none() && config.try_exists()? {
        let channels = Channels::load(config)?;
        if let Some(site) = channels.site_vocabulary {
            let (total, items) = site.proposals(usize::try_from(i64::MAX).unwrap_or(usize::MAX))?;
            println!("{total} pending site vocabulary proposals");
            for (tag, axis) in items {
                println!("{tag}\t{axis}");
            }
        }
    }
    Ok(())
}

/// Runs `kyubi ontology rule-proposals` on the terminal.
pub fn run_rule_proposals(config: &Path, args: &OntologyRuleProposalsArgs) -> anyhow::Result<()> {
    let channels = if config.try_exists()? {
        Some(Channels::load(config)?)
    } else {
        None
    };
    let path = channels.as_ref().and_then(|c| c.ontology.as_ref());
    let ontology = kyubi_collector::ontology::selected(path);
    let stored = crate::mapping_view::load(config)?;
    render_rule_proposals(&ontology, &stored.rows, args.json, &mut std::io::stdout())
}
