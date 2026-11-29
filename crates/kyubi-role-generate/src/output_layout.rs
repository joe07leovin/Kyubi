//! The installed output selected for a generator set. Resolve the same package pins,
//! contract lines and readable layout as delivery without opening a connection.
use anyhow::{Context, Result, ensure};
use kyubi_adapter_contract::adapter::ResourceKind;
use kyubi_collector::output_contracts;
use std::{collections::BTreeMap, path::Path};

pub(super) fn roles(
    config: &Path,
    mut installed: kyubi_adapter_contract::installed_sources::InstalledSources,
    output: &str,
    signals: &[kyubi_generator::views::Signal],
) -> Result<(BTreeMap<String, String>, Option<String>)> {
    installed
        .connections
        .retain(|c| c.enabled && c.id == output && c.resource == ResourceKind::Sink);
    ensure!(
        installed.connections.len() == 1,
        "no unique enabled output named {output}"
    );
    let runtime = installed.connections[0].runtime.as_ref();
    installed.runtimes.retain(|r| Some(&r.id) == runtime);
    let policy = kyubi_collector::settings::effective(config)?;
    let launch = kyubi_config::installed_sources::resolve_all(
        &kyubi_collector::state::dir(config),
        &installed,
        policy.packages,
        policy.packages.executable_bytes,
    )
    .map_err(anyhow::Error::msg)?
    .pop()
    .context("selected output is unavailable")?;
    let (library, settings) = output_contracts::library()?;
    let folder = output_contracts::folder(config);
    let contract = output_contracts::signed(
        folder.parent().context("invalid contract folder")?,
        output,
        &settings,
    )?
    .with_context(|| format!("output {output} has no signed map"))?;
    ensure!(
        contract.output == output && contract.direction.is_out() && contract.version > 0,
        "invalid signed map for {output}"
    );
    let (id, _) = contract
        .base
        .rsplit_once('@')
        .context("signed map has no schema version")?;
    let schema = library
        .get(id)
        .context("signed map's edge schema is unavailable")?;
    ensure!(
        schema.cite() == contract.base,
        "signed map's edge schema version changed"
    );
    let identities = signals
        .iter()
        .map(|s| kyubi_adapter_contract::adapter_sink::SignalIdentity {
            device: s.device.clone(),
            address: s.address.clone(),
        })
        .collect();
    let roles = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(kyubi_collector::run_kokonoe::query_roles(
            config,
            launch,
            output_contracts::mapped_lines(&contract),
            identities,
        ))
        .with_context(|| format!("output {output} cannot tell a generated screen what to read"))?;
    Ok((roles, contract.language))
}
