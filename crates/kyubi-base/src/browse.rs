//! `kyubi browse --device <id>` uses the installed source Browse capability.
//!
//! Source metadata goes to standard output;
//! progress, warnings and the summary go to standard error.

use std::path::Path;

use anyhow::{Context as _, anyhow};
use kyubi_core::EdgeId;

use crate::cli::BrowseArgs;

/// Browse the exact installed source through its independently owned capability.
pub fn run(
    config: &Path,
    args: &BrowseArgs,
    build: impl FnOnce(
        EdgeId,
        kyubi_adapter_contract::configuration::ConfigurationPolicy,
    ) -> anyhow::Result<
        std::sync::Arc<dyn kyubi_adapter_contract::adapter_capabilities::BrowseFactory>,
    >,
) -> anyhow::Result<()> {
    let channels = kyubi_collector::workspace::load_for_edit(config)?;
    let policy = kyubi_collector::settings::effective(config)?;
    let edge = channels.edge_id(args.edge.as_deref())?;
    let definitions = channels
        .installed
        .definitions(policy.security)
        .map_err(anyhow::Error::msg)?;
    let definition = definitions
        .iter()
        .find(|definition| definition.connection.id == args.device)
        .ok_or_else(|| {
            anyhow!(
                "Unknown installed source {}; use connections list",
                args.device
            )
        })?;
    definition
        .connection
        .validate(policy.admission)
        .map_err(anyhow::Error::msg)?;
    let factory = build(edge, policy)?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("cannot start the async runtime")?;
    runtime.block_on(crate::connections::discover(
        factory.as_ref(),
        definition,
        None,
        &mut crate::connections::print_found,
    ))
}
