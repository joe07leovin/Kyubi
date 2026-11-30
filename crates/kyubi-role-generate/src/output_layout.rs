//! The installed output selected for a generator set. Resolve the same package pins,
//! contract lines and format as delivery without opening a connection.
use anyhow::{Context, Result, ensure};
use kyubi_adapter_contract::adapter::ResourceKind;
use kyubi_collector::output_contracts;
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
    match schema.style.as_str() {
        "series" => {
            // Where a point holds each part, exactly as the output's format writes it (its
            // `format` setting, the row profile the CLR writer encodes every point with; the
            // line protocol's write side, `kyubi_clr::influx_line::write`).
            let profile = format_profile(output, setup)?;
            let tables = profile
                .profile()
                .tables
                .as_ref()
                .with_context(|| format!("output {output}'s format writes no table"))?;
            let mut roles = BTreeMap::from([
                ("measurement".to_owned(), tables.readings.clone()),
                // After a pivot every tag and field is a column; the point's time is `_time`.
                ("time".to_owned(), "_time".to_owned()),
                (
                    "tag_evidence_log".to_owned(),
                    kyubi_clr::influx_line::AUDIT_TAGS[0].to_owned(),
                ),
                (
                    "tag_evidence_position".to_owned(),
                    kyubi_clr::influx_line::AUDIT_TAGS[1].to_owned(),
                ),
            ]);
            for (part, name) in profile.written(kyubi_clr::output::Shape::Reading) {
                match part.as_str() {
                    "point" => {
                        roles.insert("point".into(), name.to_owned());
                    }
                    "device" => {
                        roles.insert("source".into(), name.to_owned());
                    }
                    _ => {}
                }
            }
            // The value's column per kind (`field_value_<type>`): a pack reads each one it
            // plots, so no kind is named here.
            for field in &profile.profile().fields {
                if field.part == kyubi_clr::output::Part::Value
                    && let Some(kind) = field
                        .column_type
                        .and_then(|t| serde_json::to_value(t).ok())
                        .and_then(|t| t.as_str().map(str::to_owned))
                {
                    roles.insert(format!("field_value_{kind}"), field.name.clone());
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
            // The table each reading's row is written to and the column holding each part,
            // exactly as the output's format writes them (its `format` setting, the row profile
            // the CLR writer encodes every record with).
            let table = setup
                .values
                .get("table")
                .context("selected output has no evidence table")?;
            let profile = format_profile(output, setup)?;
            Ok(std::iter::once((
                "table".to_owned(),
                kyubi_sql_sink::rows::readings_table(&profile, table)?,
            ))
            .chain(
                profile
                    .written(kyubi_clr::output::Shape::Reading)
                    .map(|(part, column)| (format!("column_{part}"), column.to_owned())),
            )
            .collect())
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
            let profile = format_profile(output, setup)?;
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

/// The write profile the output's `format` setting names, at exactly that version.
fn format_profile(
    output: &str,
    setup: &kyubi_adapter_contract::connection_setup::SetupDraft,
) -> Result<kyubi_clr::output::Compiled> {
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
    Ok(profile)
}
