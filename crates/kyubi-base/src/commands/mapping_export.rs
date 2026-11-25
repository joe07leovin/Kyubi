//! The `mapping_export` command handlers (refactor R1: commands apart from the engine library).
use crate::cli::{MappingExportArgs, MappingFormat};
use crate::mapping_export::*;
use crate::style::{self, Stream, Tone};
use anyhow::{Context as _, anyhow};
use kyubi_adapter_contract::adapter_capabilities::BrowseFactory;
use kyubi_collector::discovery::discovery_snapshot;
use kyubi_collector::files::{lock_destination, save};
use kyubi_collector::log_view::utc_text;

use kyubi_context::mapping_evidence::{RuleAnswer, check_equipment_rules};
use kyubi_context::mapping_export::{Suggest, merge};
use kyubi_context::mapping_ontology::check_ontology;
use kyubi_context::mapping_prefill::{Known, SiteRule, propose_rules};
use kyubi_context::mapping_rules::MappingStatus;
use kyubi_context::mapping_schema::MappingSchema;

use kyubi_context::mapping_workbook::{EquipmentAnswers, RuleLine, SheetInfo, WorkbookData};
use kyubi_mapping_csv::write_mapping;

use std::io::Write as _;
use std::path::{Path, PathBuf};

/// Runs the command.
pub fn run(
    ports: &kyubi_role_interface::RolePorts,
    config: &Path,
    args: &MappingExportArgs,
    build: impl FnOnce(
        kyubi_core::EdgeId,
        kyubi_adapter_contract::configuration::ConfigurationPolicy,
    ) -> anyhow::Result<std::sync::Arc<dyn BrowseFactory>>,
) -> anyhow::Result<()> {
    let channels = kyubi_collector::workspace::load_for_edit(config)?;
    let format = resolve_format(args)?;
    if format == MappingFormat::Xlsx {
        // Before a browse that can take minutes, not after it.
        ports.format("xlsx")?;
    }
    // Held from before the kept rows are read until the new file is in place.
    let _lock = args.out.as_deref().map(lock_destination).transpose()?;
    let store = kyubi_collector::state::store(config);
    let base_digest = kyubi_collector::mapping_commit::head_digest(&store)?;
    let captured_at = utc_text(std::time::SystemTime::now());
    let metadata = kyubi_context::mapping_revision::ExportMetadata {
        base_digest: base_digest.clone(),
        captured_at: captured_at.clone(),
    };
    let kept = kept_file(config, args);
    let schema = channels.context.mapping_schema()?;
    let (mut existing, mut rule_lines) = match &kept {
        Some(path) => {
            let data = read_state_context(ports, &schema, path)?;
            if let Some(export) = &data.export {
                let csv = write_mapping(&schema, &data.rows)?;
                kyubi_collector::mapping_commit::check_base(
                    &schema,
                    &store,
                    &export.base_digest,
                    &csv,
                )?;
            } else if base_digest != "none"
                && kyubi_collector::mapping_commit::digest_of(&write_mapping(&schema, &data.rows)?)
                    != base_digest
            {
                return Err(anyhow!(
                    "cannot stamp a current base onto an unprotected older draft; re-export to a new file without --keep"
                ));
            }
            (data.rows, data.rules)
        }
        None => (Vec::new(), Vec::new()),
    };
    // A kept CSV has no rules sheet: the rules stored by the last workbook import apply.
    if rule_lines.is_empty() {
        let store = kyubi_collector::state::store(config);
        rule_lines = read_stored_rules(
            &schema,
            &kyubi_collector::mapping_bundle::current(&store)?.rules,
        )?;
    }
    let (device_id, report, properties) = if args.demo_plant {
        let (report, properties) = crate::demo_plant::browse()?;
        (crate::demo_plant::DEVICE.to_owned(), report, properties)
    } else {
        let id = args
            .device
            .as_deref()
            .ok_or_else(|| anyhow!("give --device, or --demo-plant"))?;
        let policy = kyubi_collector::settings::effective(config)?;
        let definition = channels
            .installed
            .definitions(policy.security)
            .map_err(anyhow::Error::msg)?
            .into_iter()
            .find(|definition| definition.connection.id == id)
            .ok_or_else(|| anyhow!("Unknown installed source; use connections list"))?;
        definition
            .connection
            .validate(policy.admission)
            .map_err(anyhow::Error::msg)?;
        let factory = build(channels.edge_id(args.edge.as_deref())?, policy)?;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let browsing = style::spinner(
            format!("Browsing {id} (read only)"),
            kyubi_collector::settings::presentation(config)?,
        );
        let browsed = runtime.block_on(discovery_snapshot(
            factory.as_ref(),
            &definition,
            policy.admission.max_capacity,
        ));
        browsing.finish_and_clear();
        let snapshot = browsed?;
        (id.to_owned(), snapshot.report, snapshot.properties)
    };

    let ontology = kyubi_collector::ontology::selected(channels.ontology.as_ref());
    // The pattern's rules are the Yes lines of the workbook's pattern rules sheet (ADR 0009).
    let rules: Vec<SiteRule> = rule_lines
        .iter()
        .filter(|line| line.status == MappingStatus::Confirmed)
        .map(|line| line.rule.clone())
        .collect();
    let configured = crate::mapping_import::configured_channels(&channels, args.demo_plant)?;
    kyubi_collector::adapter_names::Names::new(&configured).supply(&mut existing);
    let known = Known::from_rows(&existing, &schema);
    let every_rule: Vec<SiteRule> = rule_lines.iter().map(|l| l.rule.clone()).collect();
    let proposals = propose_rules(&existing, &every_rule, &schema);
    let suggest = Suggest::new(
        &rules,
        &known,
        &ontology,
        report.limits_reached.is_empty(),
        &schema,
    );
    let mut merged = merge(
        existing,
        &device_id,
        &report.variables,
        &report.skipped,
        &properties,
        &suggest,
    );
    for row in &mut merged.rows {
        for (field, value) in channels.context.defaults() {
            if schema.column(field, None).is_some() && row.cell(field).is_empty() {
                row.set_cell(field, value.clone());
            }
        }
    }
    for proposal in &proposals {
        eprintln!(
            "{}",
            style::paint(
                Stream::Err,
                Tone::Warn,
                format!(
                    "proposed pattern rule: a tag that contains {:?} means {} {:?} ({} corrected rows follow it)",
                    proposal.rule.contains,
                    proposal.rule.means.kind(),
                    proposal.rule.means.value(),
                    proposal.rows
                )
            )
        );
    }
    let check = check_ontology(&ontology, &merged.rows);
    for warning in &check.warnings {
        eprintln!(
            "{}",
            style::paint(Stream::Err, Tone::Warn, format!("warning: {warning}"))
        );
    }
    for finding in check_equipment_rules(&ontology, &merged.rows) {
        if finding.answer != Some(RuleAnswer::CorrectAsIs) {
            eprintln!(
                "{}",
                style::paint(Stream::Err, Tone::Warn, format!("warning: {finding}"))
            );
        }
    }
    let bytes = match format {
        MappingFormat::Csv => {
            kyubi_mapping_csv::write_mapping_with_metadata(&schema, &merged.rows, Some(&metadata))?
        }
        MappingFormat::Xlsx => {
            let mut lines = rule_lines;
            lines.extend(proposals.iter().map(RuleLine::proposed));
            ports
                .format("xlsx")?
                .write(
                    &schema,
                    &WorkbookData {
                        workspace: None,
                        export: Some(metadata.clone()),
                        rows: merged.rows.clone(),
                        rules: lines,
                        info: SheetInfo {
                            device: device_id.clone(),
                            exported_at: captured_at,
                            ..Default::default()
                        },
                        bulk: EquipmentAnswers::default(),
                    },
                    &kyubi_collector::ontology::allowed_values(channels.ontology.as_ref()),
                    kyubi_collector::settings::presentation(config)?,
                )
                .map_err(anyhow::Error::from_boxed)?
        }
    };
    // A browse can take minutes: never stamp a newer head onto an older snapshot.
    let current_base = kyubi_collector::mapping_commit::head_digest(&store)?;
    if current_base != base_digest {
        return Err(anyhow!(
            "stored mapping changed during export; re-export to a new file"
        ));
    }
    match &args.out {
        Some(path) => save(path, &bytes)?,
        None => std::io::stdout()
            .write_all(&bytes)
            .context("cannot write to standard output")?,
    }
    let summary = format!(
        "{} variables under {} ({} nodes found): {} exported, {} ignored, {} kept{}; {} rows in all.",
        report.variables.len() + merged.ignored.len(),
        report.root,
        report.nodes_found,
        merged.added,
        merged.ignored.len(),
        merged.kept,
        if report.limits_reached.is_empty() {
            ""
        } else {
            "; stopped at a limit, so some variables may be missing"
        },
        merged.rows.len(),
    );
    eprintln!(
        "{}",
        if report.limits_reached.is_empty() {
            style::ok(Stream::Err, summary)
        } else {
            style::paint(Stream::Err, Tone::Warn, summary)
        }
    );
    for (reason, count) in reason_counts(merged.ignored.iter().map(|r| r.reason.as_str())) {
        eprintln!(
            "  {}",
            style::paint(
                Stream::Err,
                Tone::Dim,
                format!("ignored, {count} x {reason}")
            )
        );
    }
    for (reason, count) in reason_counts(merged.not_listed.iter().map(String::as_str)) {
        eprintln!(
            "  {}",
            style::paint(
                Stream::Err,
                Tone::Warn,
                format!("not listed (no address to write a row for), {count} x {reason}")
            )
        );
    }
    Ok(())
}

/// Resolve the requested format; a binary workbook needs an output file.
pub(crate) fn resolve_format(args: &MappingExportArgs) -> anyhow::Result<MappingFormat> {
    let format =
        args.format
            .unwrap_or_else(|| match args.out.as_deref().and_then(Path::extension) {
                Some(ext) if ext.eq_ignore_ascii_case("xlsx") => MappingFormat::Xlsx,
                _ => MappingFormat::Csv,
            });
    if format == MappingFormat::Xlsx && args.out.is_none() {
        return Err(anyhow!(
            "--format xlsx writes a binary file; give it a file with --out"
        ));
    }
    Ok(format)
}

/// The mapping whose rows are kept: `--keep`, else `--out` if it exists, else `mapping.csv` next
/// (or `mapping.xlsx`) next to the configuration if it exists.
pub(crate) fn kept_file(config: &Path, args: &MappingExportArgs) -> Option<PathBuf> {
    if let Some(keep) = &args.keep {
        return Some(keep.clone());
    }
    // The stored mapping is the current bundle's, or the older `mapping.csv` itself.
    let store = kyubi_collector::state::store(config);
    let stored = kyubi_collector::mapping_bundle::current(&store).map_or(store, |b| b.mapping);
    let beside = [stored, config.with_file_name("mapping.xlsx")];
    args.out
        .iter()
        .chain(beside.iter())
        .find(|p| p.is_file())
        .cloned()
}

/// Reads a mapping file in the format its extension says (`.xlsx` is a workbook, anything else CSV):
/// its rows, and the pattern rules of a workbook (a CSV has none).
#[cfg(test)]
pub(crate) fn read_state(
    ports: &kyubi_role_interface::RolePorts,
    schema: &MappingSchema,
    path: &Path,
) -> anyhow::Result<(
    Vec<kyubi_context::mapping_rules::RawMappingRow>,
    Vec<RuleLine>,
)> {
    read_state_and_answers(ports, schema, path).map(|(rows, rules, _)| (rows, rules))
}

/// [`read_state`], and what the workbook's Equipment summary answered (nothing for a CSV).
#[cfg(test)]
pub(crate) fn read_state_and_answers(
    ports: &kyubi_role_interface::RolePorts,
    schema: &MappingSchema,
    path: &Path,
) -> anyhow::Result<(
    Vec<kyubi_context::mapping_rules::RawMappingRow>,
    Vec<RuleLine>,
    kyubi_context::mapping_workbook::EquipmentAnswers,
)> {
    read_state_context(ports, schema, path).map(|data| (data.rows, data.rules, data.bulk))
}

/// Rows and provenance parsed from one consistent file snapshot.
pub(crate) fn read_state_context(
    ports: &kyubi_role_interface::RolePorts,
    schema: &MappingSchema,
    path: &Path,
) -> anyhow::Result<WorkbookData> {
    let bytes = std::fs::read(path).with_context(|| format!("cannot read {}", path.display()))?;
    read_state_context_bytes(ports, schema, path, &bytes)
}

/// As [`read_state_context`], for bytes already read (and scanned) from `path`.
pub(crate) fn read_state_context_bytes(
    ports: &kyubi_role_interface::RolePorts,
    schema: &MappingSchema,
    path: &Path,
    bytes: &[u8],
) -> anyhow::Result<WorkbookData> {
    if path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("xlsx"))
    {
        ports
            .format("xlsx")?
            .read(schema, bytes)
            .map_err(anyhow::Error::from_boxed)
    } else {
        Ok(WorkbookData {
            export: kyubi_mapping_csv::read_export_metadata(bytes)?,
            rows: kyubi_mapping_csv::read_mapping_with(schema, bytes)?,
            ..WorkbookData::default()
        })
    }
    .with_context(|| format!("{} is not valid", path.display()))
}
