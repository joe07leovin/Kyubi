//! The `ontology_proposals` command handlers (refactor R1: commands apart from the engine library).
use crate::channels::Channels;
use crate::cli::{OntologyProposalsArgs, OntologyRuleProposalsArgs};
use crate::ontology_proposals::*;

use std::path::Path;

/// Runs `kyubi ontology proposals` on the terminal.
pub fn run(config: &Path, args: &OntologyProposalsArgs) -> anyhow::Result<()> {
    let file = args
        .file
        .clone()
        .unwrap_or_else(|| file_beside(&crate::state::store(config)));
    show(&file, &mut std::io::stdout())
}

/// Runs `kyubi ontology rule-proposals` on the terminal.
pub fn run_rule_proposals(config: &Path, args: &OntologyRuleProposalsArgs) -> anyhow::Result<()> {
    let channels = if config.try_exists()? {
        Some(Channels::load(config)?)
    } else {
        None
    };
    let path = channels.as_ref().and_then(|c| c.ontology.as_ref());
    let ontology = crate::ontology::selected(path);
    let stored = crate::mapping_view::load(config)?;
    render_rule_proposals(&ontology, &stored.rows, args.json, &mut std::io::stdout())
}
