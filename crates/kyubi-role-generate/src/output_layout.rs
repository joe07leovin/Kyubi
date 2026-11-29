//! The installed output selected for a generator set. Resolve the same package pins,
//! contract lines and readable layout as delivery without opening a connection.
use anyhow::{Context, Result, ensure};
use kyubi_adapter_contract::adapter::ResourceKind;
use kyubi_collector::output_contracts;
use kyubi_sql_sink::{layout::Layout, mapped};
use std::{collections::BTreeMap, path::Path};

pub(super) fn roles(
    config: &Path,
    output: &str,
    signals: &[kyubi_generator::views::Signal],
) -> Result<BTreeMap<String, String>> {
    let mut installed = kyubi_collector::workspace::load(config)?.installed;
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
    let setup = &launch.connection.settings;
    let layout = Layout::selected_from_launch(setup, &launch.data_environment)?;
    let lines = output_contracts::mapped_lines(&contract);
    match schema.style.as_str() {
        "series" => {
            let mut roles = mapped::apply(&layout, &lines)?.influx_roles()?;
            // After a pivot both tags and fields are addressable as columns.
            for (role, tag, field) in [
                ("point", "tag_point", "field_point"),
                ("source", "tag_device", "field_device"),
            ] {
                if let Some(name) = roles.get(tag).or_else(|| roles.get(field)).cloned() {
                    roles.insert(role.into(), name);
                }
            }
            if !roles.contains_key("source") {
                let mut devices = BTreeMap::new();
                for signal in signals {
                    if let Some(previous) = devices.insert(&signal.address, &signal.device) {
                        ensure!(
                            previous == &signal.device,
                            "output {output} has no source column to distinguish devices sharing address {}",
                            signal.address
                        );
                    }
                }
            }
            let bucket = setup
                .values
                .get("bucket")
                .context("selected output has no readings bucket")?;
            roles.insert("bucket".into(), bucket.clone());
            Ok(roles)
        }
        "tables" => {
            let table = setup
                .values
                .get("table")
                .context("selected output has no evidence table")?;
            Ok(mapped::reshape(&layout, &lines, mapped::Unmapped::Keep)?.sql_roles(table)?)
        }
        "topic" => {
            // What a subscribing screen needs: the broker, the topic each reading is published
            // on (values root, the reading's publication path, state leaf) and the payload keys
            // of the value and its time, exactly as the publisher spells them under this map.
            let layout = match setup.values.get("layout").map(String::as_str) {
                None | Some("layout.toml") => {
                    kyubi_payload::wire::Wire::shipped().map_err(anyhow::Error::msg)?
                }
                Some(other) => anyhow::bail!(
                    "output {output} publishes with its own layout {other}; generate from it once that layout is readable here"
                ),
            };
            let keys = kyubi_payload::wire::mapped_keys(
                &layout.keys,
                lines.iter().map(|l| (l.part.as_str(), l.field.as_str())),
            )
            .map_err(anyhow::Error::msg)?;
            let host = setup
                .values
                .get("host")
                .context("selected output has no broker host")?;
            let port = setup
                .values
                .get("port")
                .context("selected output has no broker port")?;
            let tls = setup.values.get("tls").is_none_or(|v| v != "false");
            Ok(BTreeMap::from([
                (
                    "broker".to_owned(),
                    format!("{}://{host}:{port}", if tls { "mqtts" } else { "mqtt" }),
                ),
                ("root".to_owned(), layout.topics.values.clone()),
                ("suffix".to_owned(), layout.topics.state.clone()),
            ])
            .into_iter()
            // Every payload key under its role, `field_<role>`: a pack names the ones it reads,
            // so no role is named here.
            .chain(
                keys.iter()
                    .map(|(role, key)| (format!("field_{role}"), key.clone())),
            )
            .collect())
        }
        style => anyhow::bail!("output schema style {style} has no readable query layout"),
    }
}
