//! The `mapping_import` command handlers (refactor R1: commands apart from the engine library).

use crate::cli::{MappingCheckArgs, MappingImportArgs};
use crate::mapping_export::{read_stored_rules, rules_bytes};
use crate::mapping_import::*;
use crate::style::{self, Stream, Tone};
use anyhow::{Context as _, anyhow};
use kyubi_collector::files::lock_destination;

use kyubi_context::mapping_diff::diff_mappings;
use kyubi_context::mapping_equipment::disagreements;
use kyubi_context::mapping_evidence::{RuleAnswer, check_equipment_rules};
use kyubi_context::mapping_ontology::{OntologyField, check_ontology};

use kyubi_context::mapping_rules::{MappingStatus, RawMappingRow};

use std::io::{BufRead, Write};
use std::path::Path;

/// Runs `mapping check` on the terminal: every import check and the change list, nothing written.
/// Fails (exit status 1) if the file cannot be imported.
pub fn check(
    ports: &crate::role::RolePorts,
    config: &Path,
    args: &MappingCheckArgs,
) -> anyhow::Result<()> {
    check_with(
        ports,
        config,
        args,
        &mut std::io::stdout(),
        &mut std::io::stderr(),
    )
    .map(|_| ())
}

/// `mapping check` with its outputs given.
pub fn check_with(
    ports: &crate::role::RolePorts,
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
        ports,
        config,
        &args,
        Mode::Check,
        &mut std::io::empty(),
        out,
        problems,
        kyubi_collector::log_view::now,
    )
}

/// Runs the command on the terminal.
pub fn run(
    ports: &crate::role::RolePorts,
    config: &Path,
    args: &MappingImportArgs,
) -> anyhow::Result<()> {
    let stdin = std::io::stdin();
    run_with(
        ports,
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
    ports: &crate::role::RolePorts,
    config: &Path,
    args: &MappingImportArgs,
    input: &mut dyn BufRead,
    out: &mut dyn Write,
    problems: &mut dyn Write,
) -> anyhow::Result<Outcome> {
    process(
        ports,
        config,
        args,
        Mode::Import,
        input,
        out,
        problems,
        kyubi_collector::log_view::now,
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
    process(
        &crate::role::RolePorts::for_tests(),
        config,
        args,
        Mode::Import,
        input,
        out,
        problems,
        || at,
    )
}

/// The same import with the engine's injected clock, for callers that are not a terminal.
pub fn run_with_clock(
    ports: &crate::role::RolePorts,
    config: &Path,
    args: &MappingImportArgs,
    input: &mut dyn BufRead,
    out: &mut dyn Write,
    problems: &mut dyn Write,
    now: fn() -> kyubi_core::TimestampMs,
) -> anyhow::Result<Outcome> {
    process(ports, config, args, Mode::Import, input, out, problems, now)
}

// The roles' ports join the existing seven: the check reads workbooks through them.
#[allow(clippy::too_many_arguments)]
pub(crate) fn process(
    ports: &crate::role::RolePorts,
    config: &Path,
    args: &MappingImportArgs,
    mode: Mode,
    input: &mut dyn BufRead,
    out: &mut dyn Write,
    problems: &mut dyn Write,
    now: impl FnOnce() -> kyubi_core::TimestampMs,
) -> anyhow::Result<Outcome> {
    let channels = kyubi_collector::workspace::load_for_edit(config)?;
    // Who and which edge, known before anything is stored: an import is never left out of the
    // history.
    let history = match mode {
        Mode::Import => Some((
            kyubi_collector::mapping_history::who(args.by.as_deref())?,
            channels.edge_id(args.edge.as_deref())?,
        )),
        Mode::Check => None,
    };
    let schema = channels.context.mapping_schema()?;
    let store = args
        .into
        .clone()
        .unwrap_or_else(|| kyubi_collector::state::store(config));
    // Held from before the stored file is read until the new one is in place. A check writes
    // nothing, not even the lock file, so it never creates the state folder either.
    let import_lock = match mode {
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
            kyubi_collector::mapping_commit::reconcile(&store, out)?;
            Some(lock)
        }
        Mode::Check => None,
    };

    let reading = style::spinner(
        format!("Reading {}", args.file.display()),
        kyubi_collector::settings::presentation(config)?,
    );
    // A file from outside: held and scanned before it is parsed (scan.rs).
    let read = crate::scan::outside_file(config, &args.file).and_then(|bytes| {
        crate::commands::mapping_export::read_state_context_bytes(
            ports, &schema, &args.file, &bytes,
        )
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
    // A meaning written in any installed language becomes its key (docs/designs/thesaurus.md);
    // a word that names more than one meaning is said, never guessed.
    // The shared site dictionary: words the site signed count; words that cannot be read refuse
    // the import, with why.
    if let Some(site) = channels
        .site_words(
            config,
            &kyubi_collector::site_language::SiteWordsCache::default(),
        )
        .map_err(|why| anyhow!(why))?
    {
        for word in site.dictionary.word_keys(&mut rows) {
            writeln!(problems, "warning: {word}")?;
        }
    }
    // Commit the submitted metadata, exactly as review/apply does. Adapter names
    // enrich the diagnostic and diff view below, not the reviewed CSV bytes.
    let bytes = kyubi_mapping_csv::write_mapping_with(&schema, &rows)?;
    let configured = configured_channels(&channels, args.demo_plant)?;
    let names = kyubi_collector::adapter_names::Names::new(&configured);
    names.supply(&mut rows);
    let names = kyubi_collector::adapter_names::Names::from_rows(&rows);
    let preview_head = kyubi_collector::mapping_commit::head_digest(&store)?;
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
    let held = kyubi_collector::mapping_bundle::current(&store)?;
    let rules_path = held.rules.clone();
    let new_rules = if workbook {
        let bytes = rules_bytes(&rules)?;
        let stored = kyubi_collector::mapping_bundle::read_optional(&rules_path)?;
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
    let ontology = kyubi_collector::ontology::selected(channels.ontology.as_ref());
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
    kyubi_collector::mapping_commit::check_base(&schema, &store, expected_base, &bytes)?;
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
    let approved = kyubi_collector::mapping_history::approvals(&mapped, &changes, &rules);
    let change =
        kyubi_collector::mapping_history::change_of_at(by, &args.file, &changes, approved, now());
    let storing = style::spinner(
        "Storing the mapping",
        kyubi_collector::settings::presentation(config)?,
    );
    // The lock taken before the stored mapping was read is held through the write: no gap
    // between the review and the commit (a released lock could still be held for a moment by
    // a child process another thread is starting). Commit checks the reviewed base again.
    let Some(lock) = import_lock.as_ref() else {
        return Err(anyhow!("a confirmed import holds no lock; this is a bug"));
    };
    let stored = kyubi_collector::mapping_commit::commit_holding(
        lock,
        &schema,
        &store,
        &bytes,
        new_rules.as_deref(),
        &edge,
        change,
        expected_base,
        None,
        || Ok(()),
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
        kyubi_collector::log_view::now(),
        kyubi_collector::settings::presentation(config)?,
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

/// What an import changes in the stored mapping, marked added, changed and removed.
pub(crate) fn write_changes(
    out: &mut dyn Write,
    store: &Path,
    changes: &kyubi_context::mapping_diff::MappingChanges,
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
