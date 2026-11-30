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

use kyubi_context::mapping_rules::{MappingStatus, RawMappingRow};
use kyubi_context::mapping_schema::MappingSchema;
use kyubi_core::{ChannelAddress, DeviceId, SourceChannel};
use kyubi_mapping_csv::read_mapping;

use kyubi_context::mapping_review::EQUIPMENT_SUMMARY_APPROVAL as APPROVED_VIA;
use kyubi_context::mapping_workbook::{EquipmentAnswers, RuleLine};
#[cfg(test)]
use kyubi_mapping_csv::write_mapping;

use kyubi_collector::channels::Channels;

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
pub(crate) enum Mode {
    Import,
    Check,
}
/// What the Equipment summary did: how many signals it approved or declined, and what it left.
pub(crate) fn write_equipment_answers(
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
pub(crate) fn plain(
    schema: &MappingSchema,
    problem: &MappingProblem,
    workbook: bool,
    tag: &str,
) -> String {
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
    Ok(kyubi_collector::workspace::sources(channels))
}

/// The rows of the stored mapping; none if there is no file. A stored file that cannot be read is
/// reported and treated as empty, so the import can replace it.
pub(crate) fn stored_rows(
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
pub(crate) fn write_rule_previews(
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

/// Asks, and reads one line: only `y` or `yes` confirms. No answer (input closed) is a no.
pub(crate) fn confirmed(input: &mut dyn BufRead, out: &mut dyn Write) -> anyhow::Result<bool> {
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
    use crate::cli::{MappingCheckArgs, MappingImportArgs};
    use crate::cli::{MappingExportArgs, MappingFormat};
    use crate::commands::mapping_import::{check_with, run_with};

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
        crate::commands::mapping_export::run(
            &crate::role::RolePorts::for_tests(),
            &config_in(dir_of(file)),
            &args,
            |_, _| panic!("Demo export must not construct a package host"),
        )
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
            &crate::role::RolePorts::for_tests(),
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

    /// The import reads the site dictionary: a German word the site signed for a meaning imports
    /// as that meaning's key; before it was signed the same word was only proposed.
    #[test]
    fn a_word_the_site_signed_in_german_imports_as_its_key() {
        use kyubi_context::dictionary_pack::ConceptGroup;
        use kyubi_engine_api as api;
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("demo.csv");
        let store = dir.path().join("mapping.csv");
        export_demo(&file, MappingFormat::Csv);
        decided(&file, &FIVE, "confirmed");
        let schema = schema_fixture::schema();
        let tank = "TK-201.LT-201";
        let mut rows = read_mapping(&schema, &std::fs::read(&file).unwrap()).unwrap();
        let key = rows
            .iter()
            .find(|r| r.address.ends_with(tank))
            .map(|r| r.equipment_class.clone())
            .unwrap();
        let word = "Werksbehälter";
        // Every row of the machine: one machine has one type.
        for row in rows.iter_mut().filter(|r| r.address.contains("TK-201.")) {
            "WERKSBEHÄLTER".clone_into(&mut row.equipment_class);
        }
        std::fs::write(&file, write_mapping(&schema, &rows).unwrap()).unwrap();
        let config = config_in(dir.path());
        let stored_kind = |store: &Path| {
            let held = kyubi_collector::mapping_bundle::current(store).unwrap();
            read_mapping(&schema, &std::fs::read(held.mapping).unwrap())
                .unwrap()
                .into_iter()
                .find(|r| r.address.ends_with(tank))
                .map(|r| r.equipment_class)
                .unwrap()
        };
        // Not signed yet: kept as typed, proposed as a new word.
        let before = dir.path().join("before.csv");
        let (result, out, problems) = import(&file, &before, true, "");
        assert!(result.is_ok(), "{out}{problems}");
        assert_eq!(stored_kind(&before), "WERKSBEHÄLTER");
        // The site signs the word for the tank's meaning, in German.
        let channels = kyubi_collector::channels::Channels::load(&config).unwrap();
        let dictionary = channels.ontology.unwrap();
        let id = dictionary
            .concept_ids
            .id(ConceptGroup::EquipmentClass, &key)
            .unwrap();
        let limit = std::num::NonZeroUsize::new(65_536).unwrap();
        let base = api::Digest(kyubi_core::Hash32::from_bytes([1; 32]));
        kyubi_collector::site_language::SiteLanguage::load(
            dir.path(),
            &dictionary.id,
            "de",
            base,
            limit,
        )
        .unwrap()
        .append(api::SiteWordingDecision {
            language: "de".into(),
            refused: false,
            signed: api::WordingAcceptance {
                by: "operator".into(),
                at_ms: 17,
            },
            rows: vec![api::ResolvedWording {
                id,
                wording: api::LanguageWording {
                    group: api::LanguageTermGroup::EquipmentClass,
                    label: word.into(),
                    synonyms: vec![],
                    back: None,
                    base: false,
                    provenance: vec![],
                },
            }],
        })
        .unwrap();
        let (result, out, problems) = import(&file, &store, true, "");
        assert!(result.is_ok(), "{out}{problems}");
        assert_eq!(stored_kind(&store), key, "{out}{problems}");
    }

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
        let first = kyubi_collector::mapping_bundle::current(&store).unwrap();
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
        let second = kyubi_collector::mapping_bundle::current(&store).unwrap();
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
        let result = check_with(
            &crate::role::RolePorts::for_tests(),
            &config_in(dir_of(file)),
            &args,
            &mut out,
            &mut problems,
        );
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
    fn an_import_holds_its_lock_through_the_write_while_other_threads_start_processes() {
        // The cause of a failure seen under a full parallel run: the import let go of its lock
        // between the review and the write and took it again. A child process another thread
        // was starting held a copy of the lock's file for a moment (from fork to exec), so the
        // lock was still held and the import was refused as "another export". Children start
        // all the time here; the import keeps its lock and never takes it again.
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let spawning = {
            let stop = stop.clone();
            std::thread::spawn(move || {
                while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                    let _ = std::process::Command::new("true").status();
                }
            })
        };
        for _ in 0..20 {
            let dir = tempfile::tempdir().unwrap();
            let file = dir.path().join("demo.csv");
            let store = dir.path().join("state").join("mapping.csv");
            export_demo(&file, MappingFormat::Csv);
            decided(&file, &FIVE, "confirmed");
            let (result, out, problems) = import(&file, &store, true, "");
            assert_eq!(result.unwrap(), Outcome::Stored(5), "{out}{problems}");
        }
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        spawning.join().unwrap();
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
            kyubi_collector::mapping_bundle::current(&store)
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
        let history = kyubi_collector::mapping_history::dir_beside(&store);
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
        kyubi_collector::log_view::verify_to(
            &history,
            &mut verified,
            &kyubi_collector::engine_ports::Quiet,
            &Default::default(),
        )
        .unwrap();
        let reader = kyubi_collector::log_view::open(&history, &Default::default()).unwrap();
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
                    Some(c) => kyubi_collector::mapping_history::describe(&c),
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
            row.set_cell(col::EQUIPMENT_CLASS, "fixture-unknown-kind".into());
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
            problems.contains("Machine type \"fixture-unknown-kind\" is not in the ontology"),
            "{problems}"
        );
        assert!(
            out.contains("machine type: fixture-unknown-kind") && out.contains("measures: mood"),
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
            [
                ("machine type", "fixture-unknown-kind", 2),
                ("measures", "mood", 2)
            ]
        );
        assert_eq!(listed[0].examples.len(), 2, "{listed:?}");
        let (again, _, _) = import(&file, &store, true, "");
        assert_eq!(again.unwrap(), Outcome::Unchanged);
        assert_eq!(std::fs::read_to_string(&kept).unwrap().lines().count(), 2);
        let mut shown = Vec::new();
        crate::ontology_proposals::show(&kept, &mut shown).unwrap();
        let shown = String::from_utf8(shown).unwrap();
        assert!(
            shown.contains("fixture-unknown-kind") && shown.contains("2 proposed"),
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
        let schema = kyubi_collector::channels::Channels::load(&config_in(dir.path()))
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
            &kyubi_collector::ontology::allowed_values(Some(
                &kyubi_collector::ontology::test_dictionary(),
            )),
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
        let bundle = kyubi_collector::mapping_bundle::current(&store).unwrap();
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
        crate::commands::mapping_export::run(
            &crate::role::RolePorts::for_tests(),
            &dir.path().join("channels.toml"),
            &args,
            |_, _| panic!("Demo export must not construct a package host"),
        )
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
                &kyubi_collector::ontology::allowed_values(Some(
                    &kyubi_collector::ontology::test_dictionary(),
                )),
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
            &crate::role::RolePorts::for_tests(),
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
            let mut ad = crate::commands::mapping_export::read_state_context(
                &crate::role::RolePorts::for_tests(),
                &schema,
                &a,
            )
            .unwrap();
            let mut bd = crate::commands::mapping_export::read_state_context(
                &crate::role::RolePorts::for_tests(),
                &schema,
                &bb,
            )
            .unwrap();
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
            let head = kyubi_collector::mapping_commit::head_digest(&store).unwrap();
            let bundle = kyubi_collector::mapping_bundle::current_name(&store).unwrap();
            let error = import(&a, &store, true, "").0.unwrap_err().to_string();
            assert!(
                error.contains("stale mapping base")
                    && error.contains("re-export")
                    && error.contains(FIVE[1]),
                "{error}"
            );
            let (checked, _, _) = check_file(&a, &store);
            assert_eq!(checked.unwrap_err().to_string(), error);
            assert_eq!(
                kyubi_collector::mapping_commit::head_digest(&store).unwrap(),
                head
            );
            assert_eq!(
                kyubi_collector::mapping_bundle::current_name(&store).unwrap(),
                bundle
            );
            // Export a fresh file from B's current mapping, preserving both tags.
            let fresh = dir.path().join(format!("fresh.{ext}"));
            export_demo(&fresh, format);
            let mut data = crate::commands::mapping_export::read_state_context(
                &crate::role::RolePorts::for_tests(),
                &schema,
                &fresh,
            )
            .unwrap();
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
            let held = kyubi_collector::mapping_bundle::current(&store).unwrap();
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
            let protected_head = kyubi_collector::mapping_commit::head_digest(&store).unwrap();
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
                kyubi_collector::mapping_commit::head_digest(&store).unwrap(),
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
