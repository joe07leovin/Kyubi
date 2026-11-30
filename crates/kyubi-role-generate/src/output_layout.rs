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
    let lines = output_contracts::mapped_lines(&contract, schema);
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
            // What a subscribing screen needs: where the output connects (its own settings,
            // `setting_<id>`; the pack spells the address in its protocol), the topic each
            // reading is published on (values root, the reading's publication path, state leaf)
            // and where the body holds each part (`field_<part>`, the field's path), exactly as
            // the output's format writes it (its `format` setting, the write profile the CLR
            // writer encodes every message with).
            let layout = match setup.values.get("layout").map(String::as_str) {
                None | Some("layout.toml") => {
                    kyubi_payload::wire::Wire::shipped().map_err(anyhow::Error::msg)?
                }
                Some(other) => anyhow::bail!(
                    "output {output} publishes with its own layout {other}; generate from it once that layout is readable here"
                ),
            };
            let format = setup
                .values
                .get(kyubi_adapter_contract::adapter_versions::FORMAT)
                .with_context(|| format!("output {output} names no format"))?;
            let (id, _) = format
                .rsplit_once('@')
                .with_context(|| format!("output {output}'s format {format} names no version"))?;
            let text = kyubi_clr::writer::shipped_profile(id)
                .with_context(|| format!("output {output}'s format {format} is not shipped"))?;
            let profile = kyubi_clr::writer::shipped_formats()?.load(text.as_bytes())?;
            ensure!(
                &profile.cite() == format,
                "output {output} writes {format}; this version has {}",
                profile.cite()
            );
            Ok(BTreeMap::from([
                ("root".to_owned(), layout.topics.values.clone()),
                ("suffix".to_owned(), layout.topics.state.clone()),
            ])
            .into_iter()
            // Every part the body holds under its role, `field_<part>`: a pack names the ones it
            // reads, so no part is named here.
            .chain(
                profile
                    .written(kyubi_clr::output::Shape::Reading)
                    .map(|(part, path)| (format!("field_{part}"), path.to_owned())),
            )
            .chain(
                setup
                    .values
                    .iter()
                    .map(|(id, value)| (format!("setting_{id}"), value.clone())),
            )
            .collect())
        }
        style => anyhow::bail!("output schema style {style} has no readable query layout"),
    }
}
