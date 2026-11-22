//! `kyubi mapping import <file>`: check a filled-in mapping file, show what it changes and,
//! once the engineer confirms, store it (ADR 0009, "Import").
//!
//! Only rows with "Use it?" = Yes (`confirmed`) are mapped. Every one of them is checked, every
//! problem is reported with its row and PLC tag in plain English, and nothing is stored unless all
//! of them pass. Before anything is stored the changes against the stored mapping are listed
//! (added, changed, removed) and the engineer is asked to confirm, unless `--yes`. The stored file
//! is the whole file as imported (decisions included, so a No is not asked again), written
//! atomically; the mapped rows are the `confirmed` ones.

use std::io::{BufRead, Write};
use std::path::Path;

#[cfg(test)]
use crate::schema_fixture;
use anyhow::{Context as _, anyhow};
use kyubi_context::MappingProblem;
use kyubi_context::mapping_diff::{MappingChanges, diff_mappings};
use kyubi_context::mapping_equipment::disagreements;
use kyubi_context::mapping_evidence::{RuleAnswer, check_equipment_rules};
use kyubi_context::mapping_ontology::{OntologyField, check_ontology};
use kyubi_context::mapping_rules::{MappingStatus, RawMappingRow};
use kyubi_context::mapping_schema::MappingSchema;
use kyubi_core::{ChannelAddress, DeviceId, SourceChannel};
use kyubi_mapping_csv::read_mapping;

use kyubi_context::mapping_review::EQUIPMENT_SUMMARY_APPROVAL as APPROVED_VIA;
use kyubi_context::mapping_workbook::{EquipmentAnswers, RuleLine};
#[cfg(test)]
use kyubi_mapping_csv::write_mapping;

use crate::channels::Channels;
use crate::cli::{MappingCheckArgs, MappingImportArgs};
use crate::mapping_export::{lock_destination, read_stored_rules, rules_bytes};
use crate::style::{self, Stream, Tone};

/// What the command did.
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The file was stored; this many tags are mapped now.
    Stored(usize),
    /// The stored mapping already is this file.
    Unchanged,
    /// The engineer did not confirm; nothing was stored.
    Declined,
    /// `check`: the file passes every check; this many tags would be mapped. Nothing was written.
    Importable(usize),
}

/// Whether to store the file or only to check it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Import,
    Check,
}

/// Runs `mapping check` on the terminal: every import check and the change list, nothing written.
/// Fails (exit status 1) if the file cannot be imported.
pub fn check(config: &Path, args: &MappingCheckArgs) -> anyhow::Result<()> {
    check_with(config, args, &mut std::io::stdout(), &mut std::io::stderr()).map(|_| ())
}

/// `mapping check` with its outputs given.
pub fn check_with(
    config: &Path,
    args: &MappingCheckArgs,
    out: &mut dyn Write,
    problems: &mut dyn Write,
) -> anyhow::Result<Outcome> {
    let args = MappingImportArgs {
        allow_unprotected: false,
        file: args.file.clone(),
        yes: false,
        into: args.into.clone(),
        demo_plant: args.demo_plant,
        by: None,
        edge: None,
    };
    process(
        config,
        &args,
        Mode::Check,
        &mut std::io::empty(),
        out,
        problems,
        crate::log_view::now,
    )
}

/// Runs the command on the terminal.
pub fn run(config: &Path, args: &MappingImportArgs) -> anyhow::Result<()> {
    let stdin = std::io::stdin();
    run_with(
        config,
        args,
        &mut stdin.lock(),
        &mut std::io::stdout(),
        &mut std::io::stderr(),
    )
    .map(|_| ())
}

/// Runs the command with its input and outputs given: `out` gets the change list and the answer,
/// `problems` the warnings and the problem report.
pub fn run_with(
    config: &Path,
    args: &MappingImportArgs,
    input: &mut dyn BufRead,
    out: &mut dyn Write,
    problems: &mut dyn Write,
) -> anyhow::Result<Outcome> {
    process(
        config,
        args,
        Mode::Import,
        input,
        out,
        problems,
        crate::log_view::now,
    )
}

#[cfg(test)]
pub(crate) fn run_with_at(
    config: &Path,
    args: &MappingImportArgs,
    input: &mut dyn BufRead,
    out: &mut dyn Write,
    problems: &mut dyn Write,
    at: kyubi_core::TimestampMs,
) -> anyhow::Result<Outcome> {
    process(config, args, Mode::Import, input, out, problems, || at)
}

/// The same import with the engine's injected clock, for callers that are not a terminal.
pub fn run_with_clock(
    config: &Path,
    args: &MappingImportArgs,
    input: &mut dyn BufRead,
    out: &mut dyn Write,
    problems: &mut dyn Write,
    now: fn() -> kyubi_core::TimestampMs,
) -> anyhow::Result<Outcome> {
    process(config, args, Mode::Import, input, out, problems, now)
}

fn process(
    config: &Path,
    args: &MappingImportArgs,
    mode: Mode,
    input: &mut dyn BufRead,
    out: &mut dyn Write,
    problems: &mut dyn Write,
    now: impl FnOnce() -> kyubi_core::TimestampMs,
) -> anyhow::Result<Outcome> {
    let channels = crate::workspace::load_for_edit(config)?;
    // Who and which edge, known before anything is stored: an import is never left out of the
    // history.
    let history = match mode {
        Mode::Import => Some((
            crate::mapping_history::who(args.by.as_deref())?,
            channels.edge_id(args.edge.as_deref())?,
        )),
        Mode::Check => None,
    };
    let schema = channels.context.mapping_schema()?;
    let store = args
        .into
        .clone()
        .unwrap_or_else(|| crate::state::store(config));
    // Held from before the stored file is read until the new one is in place. A check writes
    // nothing, not even the lock file, so it never creates the state folder either.
    let _lock = match mode {
        Mode::Import => {
            // On a first run the state folder may not exist yet; the lock lives in it, so make it
            // before taking the lock (the check branch stays read-only and skips this).
            if let Some(parent) = store.parent().filter(|p| !p.as_os_str().is_empty()) {
                std::fs::create_dir_all(parent).with_context(|| {
                    format!("cannot create the state folder {}", parent.display())
                })?;
            }
            let lock = lock_destination(&store)?;
            // Under the lock, before reading the stored mapping: finish any import that a crash left
            // between activation and its history record, so the state read below is consistent.
            crate::mapping_commit::reconcile(&store, out)?;
            Some(lock)
        }
        Mode::Check => None,
    };

    let reading = style::spinner(
        format!("Reading {}", args.file.display()),
        crate::settings::presentation(config)?,
    );
    // A file from outside: held and scanned before it is parsed (scan.rs).
    let read = crate::scan::outside_file(config, &args.file).and_then(|bytes| {
        crate::mapping_export::read_state_context_bytes(&schema, &args.file, &bytes)
    });
    reading.finish_and_clear();
    let data = read?;
    let export = data.export;
    if data.workspace.is_some() {
        return Err(anyhow!(
            "this workbook carries collection intent; use workspace import-book so collection choices cannot be silently ignored"
        ));
    }
    let (mut rows, rules, answers) = (data.rows, data.rules, data.bulk);
    // Commit the submitted metadata, exactly as review/apply does. Adapter names
    // enrich the diagnostic and diff view below, not the reviewed CSV bytes.
    let bytes = kyubi_mapping_csv::write_mapping_with(&schema, &rows)?;
    let configured = configured_channels(&channels, args.demo_plant)?;
    let names = crate::adapter_names::Names::new(&configured);
    names.supply(&mut rows);
    let names = crate::adapter_names::Names::from_rows(&rows);
    let preview_head = crate::mapping_commit::head_digest(&store)?;
    if export.is_none() {
        writeln!(
            problems,
            "warning: this file has no base digest; the Removed list is not protected. Re-export for protection or explicitly accept with --allow-unprotected."
        )?;
    }
    let workbook = args
        .file
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("xlsx"));
    // The workbook's pattern rules sheet is stored in the same bundle as the mapping; a CSV has none
    // and carries the stored rules over as they are.
    let held = crate::mapping_bundle::current(&store)?;
    let rules_path = held.rules.clone();
    let new_rules = if workbook {
        let bytes = rules_bytes(&rules)?;
        let stored = crate::mapping_bundle::read_optional(&rules_path)?;
        let nothing_to_keep = rules.is_empty() && stored.is_none();
        (!nothing_to_keep && stored.as_deref() != Some(&bytes[..])).then_some(bytes)
    } else {
        None
    };
    let status_of = |row: &RawMappingRow| MappingStatus::parse(&row.status);
    let mapped: Vec<RawMappingRow> = rows
        .iter()
        .filter(|r| status_of(r) == Some(MappingStatus::Confirmed))
        .cloned()
        .collect();
    let no = rows
        .iter()
        .filter(|r| status_of(r) == Some(MappingStatus::Ignore))
        .count();
    let not_sure = rows.len() - mapped.len() - no;
    writeln!(
        out,
        "{}: {} tags: {} Yes (mapped), {no} No, {not_sure} Not sure (not mapped).",
        args.file.display(),
        rows.len(),
        mapped.len()
    )?;

    write_equipment_answers(out, problems, &answers)?;

    // Unknown machine types and measures are kept and proposed, never an error.
    let ontology = crate::ontology::selected(channels.ontology.as_ref());
    let check = check_ontology(&ontology, &rows);
    for warning in &check.warnings {
        let header = schema
            .column(warning.field.column(), None)
            .map_or(warning.field.column(), |c| c.header.as_str());
        writeln!(
            problems,
            "{}",
            style::paint(
                Stream::Err,
                Tone::Warn,
                format!(
                    "warning: row {} (PLC tag {}): {header} \"{}\" is not in the ontology; it is kept and proposed as a new word.",
                    warning.row,
                    names.at(&warning.device, &warning.address),
                    warning.value
                )
            )
        )?;
    }
    // One machine should have one place and one type, Not sure rows included; never an error.
    for found in disagreements(&rows, &schema) {
        writeln!(
            problems,
            "{}",
            style::paint(Stream::Err, Tone::Warn, format!("warning: {found}."))
        )?;
    }
    for finding in check_equipment_rules(&ontology, &mapped) {
        if finding.answer != Some(RuleAnswer::CorrectAsIs) {
            writeln!(
                problems,
                "{}",
                style::paint(Stream::Err, Tone::Warn, format!("warning: {finding}."))
            )?;
        }
    }
    if !check.proposals.is_empty() {
        writeln!(
            out,
            "{}",
            style::paint(
                Stream::Out,
                Tone::Warn,
                "Proposed new words for ONT-001 (for whoever keeps the ontology):"
            )
        )?;
        for (field, value) in &check.proposals {
            let kind = match field {
                OntologyField::EquipmentClass => "machine type",
                OntologyField::SignalProperty => "measures",
            };
            writeln!(
                out,
                "  {}",
                style::paint(Stream::Out, Tone::Warn, format!("{kind}: {value}"))
            )?;
        }
    }

    // The full validation report: the red cells in the workbook are only a first check.
    let checked = kyubi_context::context_mapping::check(&channels.context, &configured, &mapped);
    if let Err(found) = &checked {
        writeln!(
            problems,
            "{}",
            style::bad(
                Stream::Err,
                format!(
                    "Validation report: {} problem{} in {} Yes rows (duplicates, inverted ranges, invalid combinations and the rest):",
                    found.len(),
                    if found.len() == 1 { "" } else { "s" },
                    mapped.len()
                )
            )
        )?;
    }
    if let Err(found) = checked {
        for problem in &found {
            writeln!(
                problems,
                "{}",
                style::paint(
                    Stream::Err,
                    Tone::Bad,
                    plain(
                        &schema,
                        problem,
                        workbook,
                        names.at(&problem.device, &problem.address)
                    )
                )
            )?;
        }
        let outcome = match mode {
            Mode::Import => "nothing was stored",
            Mode::Check => "the file cannot be imported yet",
        };
        return Err(anyhow!(
            "{} problem{} found in the Yes rows; {outcome}",
            found.len(),
            if found.len() == 1 { "" } else { "s" }
        ));
    }
    writeln!(
        out,
        "{}",
        style::ok(
            Stream::Out,
            format!(
                "Validation report: {} Yes rows checked for duplicates, inverted ranges and invalid combinations; no problems.",
                mapped.len()
            )
        )
    )?;

    let mut old_rows = stored_rows(&schema, &held.mapping, problems)?;
    names.supply(&mut old_rows);
    let old_mapped: Vec<RawMappingRow> = old_rows
        .iter()
        .filter(|r| status_of(r) == Some(MappingStatus::Confirmed))
        .cloned()
        .collect();
    let changes = diff_mappings(&schema, &old_mapped, &mapped);
    write_changes(out, &held.mapping, &changes)?;

    let expected_base = export
        .as_ref()
        .map_or(preview_head.as_str(), |m| m.base_digest.as_str());
    crate::mapping_commit::check_base(&schema, &store, expected_base, &bytes)?;
    let same_mapping = std::fs::read(&held.mapping).is_ok_and(|current| current == bytes);
    if same_mapping && new_rules.is_none() {
        writeln!(
            out,
            "{} already holds this mapping; nothing to store.",
            held.mapping.display()
        )?;
        return Ok(match mode {
            Mode::Import => Outcome::Unchanged,
            Mode::Check => Outcome::Importable(mapped.len()),
        });
    }
    if new_rules.is_some() {
        writeln!(
            out,
            "The Pattern rules sheet has {} rules ({} Yes); they are stored with the mapping as one new version.",
            rules.len(),
            rules
                .iter()
                .filter(|l| l.status == MappingStatus::Confirmed)
                .count()
        )?;
        write_rule_previews(
            out,
            &read_stored_rules(&schema, &rules_path)?,
            &rules,
            &rows,
        )?;
    }
    if mode == Mode::Check {
        writeln!(
            out,
            "Importable: {} Yes tags would be mapped. Nothing was written.",
            mapped.len()
        )?;
        return Ok(Outcome::Importable(mapped.len()));
    }
    if export.is_none() && preview_head != "none" && !args.allow_unprotected {
        if args.yes {
            return Err(anyhow!(
                "legacy export has no base digest; --yes does not accept unprotected removals; use --allow-unprotected or re-export"
            ));
        }
        writeln!(
            out,
            "The Removed list is not protected. Type unprotected to accept this legacy file:"
        )?;
        out.flush()?;
        let mut answer = String::new();
        input.read_line(&mut answer)?;
        if answer.trim() != "unprotected" {
            return Ok(Outcome::Declined);
        }
    }
    if !args.yes && !confirmed(input, out)? {
        writeln!(out, "Nothing was stored.")?;
        return Ok(Outcome::Declined);
    }
    // A confirmed import always carries its actor and edge (check mode returned above).
    let Some((by, edge)) = history else {
        return Err(anyhow!(
            "a confirmed import has no actor or edge; this is a bug"
        ));
    };
    // Mapping, rules and the history record are one recoverable transaction: the new bundle is
    // staged, switched in, and recorded as exactly one history event, with recovery on a crash.
    let approved = crate::mapping_history::approvals(&mapped, &changes, &rules);
    let change = crate::mapping_history::change_of_at(by, &args.file, &changes, approved, now());
    let storing = style::spinner(
        "Storing the mapping",
        crate::settings::presentation(config)?,
    );
    // Commit owns the write lock and checks the reviewed base again. A race
    // after this preview is refused rather than overwriting another import.
    drop(_lock);
    let stored = crate::mapping_commit::commit(
        &schema,
        &store,
        &bytes,
        new_rules.as_deref(),
        &edge,
        change,
        expected_base,
    );
    storing.finish_and_clear();
    let stored = stored?;
    writeln!(
        out,
        "{}",
        style::ok(
            Stream::Out,
            format!(
                "Stored {} mapped tags in {}.",
                mapped.len(),
                stored.mapping.display()
            )
        )
    )?;
    writeln!(
        out,
        "Recorded in the mapping history: kyubi read --mapping-history"
    )?;
    let proposed = crate::ontology_proposals::from_warnings_with_limit(
        &check.warnings,
        crate::log_view::now(),
        crate::settings::presentation(config)?,
    );
    let proposals = crate::ontology_proposals::file_beside(&store);
    if crate::ontology_proposals::record(&proposals, &proposed)? > 0 {
        writeln!(
            out,
            "Proposed words are kept in {}: kyubi ontology proposals",
            proposals.display()
        )?;
    }
    Ok(Outcome::Stored(mapped.len()))
}

/// What the Equipment summary did: how many signals it approved or declined, and what it left.
fn write_equipment_answers(
    out: &mut dyn Write,
    problems: &mut dyn Write,
    answers: &EquipmentAnswers,
) -> anyhow::Result<()> {
    if answers.approved + answers.declined + answers.held_back + answers.answered > 0 {
        writeln!(
            out,
            "Equipment summary: {} signals approved ({}), {} declined; {} already had their own answer, which stays.",
            answers.approved, APPROVED_VIA, answers.declined, answers.answered
        )?;
    }
    if answers.held_back > 0 {
        writeln!(
            problems,
            "warning: Equipment summary: {} signals suggested as No were left as Not sure; answer them on the Tags sheet.",
            answers.held_back
        )?;
    }
    for name in &answers.unmatched {
        writeln!(
            problems,
            "warning: Equipment summary: {name} has no signal on the Tags sheet; its answer was not used."
        )?;
    }
    Ok(())
}

/// One problem in plain English: the row, the PLC tag, and the column by the header the engineer
/// sees in the workbook.
fn plain(schema: &MappingSchema, problem: &MappingProblem, workbook: bool, tag: &str) -> String {
    let mut text = problem.kind.to_string();
    if workbook {
        for column in schema.flat_columns() {
            text = text.replace(
                &format!("`{}`", column.name),
                &format!("\"{}\"", column.header),
            );
        }
    }
    let place = if workbook { "Tags sheet, row" } else { "row" };
    format!("{place} {} (PLC tag {}): {text}", problem.row, tag)
}

/// The channels a mapped tag may be on: the configured ones, or the demo plant's tags.
pub fn configured_channels(channels: &Channels, demo: bool) -> anyhow::Result<Vec<SourceChannel>> {
    if demo {
        let (report, _) = crate::demo_plant::browse()?;
        let device = DeviceId::new(crate::demo_plant::DEVICE).map_err(|e| anyhow!("{e}"))?;
        return report
            .variables
            .iter()
            .map(|v| {
                Ok(SourceChannel {
                    device: device.clone(),
                    adapter: "demo".into(),
                    address: ChannelAddress::new(v.node.to_string()).map_err(|e| anyhow!("{e}"))?,
                    encoding: v.suggested,
                })
            })
            .collect();
    }
    if let Some(catalog) = &channels.mapping_catalog {
        return Ok(catalog.clone());
    }
    Ok(crate::workspace::sources(channels))
}

/// The rows of the stored mapping; none if there is no file. A stored file that cannot be read is
/// reported and treated as empty, so the import can replace it.
fn stored_rows(
    schema: &MappingSchema,
    store: &Path,
    problems: &mut dyn Write,
) -> anyhow::Result<Vec<RawMappingRow>> {
    let bytes = match std::fs::read(store) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e).with_context(|| format!("cannot read {}", store.display())),
    };
    match read_mapping(schema, &bytes) {
        Ok(rows) => Ok(rows),
        Err(error) => {
            writeln!(
                problems,
                "warning: the stored mapping {} cannot be read ({error}); every mapping below counts as added.",
                store.display()
            )?;
            Ok(Vec::new())
        }
    }
}

/// How many tags a rule is listed with before "and N more".
const PREVIEW_TAGS: usize = 5;

/// For each rule that is not in the stored rules yet, the tags it would affect: those whose name
/// contains its text, any case. Only a Yes rule is applied; the others say so.
fn write_rule_previews(
    out: &mut dyn Write,
    stored: &[RuleLine],
    rules: &[RuleLine],
    rows: &[RawMappingRow],
) -> anyhow::Result<()> {
    for line in rules {
        if stored
            .iter()
            .any(|s| s.rule == line.rule && s.status == line.status)
        {
            continue;
        }
        let needle = line.rule.contains.to_lowercase();
        let hits: Vec<&str> = rows
            .iter()
            .map(|r| r.source_name())
            .filter(|tag| tag.to_lowercase().contains(&needle))
            .collect();
        let applied = if line.status == MappingStatus::Confirmed {
            ""
        } else {
            " (not applied: only Yes applies)"
        };
        writeln!(
            out,
            "  New rule: a tag that contains {:?} means {} {:?}{applied}; affects {} tag{}{}",
            line.rule.contains,
            line.rule.means.kind(),
            line.rule.means.value(),
            hits.len(),
            if hits.len() == 1 { "" } else { "s" },
            if hits.is_empty() { "." } else { ":" }
        )?;
        for tag in hits.iter().take(PREVIEW_TAGS) {
            writeln!(out, "    {tag}")?;
        }
        if hits.len() > PREVIEW_TAGS {
            writeln!(out, "    and {} more", hits.len() - PREVIEW_TAGS)?;
        }
    }
    Ok(())
}

pub(crate) fn write_changes(
    out: &mut dyn Write,
    store: &Path,
    changes: &MappingChanges,
) -> anyhow::Result<()> {
    writeln!(out, "What changes in {}:", store.display())?;
    if changes.is_empty() {
        writeln!(out, "  No mappings are added, changed or removed.")?;
        return Ok(());
    }
    writeln!(out, "  Added ({}):", changes.added.len())?;
    for tag in &changes.added {
        writeln!(
            out,
            "    {}",
            style::paint(Stream::Out, Tone::Ok, format!("+ {tag}"))
        )?;
    }
    writeln!(out, "  Changed ({}):", changes.changed.len())?;
    for tag in &changes.changed {
        writeln!(
            out,
            "    {}",
            style::paint(Stream::Out, Tone::Warn, format!("~ {tag}"))
        )?;
    }
    writeln!(out, "  Removed ({}):", changes.removed.len())?;
    for tag in &changes.removed {
        writeln!(
            out,
            "    {}",
            style::paint(Stream::Out, Tone::Bad, format!("- {tag}"))
        )?;
    }
    Ok(())
}

/// Asks, and reads one line: only `y` or `yes` confirms. No answer (input closed) is a no.
fn confirmed(input: &mut dyn BufRead, out: &mut dyn Write) -> anyhow::Result<bool> {
    write!(out, "Apply these changes? [y/N] ")?;
    out.flush()?;
    let mut answer = String::new();
    let read = input.read_line(&mut answer)?;
    if read == 0 {
        writeln!(out, "(no answer; use --yes to apply without asking)")?;
        return Ok(false);
    }
    Ok(matches!(
        answer.trim().to_ascii_lowercase().as_str(),
        "y" | "yes"
    ))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use kyubi_context::mapping_schema::col;

    use super::*;
    use crate::cli::{MappingExportArgs, MappingFormat};

    /// A configuration of the test's own, in `dir`: tests never read or write the repo's config/ or data/.
    fn config_in(dir: &Path) -> PathBuf {
        let path = dir.join("channels.toml");
        if !path.exists() {
            std::fs::write(
                &path,
                crate::context_fixture::with_schema(
                    &format!(
                        "[edge]\nid='edge-test'\nstate_dir={:?}\n",
                        dir.display().to_string()
                    ),
                    &["isa95-isa88", "isa51"],
                    &[("enterprise", "gis"), ("site", "pbg")],
                ),
            )
            .unwrap();
        }
        path
    }

    /// The folder a test file is in.
    fn dir_of(file: &Path) -> &Path {
        file.parent().unwrap()
    }

    /// Exports the demo plant to `file` in `format`.
    fn export_demo(file: &Path, format: MappingFormat) {
        let args = MappingExportArgs {
            device: None,
            demo_plant: true,
            edge: None,
            format: Some(format),
            out: Some(file.to_owned()),
            keep: None,
        };
        crate::mapping_export::run(&config_in(dir_of(file)), &args, |_, _| {
            panic!("Demo export must not construct a package host")
        })
        .unwrap();
    }

    fn import(
        file: &Path,
        store: &Path,
        yes: bool,
        answer: &str,
    ) -> (anyhow::Result<Outcome>, String, String) {
        let args = MappingImportArgs {
            allow_unprotected: true,
            file: file.to_owned(),
            yes,
            into: Some(store.to_owned()),
            demo_plant: true,
            by: Some("tester".to_owned()),
            edge: None,
        };
        let (mut out, mut problems) = (Vec::new(), Vec::new());
        let result = run_with(
            &config_in(dir_of(file)),
            &args,
            &mut answer.as_bytes(),
            &mut out,
            &mut problems,
        );
        (
            result,
            String::from_utf8(out).unwrap(),
            String::from_utf8(problems).unwrap(),
        )
    }

    /// A copy of the demo CSV where the tags named have this status (and the rest are unchanged).
    fn decided(file: &Path, tags: &[&str], status: &str) {
        let mut rows =
            read_mapping(&schema_fixture::schema(), &std::fs::read(file).unwrap()).unwrap();
        for row in &mut rows {
            if tags.iter().any(|t| row.address.ends_with(t)) {
                status.clone_into(&mut row.status);
            }
        }
        std::fs::write(
            file,
            write_mapping(&schema_fixture::schema(), &rows).unwrap(),
        )
        .unwrap();
    }

    const FIVE: [&str; 5] = [
        "TK-201.LT-201",
        "TK-201.TT-201",
        "P-205.Speed",
        "P-205.Running",
        "TK-202.LT-202",
    ];

    #[test]
    fn five_yes_rows_are_stored_after_the_list_and_a_re_import_shows_only_the_change() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("demo.csv");
        let store = dir.path().join("mapping.csv");
        export_demo(&file, MappingFormat::Csv);
        decided(&file, &FIVE, "confirmed");

        // Declined: nothing stored.
        let (result, out, _) = import(&file, &store, false, "n\n");
        assert_eq!(result.unwrap(), Outcome::Declined);
        assert!(out.contains("Added (5):"), "{out}");
        assert!(!dir.path().join("mapping.csv.bundles").exists());

        // Confirmed.
        let (result, out, problems) = import(&file, &store, false, "y\n");
        assert_eq!(result.unwrap(), Outcome::Stored(5), "{out}{problems}");
        assert!(
            out.contains("Validation report: 5 Yes rows checked"),
            "{out}"
        );
        let first = crate::mapping_bundle::current(&store).unwrap();
        assert!(first.mapping.is_file());
        assert!(
            out.contains("Changed (0):") && out.contains("Removed (0):"),
            "{out}"
        );

        // The same file again: nothing to do.
        let (result, out, _) = import(&file, &store, true, "");
        assert_eq!(result.unwrap(), Outcome::Unchanged, "{out}");

        // One change: the signal of one tag, and one tag no longer Yes.
        let mut rows =
            read_mapping(&schema_fixture::schema(), &std::fs::read(&file).unwrap()).unwrap();
        for row in &mut rows {
            if row.address.ends_with("P-205.Speed") {
                row.signal = "motor-speed".into();
            }
            if row.address.ends_with("TK-202.LT-202") {
                row.status = "ignore".into();
            }
        }
        std::fs::write(
            &file,
            write_mapping(&schema_fixture::schema(), &rows).unwrap(),
        )
        .unwrap();
        let (result, out, _) = import(&file, &store, true, "");
        assert_eq!(result.unwrap(), Outcome::Stored(4), "{out}");
        assert!(out.contains("Added (0):"), "{out}");
        assert!(
            out.contains(
                "~ Salts Area.U200.P-205.Speed (demo-plant): Signal: \"speed\" -> \"motor-speed\""
            ),
            "{out}"
        );
        assert!(
            out.contains("- Salts Area.U200.TK-202.LT-202 (demo-plant)"),
            "{out}"
        );
        // A new bundle was switched in; the previous one is kept whole.
        let second = crate::mapping_bundle::current(&store).unwrap();
        assert_ne!(first, second);
        assert!(first.mapping.is_file());
    }

    #[test]
    fn every_problem_is_reported_in_plain_words_and_nothing_is_stored() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("demo.csv");
        let store = dir.path().join("mapping.csv");
        export_demo(&file, MappingFormat::Csv);
        std::fs::write(&store, "keep me").unwrap();
        decided(&file, &FIVE, "confirmed");
        let mut rows =
            read_mapping(&schema_fixture::schema(), &std::fs::read(&file).unwrap()).unwrap();
        for row in &mut rows {
            if row.address.ends_with("P-205.Speed") {
                row.set_cell("unit", String::new());
            }
            if row.address.ends_with("P-205.Running") {
                row.min = "50".into();
                row.max = "10".into();
            }
        }
        std::fs::write(
            &file,
            write_mapping(&schema_fixture::schema(), &rows).unwrap(),
        )
        .unwrap();
        let (result, _, problems) = import(&file, &store, true, "");
        let error = result.unwrap_err().to_string();
        assert!(
            error.contains("2 problems") && error.contains("nothing was stored"),
            "{error}"
        );
        assert!(
            problems
                .contains("(PLC tag Salts Area.U200.P-205.Speed): `unit`: required value is empty"),
            "{problems}"
        );
        assert!(problems.contains("min 50 is above max 10."), "{problems}");
        assert!(
            problems.contains("Validation report: 2 problems in 5 Yes rows"),
            "{problems}"
        );
        assert_eq!(std::fs::read(&store).unwrap(), b"keep me");
    }

    /// `mapping check` on `file` against `store`: result, standard output, problem report.
    fn check_file(file: &Path, store: &Path) -> (anyhow::Result<Outcome>, String, String) {
        let args = MappingCheckArgs {
            file: file.to_owned(),
            into: Some(store.to_owned()),
            demo_plant: true,
        };
        let (mut out, mut problems) = (Vec::new(), Vec::new());
        let result = check_with(&config_in(dir_of(file)), &args, &mut out, &mut problems);
        (
            result,
            String::from_utf8(out).unwrap(),
            String::from_utf8(problems).unwrap(),
        )
    }

    #[test]
    fn check_reports_and_lists_the_changes_but_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("demo.csv");
        let store = dir.path().join("mapping.csv");
        export_demo(&file, MappingFormat::Csv);
        decided(&file, &FIVE, "confirmed");
        let names = || {
            let mut names: Vec<_> = std::fs::read_dir(dir.path())
                .unwrap()
                .map(|e| e.unwrap().file_name())
                .collect();
            names.sort();
            names
        };
        let before = names();
        let (result, out, _) = check_file(&file, &store);
        assert_eq!(result.unwrap(), Outcome::Importable(5), "{out}");
        assert!(out.contains("Added (5):"), "{out}");
        assert!(out.contains("Importable: 5 Yes tags"), "{out}");
        // A problem is an error (exit status 1) and is listed in full.
        let mut rows =
            read_mapping(&schema_fixture::schema(), &std::fs::read(&file).unwrap()).unwrap();
        for row in &mut rows {
            if row.address.ends_with("P-205.Speed") {
                row.set_cell("unit", String::new());
            }
        }
        std::fs::write(
            &file,
            write_mapping(&schema_fixture::schema(), &rows).unwrap(),
        )
        .unwrap();
        let (result, _, problems) = check_file(&file, &store);
        let error = result.unwrap_err().to_string();
        assert!(error.contains("cannot be imported yet"), "{error}");
        assert!(
            problems.contains("`unit`: required value is empty"),
            "{problems}"
        );
        assert_eq!(names(), before, "a check creates no file, not even a lock");
    }

    #[test]
    fn check_warns_when_rows_of_one_machine_disagree_not_sure_rows_included() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("demo.csv");
        export_demo(&file, MappingFormat::Csv);
        let mut rows =
            read_mapping(&schema_fixture::schema(), &std::fs::read(&file).unwrap()).unwrap();
        for (row, area) in rows.iter_mut().zip(["Salts Area", "Mixing Area"]) {
            "TK-201".clone_into(&mut row.equipment);
            row.set_cell("area", area.to_owned());
            "suggested".clone_into(&mut row.status);
        }
        std::fs::write(
            &file,
            write_mapping(&schema_fixture::schema(), &rows).unwrap(),
        )
        .unwrap();
        let (_, _, problems) = check_file(&file, &dir.path().join("mapping.csv"));
        assert!(
            problems.contains("TK-201") && problems.contains("different Area"),
            "{problems}"
        );
        assert!(
            problems.contains("row 3 \"Salts Area\", row 4 \"Mixing Area\""),
            "{problems}"
        );
    }

    #[test]
    fn the_equipment_summary_is_reported_in_words() {
        let answers = EquipmentAnswers {
            approved: 4,
            declined: 1,
            held_back: 2,
            answered: 3,
            unmatched: vec!["P-999".to_owned()],
        };
        let (mut out, mut problems) = (Vec::new(), Vec::new());
        write_equipment_answers(&mut out, &mut problems, &answers).unwrap();
        let (out, problems) = (
            String::from_utf8(out).unwrap(),
            String::from_utf8(problems).unwrap(),
        );
        assert!(
            out.contains(
                "4 signals approved (approved via equipment summary), 1 declined; 3 already"
            ),
            "{out}"
        );
        assert!(
            problems.contains("2 signals suggested as No were left"),
            "{problems}"
        );
        assert!(problems.contains("P-999 has no signal"), "{problems}");
        let mut quiet = Vec::new();
        write_equipment_answers(&mut quiet, &mut Vec::new(), &EquipmentAnswers::default()).unwrap();
        assert!(quiet.is_empty(), "no summary, no line");
    }

    #[test]
    fn a_first_run_import_creates_the_absent_state_folder_and_check_leaves_it_absent() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("demo.csv");
        // The store (and so the lock) live in a state folder that does not exist yet.
        let state = dir.path().join("state");
        let store = state.join("mapping.csv");
        export_demo(&file, MappingFormat::Csv);
        decided(&file, &FIVE, "confirmed");

        // check first: read only, so the absent state folder stays absent.
        let (result, out, _) = check_file(&file, &store);
        assert_eq!(result.unwrap(), Outcome::Importable(5), "{out}");
        assert!(!state.exists(), "a check creates no state folder");

        // import: the folder is made, the lock is taken in it, and the bundle is stored.
        let (result, out, problems) = import(&file, &store, true, "");
        assert_eq!(result.unwrap(), Outcome::Stored(5), "{out}{problems}");
        assert!(
            crate::mapping_bundle::current(&store)
                .unwrap()
                .mapping
                .is_file()
        );
    }

    #[test]
    fn a_workbook_is_imported_and_its_problems_use_the_headers_it_shows() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("demo.xlsx");
        let store = dir.path().join("mapping.csv");
        export_demo(&file, MappingFormat::Xlsx);
        // The workbook reads like the CSV; take the tags as an engineer's Yes answers.
        let rows = kyubi_mapping_xlsx::read_xlsx(
            &schema_fixture::schema(),
            &std::fs::read(&file).unwrap(),
        )
        .unwrap();
        assert!(rows.len() > 5);
        let (result, out, _) = import(&file, &store, true, "");
        // Nothing is Yes in a fresh export: nothing is mapped, and that is fine.
        assert_eq!(result.unwrap(), Outcome::Stored(0), "{out}");
        assert!(out.contains("0 Yes (mapped)"), "{out}");
    }

    #[test]
    fn each_stored_import_is_one_chained_history_record_and_nothing_else_is() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("demo.csv");
        let store = dir.path().join("mapping.csv");
        let history = crate::mapping_history::dir_beside(&store);
        export_demo(&file, MappingFormat::Csv);
        decided(&file, &FIVE[..3], "confirmed");

        // Declined and unchanged imports leave no history.
        let (declined, _, _) = import(&file, &store, false, "n\n");
        assert_eq!(declined.unwrap(), Outcome::Declined);
        assert!(!history.exists());

        let (first, out, _) = import(&file, &store, true, "");
        assert_eq!(first.unwrap(), Outcome::Stored(3), "{out}");
        let (same, _, _) = import(&file, &store, true, "");
        assert_eq!(same.unwrap(), Outcome::Unchanged);

        // One tag is approved through the Equipment summary, one more is added, one is removed.
        let mut rows =
            read_mapping(&schema_fixture::schema(), &std::fs::read(&file).unwrap()).unwrap();
        for row in &mut rows {
            if row.address.ends_with(FIVE[0]) {
                "no".clone_into(&mut row.status);
            }
            if row.address.ends_with(FIVE[3]) {
                "confirmed".clone_into(&mut row.status);
                kyubi_mapping_xlsx::APPROVED_VIA.clone_into(&mut row.reason);
            }
        }
        std::fs::write(
            &file,
            write_mapping(&schema_fixture::schema(), &rows).unwrap(),
        )
        .unwrap();
        let (second, out, _) = import(&file, &store, true, "");
        assert_eq!(second.unwrap(), Outcome::Stored(3), "{out}");

        let mut verified = Vec::new();
        crate::log_view::verify_to(&history, &mut verified, &Default::default()).unwrap();
        let reader = crate::log_view::open(&history, &Default::default()).unwrap();
        let lines: Vec<String> = reader
            .rows_since_blocking(None, kyubi_core::Limit::new(10).unwrap())
            .unwrap()
            .iter()
            .map(|e| {
                match e
                    .record()
                    .open::<kyubi_context_contract::context_audit::MappingChange>()
                    .map(Result::unwrap)
                {
                    Some(c) => crate::mapping_history::describe(&c),
                    None => panic!("not a MappingChange"),
                }
            })
            .collect();
        let expected = [
            "mapping import by tester of demo.csv: 3 added, 0 changed, 0 removed; approved by 3 row, 0 equipment summary, 0 pattern rule; transaction ",
            "mapping import by tester of demo.csv: 1 added, 0 changed, 1 removed; approved by 0 row, 1 equipment summary, 0 pattern rule; transaction ",
        ];
        assert_eq!(lines.len(), 2);
        for (line, start) in lines.iter().zip(expected) {
            assert!(line.starts_with(start), "{line}");
            assert!(
                line.contains(", bundle ") && line.contains(", sha256 "),
                "{line}"
            );
        }
    }

    #[test]
    fn unknown_machine_types_and_measures_warn_and_are_proposed() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("demo.csv");
        let store = dir.path().join("mapping.csv");
        export_demo(&file, MappingFormat::Csv);
        decided(&file, &FIVE[..2], "confirmed");
        let mut rows =
            read_mapping(&schema_fixture::schema(), &std::fs::read(&file).unwrap()).unwrap();
        for row in rows.iter_mut().filter(|r| r.status == "confirmed") {
            row.set_cell(col::EQUIPMENT_CLASS, "silo".into());
            row.set_cell(col::SIGNAL_PROPERTY, "mood".into());
        }
        std::fs::write(
            &file,
            write_mapping(&schema_fixture::schema(), &rows).unwrap(),
        )
        .unwrap();
        let (result, out, problems) = import(&file, &store, true, "");
        assert_eq!(result.unwrap(), Outcome::Stored(2), "{out}");
        assert!(
            problems.contains("Machine type \"silo\" is not in the ontology"),
            "{problems}"
        );
        assert!(
            out.contains("machine type: silo") && out.contains("measures: mood"),
            "{out}"
        );
        // Kept in a file, once: a second import of the same file adds no line.
        let kept = crate::ontology_proposals::file_beside(&store);
        let listed = crate::ontology_proposals::list(&kept).unwrap();
        assert_eq!(
            listed
                .iter()
                .map(|p| (p.kind, p.word.as_str(), p.count))
                .collect::<Vec<_>>(),
            [("machine type", "silo", 2), ("measures", "mood", 2)]
        );
        assert_eq!(listed[0].examples.len(), 2, "{listed:?}");
        let (again, _, _) = import(&file, &store, true, "");
        assert_eq!(again.unwrap(), Outcome::Unchanged);
        assert_eq!(std::fs::read_to_string(&kept).unwrap().lines().count(), 2);
        let mut shown = Vec::new();
        crate::ontology_proposals::show(&kept, &mut shown).unwrap();
        let shown = String::from_utf8(shown).unwrap();
        assert!(
            shown.contains("silo") && shown.contains("2 proposed"),
            "{shown}"
        );
    }

    #[test]
    fn the_site_rules_sheet_is_stored_on_import_and_applied_on_the_next_export() {
        use kyubi_context::mapping_prefill::{RuleMeans, SiteRule};
        use kyubi_mapping_xlsx::{RuleLine, WorkbookData, read_workbook, write_workbook};

        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("demo.xlsx");
        let store = dir.path().join("mapping.csv");
        export_demo(&file, MappingFormat::Xlsx);
        let schema = crate::channels::Channels::load(&config_in(dir.path()))
            .unwrap()
            .context
            .mapping_schema()
            .unwrap();
        let data = read_workbook(&schema, &std::fs::read(&file).unwrap()).unwrap();
        let rule = |contains: &str, status| RuleLine {
            rule: SiteRule {
                contains: contains.into(),
                means: RuleMeans::new("area", "area", "zz-area".into()),
            },
            status,
            note: String::new(),
        };
        let with_rules = WorkbookData {
            export: None,
            rows: data.rows,
            rules: vec![
                rule("P-205", MappingStatus::Confirmed),
                rule("TK-202", MappingStatus::Suggested),
            ],
            ..WorkbookData::default()
        };
        let bytes = write_workbook(
            &schema,
            &with_rules,
            &crate::ontology::allowed_values(Some(&crate::ontology::test_dictionary())),
        )
        .unwrap();
        std::fs::write(&file, bytes).unwrap();

        let (result, out, _) = import(&file, &store, true, "");
        assert_eq!(result.unwrap(), Outcome::Stored(0), "{out}");
        assert!(out.contains("2 rules (1 Yes)"), "{out}");
        assert!(
            out.contains("New rule: a tag that contains \"P-205\""),
            "{out}"
        );
        assert!(out.contains("affects 3 tags:"), "{out}");
        let bundle = crate::mapping_bundle::current(&store).unwrap();
        assert!(
            bundle.rules.is_file(),
            "stored in the same bundle as the mapping"
        );
        let mut names: Vec<String> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(
            names,
            [
                "channels.toml",
                "demo.xlsx",
                "demo.xlsx.lock",
                "mapping-history",
                "mapping.csv.bundles",
                "mapping.csv.lock",
            ],
            "no temporary file is left"
        );
        let (again, out, _) = import(&file, &store, true, "");
        assert_eq!(again.unwrap(), Outcome::Unchanged, "{out}");

        // Commit an empty mapping while retaining rules; never corrupt the
        // current immutable bundle just to create the fixture.
        let empty = dir.path().join("empty.csv");
        std::fs::write(
            &empty,
            write_mapping(&schema_fixture::schema(), &[]).unwrap(),
        )
        .unwrap();
        assert_eq!(
            import(&empty, &store, true, "").0.unwrap(),
            Outcome::Stored(0)
        );
        // The next export, with nothing but the rules kept: they shape the guesses.
        let out_file = dir.path().join("next.csv");
        let args = MappingExportArgs {
            device: None,
            demo_plant: true,
            edge: None,
            format: Some(MappingFormat::Csv),
            out: Some(out_file.clone()),
            keep: None,
        };
        crate::mapping_export::run(&dir.path().join("channels.toml"), &args, |_, _| {
            panic!("Demo export must not construct a package host")
        })
        .unwrap();
        let rows = read_mapping(
            &schema_fixture::schema(),
            &std::fs::read(&out_file).unwrap(),
        )
        .unwrap();
        let area_of = |tag: &str| {
            rows.iter()
                .find(|r| r.address.ends_with(tag))
                .map(|r| r.cell("area").to_owned())
                .unwrap()
        };
        assert_eq!(area_of("P-205.Speed"), "zz-area", "a Yes rule is applied");
        assert_ne!(
            area_of("TK-202.LT-202"),
            "zz-area",
            "a Not sure rule is not"
        );
    }
    fn write_review_file(file: &Path, data: &kyubi_mapping_xlsx::WorkbookData) {
        let schema = schema_fixture::schema();
        let bytes = if file.extension().is_some_and(|e| e == "xlsx") {
            kyubi_mapping_xlsx::write_workbook(
                &schema,
                data,
                &crate::ontology::allowed_values(Some(&crate::ontology::test_dictionary())),
            )
            .unwrap()
        } else {
            kyubi_mapping_csv::write_mapping_with_metadata(
                &schema,
                &data.rows,
                data.export.as_ref(),
            )
            .unwrap()
        };
        std::fs::write(file, bytes).unwrap();
    }

    fn import_without_legacy_flag(file: &Path, store: &Path) -> (anyhow::Result<Outcome>, String) {
        let args = MappingImportArgs {
            allow_unprotected: false,
            file: file.to_owned(),
            yes: true,
            into: Some(store.to_owned()),
            demo_plant: true,
            by: Some("tester".into()),
            edge: None,
        };
        let mut warnings = Vec::new();
        let result = run_with(
            &config_in(dir_of(file)),
            &args,
            &mut std::io::empty(),
            &mut Vec::new(),
            &mut warnings,
        );
        (result, String::from_utf8(warnings).unwrap())
    }

    #[test]
    fn csv_and_xlsx_exports_protect_two_engineers_and_accept_current_and_first_imports() {
        for format in [MappingFormat::Csv, MappingFormat::Xlsx] {
            let dir = tempfile::tempdir().unwrap();
            let ext = if format == MappingFormat::Csv {
                "csv"
            } else {
                "xlsx"
            };
            let a = dir.path().join(format!("a.{ext}"));
            let bb = dir.path().join(format!("b.{ext}"));
            let store = dir.path().join("mapping.csv");
            export_demo(&a, format);
            export_demo(&bb, format);
            let schema = schema_fixture::schema();
            let mut ad = crate::mapping_export::read_state_context(&schema, &a).unwrap();
            let mut bd = crate::mapping_export::read_state_context(&schema, &bb).unwrap();
            assert_eq!(ad.export.as_ref().unwrap().base_digest, "none");
            assert!(!ad.export.as_ref().unwrap().captured_at.is_empty());
            for r in &mut ad.rows {
                if r.address.ends_with(FIVE[0]) {
                    r.status = "confirmed".into();
                }
            }
            for r in &mut bd.rows {
                if FIVE[..2].iter().any(|tag| r.address.ends_with(tag)) {
                    r.status = "confirmed".into();
                }
            }
            write_review_file(&a, &ad);
            write_review_file(&bb, &bd);
            // Engineer B imports into an empty store: no digest match required.
            assert_eq!(
                import_without_legacy_flag(&bb, &store).0.unwrap(),
                Outcome::Stored(2)
            );
            let head = crate::mapping_commit::head_digest(&store).unwrap();
            let bundle = crate::mapping_bundle::current_name(&store).unwrap();
            let error = import(&a, &store, true, "").0.unwrap_err().to_string();
            assert!(
                error.contains("stale mapping base")
                    && error.contains("re-export")
                    && error.contains(FIVE[1]),
                "{error}"
            );
            let (checked, _, _) = check_file(&a, &store);
            assert_eq!(checked.unwrap_err().to_string(), error);
            assert_eq!(crate::mapping_commit::head_digest(&store).unwrap(), head);
            assert_eq!(crate::mapping_bundle::current_name(&store).unwrap(), bundle);
            // Export a fresh file from B's current mapping, preserving both tags.
            let fresh = dir.path().join(format!("fresh.{ext}"));
            export_demo(&fresh, format);
            let mut data = crate::mapping_export::read_state_context(&schema, &fresh).unwrap();
            assert_eq!(data.export.as_ref().unwrap().base_digest, head);
            for r in &mut data.rows {
                if r.address.ends_with(FIVE[2]) {
                    r.status = "confirmed".into();
                }
            }
            write_review_file(&fresh, &data);
            assert_eq!(
                import_without_legacy_flag(&fresh, &store).0.unwrap(),
                Outcome::Stored(3)
            );
            // Metadata is never part of stored mapping bytes (stable content digest).
            let held = crate::mapping_bundle::current(&store).unwrap();
            assert!(
                kyubi_mapping_csv::read_export_metadata(&std::fs::read(held.mapping).unwrap())
                    .unwrap()
                    .is_none()
            );
            // Legacy files warn, --yes alone cannot authorize removals.
            data.export = None;
            for r in &mut data.rows {
                if r.address.ends_with(FIVE[1]) {
                    r.status = "ignore".into();
                }
            }
            let legacy = dir.path().join(format!("legacy.{ext}"));
            write_review_file(&legacy, &data);
            let protected_head = crate::mapping_commit::head_digest(&store).unwrap();
            let (result, warning) = import_without_legacy_flag(&legacy, &store);
            assert!(
                result
                    .unwrap_err()
                    .to_string()
                    .contains("--allow-unprotected")
            );
            assert!(
                warning.contains("Removed list is not protected"),
                "{warning}"
            );
            assert_eq!(
                crate::mapping_commit::head_digest(&store).unwrap(),
                protected_head
            );
            assert_eq!(
                import(&legacy, &store, true, "").0.unwrap(),
                Outcome::Stored(2)
            );
            // The same legacy document is accepted as a first import too.
            let empty_store = dir.path().join("empty/mapping.csv");
            let (result, warning) = import_without_legacy_flag(&legacy, &empty_store);
            assert_eq!(result.unwrap(), Outcome::Stored(2));
            assert!(warning.contains("no base digest"));
        }
    }
    #[test]
    fn csv_provenance_accepts_excel_padding_and_does_not_change_tag_columns() {
        let metadata = kyubi_context::mapping_revision::ExportMetadata {
            base_digest: "none".into(),
            captured_at: "2026-11-02 23:00 UTC".into(),
        };
        let schema = schema_fixture::schema();
        let bytes =
            kyubi_mapping_csv::write_mapping_with_metadata(&schema, &[], Some(&metadata)).unwrap();
        let text = String::from_utf8(bytes.clone()).unwrap();
        let padded = text.replacen("\r\n", ",,,\r\n", 1);
        assert_eq!(
            kyubi_mapping_csv::read_export_metadata(padded.as_bytes()).unwrap(),
            Some(metadata)
        );
        assert!(
            kyubi_mapping_csv::read_mapping(&schema_fixture::schema(), padded.as_bytes())
                .unwrap()
                .is_empty()
        );
        let legacy = kyubi_mapping_csv::write_mapping(&schema_fixture::schema(), &[]).unwrap();
        let legacy = String::from_utf8(legacy)
            .unwrap()
            .replacen("\r\n", ",,,\r\n", 1);
        assert!(
            kyubi_mapping_csv::read_export_metadata(legacy.as_bytes())
                .unwrap()
                .is_none()
        );
        assert_eq!(text.lines().nth(1), legacy.lines().nth(1));
        assert!(
            kyubi_mapping_csv::read_export_metadata(
                b"kyubi_mapping_schema,1.1,base_digest,none\r\n"
            )
            .is_err()
        );
    }

    #[test]
    fn equipment_rule_warnings_report_missing_must_have_unless_correct_as_is() {
        let schema = schema_fixture::schema();
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("demo.csv");
        let store = dir.path().join("mapping.csv");
        export_demo(&file, MappingFormat::Csv);
        decided(&file, &["TK-201.TT-201"], "confirmed");
        let (result, _, problems) = check_file(&file, &store);
        assert_eq!(result.unwrap(), Outcome::Importable(1), "{problems}");
        assert!(
            problems.contains("missing required measure \"level\""),
            "{problems}"
        );
        let mut rows = read_mapping(&schema, &std::fs::read(&file).unwrap()).unwrap();
        for row in rows.iter_mut().filter(|r| r.status == "confirmed") {
            row.set_cell(col::RULE_ANSWER, "Correct as is".into());
            row.set_cell(col::RULE_NOTE, "sight glass only".into());
        }
        std::fs::write(&file, write_mapping(&schema, &rows).unwrap()).unwrap();
        let (result, _, problems) = check_file(&file, &store);
        assert_eq!(result.unwrap(), Outcome::Importable(1), "{problems}");
        assert!(
            !problems.contains("missing required measure \"level\""),
            "{problems}"
        );
    }
}
