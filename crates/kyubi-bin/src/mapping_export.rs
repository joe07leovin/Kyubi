//! `kyubi mapping export --device <id>`: browse one installed source and write the mapping CSV
//! with suggestions filled in (ADR 0009, "Export").
//!
//! Reads only: `Browse` and `Read`, never a subscription. Rows already in the kept mapping stay
//! exactly as they are, so exporting again after a change in the PLC does not lose the engineers'
//! work; only variables not yet mapped are added, after them.
//!
//! New rows are `status = suggested`. The site comes from `[edge] site`, never from the browse
//! tree; area and unit are suggested only when a folder name looks like one; the equipment class
//! and signal property only when sure (ADR 0009, "Export").

use std::collections::{HashMap, HashSet};
use std::io::Write as _;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, anyhow};
use kyubi_core::adapter_capabilities::{BrowseFactory, BrowseIssue};
use kyubi_core::discovery::{BrowseSnapshot, BrowseVariable, EngineeringProperties};
use kyubi_core::mapping_confidence::assess;
use kyubi_core::mapping_equipment::fill_from_confirmed;
use kyubi_core::mapping_ontology::{Ontology, check_ontology, unit_code};
use kyubi_core::mapping_prefill::{Known, Prefill, SiteRule, TagGuess, propose_rules};
use kyubi_core::mapping_rules::{MappingStatus, RawMappingRow};
use kyubi_core::mapping_schema::{MappingSchema, Standard, col};
use kyubi_core::mapping_suggest::{SuggestedPart, suggest_parts};
use kyubi_mapping_csv::{
    StoredRule, read_mapping, read_site_rules, write_mapping, write_site_rules,
};
use kyubi_mapping_xlsx::{EquipmentAnswers, RuleLine, SheetInfo, WorkbookData, read_workbook};

use crate::cli::{MappingExportArgs, MappingFormat};
use crate::style::{self, Stream, Tone};

/// Runs the command.
pub fn run(
    config: &Path,
    args: &MappingExportArgs,
    build: impl FnOnce(
        kyubi_core::EdgeId,
        kyubi_core::configuration::ConfigurationPolicy,
    ) -> anyhow::Result<std::sync::Arc<dyn BrowseFactory>>,
) -> anyhow::Result<()> {
    let channels = crate::workspace::load_for_edit(config)?;
    let format = resolve_format(args)?;
    // Held from before the kept rows are read until the new file is in place.
    let _lock = args.out.as_deref().map(lock_destination).transpose()?;
    let store = crate::state::store(config);
    let base_digest = crate::mapping_commit::head_digest(&store)?;
    let captured_at = utc_text(std::time::SystemTime::now());
    let metadata = kyubi_core::mapping_revision::ExportMetadata {
        base_digest: base_digest.clone(),
        captured_at: captured_at.clone(),
    };
    let kept = kept_file(config, args);
    let schema = MappingSchema::current().for_standards(&channels.standards);
    let (mut existing, mut rule_lines) = match &kept {
        Some(path) => {
            let data = read_state_context(&schema, path)?;
            if let Some(export) = &data.export {
                let csv = write_mapping(&data.rows)?;
                crate::mapping_commit::check_base(&store, &export.base_digest, &csv)?;
            } else if base_digest != "none"
                && crate::mapping_commit::digest_of(&write_mapping(&data.rows)?) != base_digest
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
        let store = crate::state::store(config);
        rule_lines = read_stored_rules(&crate::mapping_bundle::current(&store)?.rules)?;
    }
    let (device_id, report, properties) = if args.demo_plant {
        let (report, properties) = crate::demo_plant::browse()?;
        (crate::demo_plant::DEVICE.to_owned(), report, properties)
    } else {
        let id = args
            .device
            .as_deref()
            .ok_or_else(|| anyhow!("give --device, or --demo-plant"))?;
        let policy = crate::settings::effective(config)?;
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
            crate::settings::presentation(config)?,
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
    let site = channels.site.as_ref().map_or("", |s| s.as_str());
    let ontology = crate::ontology::load_or_shipped(channels.ontology.as_deref());
    // The site's rules are the Yes lines of the workbook's Site rules sheet (ADR 0009).
    let rules: Vec<SiteRule> = rule_lines
        .iter()
        .filter(|line| line.status == MappingStatus::Confirmed)
        .map(|line| line.rule.clone())
        .collect();
    let configured = crate::mapping_import::configured_channels(&channels, args.demo_plant)?;
    crate::adapter_names::Names::new(&configured).supply(&mut existing);
    let known = Known::from_rows(&existing);
    let every_rule: Vec<SiteRule> = rule_lines.iter().map(|l| l.rule.clone()).collect();
    let proposals = propose_rules(&existing, &every_rule);
    let suggest = Suggest {
        site,
        rules: &rules,
        known: &known,
        ontology: &ontology,
        complete: report.limits_reached.is_empty(),
    };
    let merged = merge(
        existing,
        &device_id,
        &report.variables,
        &report.skipped,
        &properties,
        &suggest,
    );
    let batch_like = merged
        .rows
        .iter()
        .filter(|r| !r.batch_role.is_empty() && r.batch_role != "none")
        .count();
    if batch_like > 0 && !channels.standards.has(Standard::Isa88) {
        eprintln!(
            "{}",
            style::paint(
                Stream::Err,
                Tone::Warn,
                format!(
                    "hint: {batch_like} tags look like batch tags (batch id, recipe, phase). Add \"isa88\" to [edge] standards in channels.toml to show the Batch column."
                )
            )
        );
    }
    for proposal in &proposals {
        eprintln!(
            "{}",
            style::paint(
                Stream::Err,
                Tone::Warn,
                format!(
                    "proposed site rule: a tag that contains {:?} means {} {:?} ({} corrected rows follow it)",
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
    let bytes = match format {
        MappingFormat::Csv => {
            kyubi_mapping_csv::write_mapping_with_metadata(&schema, &merged.rows, Some(&metadata))?
        }
        MappingFormat::Xlsx => {
            let mut lines = rule_lines;
            lines.extend(proposals.iter().map(RuleLine::proposed));
            kyubi_mapping_xlsx::write_workbook_with_policy(
                &schema,
                &WorkbookData {
                    workspace: None,
                    export: Some(metadata.clone()),
                    rows: merged.rows.clone(),
                    rules: lines,
                    info: SheetInfo {
                        site: site.to_owned(),
                        device: device_id.clone(),
                        exported_at: captured_at,
                    },
                    bulk: EquipmentAnswers::default(),
                },
                &crate::ontology::allowed_values(channels.ontology.as_deref()),
                crate::settings::presentation(config)?,
            )?
        }
    };
    // A browse can take minutes: never stamp a newer head onto an older snapshot.
    let current_base = crate::mapping_commit::head_digest(&store)?;
    if current_base != base_digest {
        return Err(anyhow!(
            "stored mapping changed during export; re-export to a new file"
        ));
    }
    match &args.out {
        Some(path) => write_atomically(path, &bytes)?,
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

/// Capture one bounded independent traversal, rejecting repeated identities or
/// cursors, and always attempt to release the owned session before returning.
pub(crate) struct DiscoverySnapshot {
    pub report: BrowseSnapshot,
    pub properties: HashMap<String, EngineeringProperties>,
    pub channels: Vec<kyubi_core::adapter_source::WireChannel>,
}

pub(crate) async fn discovery_snapshot(
    factory: &dyn BrowseFactory,
    definition: &kyubi_core::adapter_capabilities::SourceDefinition,
    capacity: std::num::NonZeroUsize,
) -> anyhow::Result<DiscoverySnapshot> {
    let mut session = factory.browse(definition).await?;
    let result = async {
        let mut report = BrowseSnapshot {
            root: definition.connection.id.clone(),
            variables: Vec::new(),
            nodes_found: 0,
            limits_reached: Vec::new(),
            skipped: Vec::new(),
        };
        let mut properties = HashMap::new();
        let mut channels = Vec::new();
        let mut cursor = None;
        let mut cursors = HashSet::new();
        let mut identities = HashSet::new();
        loop {
            anyhow::ensure!(
                cursors.len() < capacity.get(),
                "Discovery exceeded the captured traversal budget; no export written"
            );
            let page = session.page(cursor).await?;
            let total = report
                .variables
                .len()
                .checked_add(report.skipped.len())
                .and_then(|count| count.checked_add(page.channels.len()))
                .and_then(|count| count.checked_add(page.issues.len()));
            anyhow::ensure!(
                total.is_some_and(|count| count <= capacity.get()),
                "Discovery snapshot exceeds configured admission.max_capacity; no export written"
            );
            for (channel, named) in page.channels {
                anyhow::ensure!(
                    named.channel.source_channel(&channel.device)? == channel
                        && channel.device.as_str() == definition.connection.id,
                    "Discovery metadata differs from its admitted channel identity"
                );
                anyhow::ensure!(
                    identities.insert(channel.id()),
                    "Discovery repeated an address across pages; restart traversal"
                );
                channels.push(named.channel.clone());
                let (variable, measurement) =
                    BrowseVariable::from_discovered(named).map_err(anyhow::Error::msg)?;
                anyhow::ensure!(
                    properties
                        .insert(variable.node.clone(), measurement)
                        .is_none(),
                    "Discovery supplied ambiguous mapping addresses; no export written"
                );
                report.variables.push(variable);
            }
            report.skipped.extend(page.issues);
            report.nodes_found = report.variables.len() + report.skipped.len();
            match page.next {
                Some(next) => {
                    anyhow::ensure!(
                        cursors.insert(next.clone()),
                        "Discovery repeated its continuation; restart traversal"
                    );
                    cursor = Some(next);
                }
                None => {
                    if !page.complete {
                        report
                            .limits_reached
                            .push("Adapter did not attest complete discovery".into());
                    }
                    return Ok::<_, anyhow::Error>(DiscoverySnapshot {
                        report,
                        properties,
                        channels,
                    });
                }
            }
        }
    }
    .await;
    let closed = session.close().await;
    result.and_then(|snapshot| {
        closed?;
        Ok(snapshot)
    })
}

/// Resolve the requested format; a binary workbook needs an output file.
fn resolve_format(args: &MappingExportArgs) -> anyhow::Result<MappingFormat> {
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

/// Reads a mapping file in the format its extension says (`.xlsx` is a workbook, anything else CSV):
/// its rows, and the site rules of a workbook (a CSV has none).
#[cfg(test)]
pub(crate) fn read_state(
    schema: &MappingSchema,
    path: &Path,
) -> anyhow::Result<(Vec<RawMappingRow>, Vec<RuleLine>)> {
    read_state_and_answers(schema, path).map(|(rows, rules, _)| (rows, rules))
}

/// [`read_state`], and what the workbook's Equipment summary answered (nothing for a CSV).
#[cfg(test)]
pub(crate) fn read_state_and_answers(
    schema: &MappingSchema,
    path: &Path,
) -> anyhow::Result<(Vec<RawMappingRow>, Vec<RuleLine>, EquipmentAnswers)> {
    read_state_context(schema, path).map(|data| (data.rows, data.rules, data.bulk))
}

/// Rows and provenance parsed from one consistent file snapshot.
pub(crate) fn read_state_context(
    schema: &MappingSchema,
    path: &Path,
) -> anyhow::Result<WorkbookData> {
    let bytes = std::fs::read(path).with_context(|| format!("cannot read {}", path.display()))?;
    if path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("xlsx"))
    {
        read_workbook(schema, &bytes).map_err(anyhow::Error::from)
    } else {
        Ok(WorkbookData {
            export: kyubi_mapping_csv::read_export_metadata(&bytes)?,
            rows: read_mapping(&bytes)?,
            ..WorkbookData::default()
        })
    }
    .with_context(|| format!("{} is not valid", path.display()))
}

/// The stored site rules next to `beside` (the configuration or the mapping store): the
/// workbook's Site rules sheet as kept by `mapping import`. Missing file, no rules.
pub(crate) fn rules_file(beside: &Path) -> PathBuf {
    beside.with_file_name("site-rules.csv")
}

/// Reads the stored site rules at `path`; none if there is no such file.
pub(crate) fn read_stored_rules(path: &Path) -> anyhow::Result<Vec<RuleLine>> {
    if !path.is_file() {
        return Ok(Vec::new());
    }
    let bytes = std::fs::read(path).with_context(|| format!("cannot read {}", path.display()))?;
    let stored =
        read_site_rules(&bytes).with_context(|| format!("{} is not valid", path.display()))?;
    Ok(stored
        .into_iter()
        .map(|s| RuleLine {
            rule: s.rule,
            status: s.status,
            note: String::new(),
        })
        .collect())
}

/// The bytes of the stored site rules for `lines`.
pub(crate) fn rules_bytes(lines: &[RuleLine]) -> anyhow::Result<Vec<u8>> {
    let stored: Vec<StoredRule> = lines
        .iter()
        .map(|l| StoredRule {
            rule: l.rule.clone(),
            status: l.status,
        })
        .collect();
    Ok(write_site_rules(&stored)?)
}

/// Each distinct reason with how often it occurs, in order of first appearance.
fn reason_counts<'a>(reasons: impl Iterator<Item = &'a str>) -> Vec<(&'a str, usize)> {
    let mut counts: Vec<(&str, usize)> = Vec::new();
    for reason in reasons {
        match counts.iter_mut().find(|(r, _)| *r == reason) {
            Some((_, n)) => *n += 1,
            None => counts.push((reason, 1)),
        }
    }
    counts
}

/// The mapping whose rows are kept: `--keep`, else `--out` if it exists, else `mapping.csv` next
/// (or `mapping.xlsx`) next to the configuration if it exists.
fn kept_file(config: &Path, args: &MappingExportArgs) -> Option<PathBuf> {
    if let Some(keep) = &args.keep {
        return Some(keep.clone());
    }
    // The stored mapping is the current bundle's, or the older `mapping.csv` itself.
    let store = crate::state::store(config);
    let stored = crate::mapping_bundle::current(&store).map_or(store, |b| b.mapping);
    let beside = [stored, config.with_file_name("mapping.xlsx")];
    args.out
        .iter()
        .chain(beside.iter())
        .find(|p| p.is_file())
        .cloned()
}

/// Holds the exclusive lock on a destination file for as long as it lives: the lock is on a
/// sidecar `<name>.lock` in the same folder (the destination itself is replaced by a rename, so
/// a lock on it would not outlive the write). The sidecar stays; it is empty.
#[derive(Debug)]
pub(crate) struct DestinationLock {
    _lease: kyubi_fs::FileLease,
}

/// Takes the exclusive lock for exports to `path`. A second export to the same file, while one
/// is running, fails at once with a message that says so, rather than reading the old file
/// while the first is about to replace it.
pub(crate) fn lock_destination(path: &Path) -> anyhow::Result<DestinationLock> {
    let name = path
        .file_name()
        .ok_or_else(|| anyhow!("{} is not a file name", path.display()))?;
    let mut lock_name = name.to_os_string();
    lock_name.push(".lock");
    let lock_path = path.with_file_name(lock_name);
    match kyubi_fs::FileLease::acquire(path) {
        Ok(lease) => Ok(DestinationLock { _lease: lease }),
        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => Err(anyhow!(
            "another export to {} is running (it holds {}); wait for it to finish, then run this again",
            path.display(),
            lock_path.display()
        )),
        Err(e) => Err(e).with_context(|| format!("cannot lock {}", lock_path.display())),
    }
}

/// Creates a new file next to `path` that no other export, in this process or another, uses.
pub(crate) fn create_temporary(path: &Path) -> std::io::Result<(PathBuf, std::fs::File)> {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let name = path
        .file_name()
        .ok_or_else(|| std::io::Error::other("not a file name"))?
        .to_string_lossy()
        .into_owned();
    loop {
        let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let temporary = path.with_file_name(format!(".{name}.{}.{n}.tmp", std::process::id()));
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)
        {
            Ok(file) => return Ok((temporary, file)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
}

/// Writes `bytes` to `path` through a temporary file of its own in the same folder, so a failure
/// leaves the old file as it was.
pub(crate) fn write_atomically(path: &Path, bytes: &[u8]) -> anyhow::Result<()> {
    let (temporary, mut file) =
        create_temporary(path).with_context(|| format!("cannot write {}", path.display()))?;
    let written = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    written
        .and_then(|()| kyubi_fs::rename(&temporary, path))
        .inspect_err(|_| {
            let _ = std::fs::remove_file(&temporary);
        })
        .with_context(|| format!("cannot write {}", path.display()))
}

/// `time` as `2026-10-31 19:01 UTC`, to the minute.
pub(crate) fn utc_text(time: std::time::SystemTime) -> String {
    let secs = time
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX));
    let (days, rest) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // Days since 1970-01-01 to a calendar date (Hinnant's civil_from_days).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let mp = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02} UTC",
        rest / 3_600,
        rest % 3_600 / 60
    )
}

/// The rows to write, and what was done.
#[derive(Debug, PartialEq)]
struct Merged {
    rows: Vec<RawMappingRow>,
    /// Rows for variables not yet mapped.
    added: usize,
    /// Rows that were already there.
    kept: usize,
    /// The rows added as `ignore` for variables that could not be read, with their reasons.
    ignored: Vec<RawMappingRow>,
    /// Nodes left out of the walk that have no address to write a row for (not Variables, or no
    /// `nsu=` address), each with its reason.
    not_listed: Vec<String>,
}

/// What the suggestions need besides the browse tree.
struct Suggest<'a> {
    /// `[edge] site`, empty if not configured.
    site: &'a str,
    /// The site's own rules: "a tag that contains this means that".
    rules: &'a [SiteRule],
    /// What the rows already confirmed say about places.
    known: &'a Known,
    /// Whether the browse covered the whole tree; only then is a mapped tag the PLC did not list
    /// "no longer found".
    complete: bool,
    /// The allowed equipment classes and signal properties.
    ontology: &'a Ontology,
}

/// The existing rows, unchanged and in their order, then a row for each variable not yet mapped
/// on `device`, then an `ignore` row with its reason for each Variable that could not be read.
/// Nothing found is left out without a row or a line in the summary.
fn merge(
    mut existing: Vec<RawMappingRow>,
    device: &str,
    variables: &[BrowseVariable],
    skipped: &[BrowseIssue],
    properties: &HashMap<String, EngineeringProperties>,
    suggest: &Suggest<'_>,
) -> Merged {
    let discovered: HashMap<_, _> = variables
        .iter()
        .map(|variable| (variable.node.as_str(), variable))
        .collect();
    for row in existing.iter_mut().filter(|row| row.device == device) {
        if let Some(variable) = discovered.get(row.address.as_str())
            && row.tag_name == row.address
        {
            row.tag_name = variable.name.clone();
        }
    }
    let kept = existing.len();
    let mapped: HashSet<(String, String)> = existing
        .iter()
        .map(|r| (r.device.clone(), canonical(&r.address)))
        .collect();
    let mut rows = existing;
    let mut added = 0;
    for variable in variables {
        if mapped.contains(&(device.to_owned(), variable.node.to_string())) {
            continue;
        }
        let parts = suggest_parts(&variable.path);
        // As the plant writes it (TK-201, Salts Area); the path form is made when the file is read.
        let text = |part: &Option<SuggestedPart>| {
            part.as_ref()
                .map_or_else(String::new, |p| p.original.clone())
        };
        let found = properties.get(&variable.node);
        let uom = found
            .and_then(|p| p.unit.as_ref())
            .map_or_else(String::new, ToString::to_string);
        let own_name = variable.path.last().map_or("", String::as_str);
        let parent_name = variable
            .path
            .len()
            .checked_sub(2)
            .map_or("", |i| variable.path[i].as_str());
        let base = TagGuess {
            area: text(&parts.area),
            unit: text(&parts.unit),
            equipment: text(&parts.equipment),
            equipment_class: suggest
                .ontology
                .suggest_class(variable.parent_type.as_deref(), parent_name)
                .unwrap_or_default(),
            signal: parts
                .signal
                .as_ref()
                .map_or_else(String::new, |p| p.segment.as_str().to_owned()),
            measures: suggest
                .ontology
                .suggest_property((!uom.is_empty()).then_some(uom.as_str()), own_name)
                .unwrap_or_default(),
            ..TagGuess::default()
        };
        let guess = Prefill::new(suggest.ontology, suggest.rules, suggest.known).guess(
            &variable.path,
            &variable.name,
            (!uom.is_empty()).then_some(uom.as_str()),
            base,
        );
        // Stored as the ontology's code (`degC`), whichever way the server or a rule wrote it.
        let uom = unit_code(
            suggest.ontology.units(),
            if uom.is_empty() {
                guess.eng_units.as_str()
            } else {
                uom.as_str()
            },
        )
        .to_owned();
        let mut row = RawMappingRow {
            device: device.to_owned(),
            address: variable.node.to_string(),
            site: suggest.site.to_owned(),
            area: guess.area,
            unit: guess.unit,
            equipment: guess.equipment,
            signal: guess.signal,
            instrument_tag: guess.instrument,
            equipment_class: guess.equipment_class,
            signal_property: guess.measures,
            batch_role: guess
                .batch_role
                .map_or_else(String::new, |role| role.as_str().to_owned()),
            uom,
            min: found
                .and_then(|p| p.range)
                .map_or_else(String::new, |r| r.min().to_string()),
            max: found
                .and_then(|p| p.range)
                .map_or_else(String::new, |r| r.max().to_string()),
            // A spare or diagnostic tag is only a suggestion to say No: the engineer decides.
            status: MappingStatus::Suggested.as_str().to_owned(),
            reason: guess
                .ignore_reason
                .as_ref()
                .map_or_else(String::new, |why| format!("Suggest No: {why}")),
            display_name: variable.display_name.clone(),
            tag_name: variable.name.clone(),
            ..RawMappingRow::default()
        };
        // Nothing here is confirmed: the export remembers what it guessed, so the workbook can show
        // the guesses lighter and the next export can tell a correction from a guess.
        row.record_guesses(&[
            col::AREA,
            col::UNIT,
            col::EQUIPMENT,
            col::SIGNAL,
            col::INSTRUMENT_TAG,
            col::EQUIPMENT_CLASS,
            col::SIGNAL_PROPERTY,
            col::BATCH_ROLE,
        ]);
        rows.push(row);
        added += 1;
    }
    let mut ignored = Vec::new();
    let mut not_listed = Vec::new();
    for skip in skipped {
        let Some(address) = &skip.address else {
            not_listed.push(format!("{}: {}", skip.resource, skip.reason));
            continue;
        };
        if mapped.contains(&(device.to_owned(), address.to_string())) {
            continue;
        }
        ignored.push(RawMappingRow {
            device: device.to_owned(),
            address: address.to_string(),
            status: MappingStatus::Ignore.as_str().to_owned(),
            reason: skip.reason.to_string(),
            ..RawMappingRow::default()
        });
    }
    rows.extend(ignored.iter().cloned());
    // One machine, one place: open rows take the area, unit and type an engineer confirmed for it.
    fill_from_confirmed(&mut rows);
    reassess(&mut rows, device, variables, properties);
    // A tag the PLC no longer lists stays, marked; one it lists again is unmarked. A browse that
    // stopped at a limit proves nothing about the tags it did not reach.
    if suggest.complete {
        let present: HashSet<String> = variables
            .iter()
            .map(|v| v.node.to_string())
            .chain(
                skipped
                    .iter()
                    .filter_map(|s| s.address.clone())
                    .map(|a| a.to_string()),
            )
            .collect();
        for row in rows.iter_mut().filter(|r| r.device == device) {
            let found = present.contains(&canonical(&row.address));
            row.not_found = if found {
                String::new()
            } else {
                "yes".to_owned()
            };
        }
    }
    Merged {
        rows,
        added,
        kept,
        ignored,
        not_listed,
    }
}

/// Recomputes Confidence and its reason for every row that is not a No, kept rows included, from
/// the cells as they are now: the person's answers stay, a stale guess about them does not. The
/// PLC gave units when the browse read some for the tag; a tag not in this browse counts its
/// `uom` cell.
fn reassess(
    rows: &mut [RawMappingRow],
    device: &str,
    variables: &[BrowseVariable],
    properties: &HashMap<String, EngineeringProperties>,
) {
    for row in rows.iter_mut() {
        let status = MappingStatus::parse(&row.status);
        if status == Some(MappingStatus::Ignore) {
            continue;
        }
        let browsed = (row.device == device)
            .then_some(row.address.as_str())
            .filter(|node| variables.iter().any(|v| v.node == *node));
        let units_from_plc = browsed.map_or(!row.uom.is_empty(), |node| {
            properties.get(node).is_some_and(|p| p.unit.is_some())
        });
        let suggest_no = (status != Some(MappingStatus::Confirmed))
            .then(|| row.reason.strip_prefix("Suggest No: "))
            .flatten()
            .map(str::to_owned);
        let (confidence, why) = assess(row, units_from_plc, suggest_no.as_deref());
        confidence.as_str().clone_into(&mut row.confidence);
        row.confidence_reason = why;
    }
}

/// Exact adapter-canonical address; application code never rewrites native syntax.
fn canonical(address: &str) -> String {
    address.to_owned()
}

/// Shared suggestion/merge path for a live workspace; no export file required.
pub(crate) fn workspace_rows(
    channels: &crate::channels::Channels,
    device: &str,
    report: &BrowseSnapshot,
    properties: &HashMap<String, EngineeringProperties>,
    existing: Vec<RawMappingRow>,
    rules: &[RuleLine],
) -> Vec<RawMappingRow> {
    let ontology = crate::ontology::load_or_shipped(channels.ontology.as_deref());
    let confirmed: Vec<SiteRule> = rules
        .iter()
        .filter(|r| r.status == MappingStatus::Confirmed)
        .map(|r| r.rule.clone())
        .collect();
    let known = Known::from_rows(&existing);
    merge(
        existing,
        device,
        &report.variables,
        &report.skipped,
        properties,
        &Suggest {
            site: channels.site.as_ref().map_or("", |s| s.as_str()),
            rules: &confirmed,
            known: &known,
            complete: report.limits_reached.is_empty(),
            ontology: &ontology,
        },
    )
    .rows
}

#[cfg(test)]
mod tests {
    use kyubi_core::mapping_schema::Standards;
    use kyubi_core::{EngineeringRange, PayloadEncoding, UnitOfMeasure};
    use kyubi_mapping_xlsx::write_xlsx;

    use super::*;

    const PLC: &str = "urn:fixture";

    static ONTOLOGY: std::sync::LazyLock<Ontology> =
        std::sync::LazyLock::new(crate::ontology::shipped);

    static KNOWN: std::sync::LazyLock<Known> = std::sync::LazyLock::new(Known::default);

    fn suggest() -> Suggest<'static> {
        Suggest {
            site: "pbg",
            rules: &[],
            known: &KNOWN,
            complete: true,
            ontology: &ONTOLOGY,
        }
    }

    fn variable(id: &str, path: &[&str]) -> BrowseVariable {
        BrowseVariable {
            node: format!("nsu={PLC};s={id}").parse().unwrap(),
            path: path.iter().map(|s| (*s).to_owned()).collect(),
            parent_type: None,
            name: id.into(),
            display_name: path.last().copied().unwrap_or(id).into(),
            suggested: PayloadEncoding::U32Be,
        }
    }

    fn found() -> Vec<BrowseVariable> {
        vec![
            variable("StepUp", &["FixtureSource", "Telemetry", "Basic", "StepUp"]),
            variable("Lonely", &["Lonely"]),
        ]
    }

    #[test]
    fn discovered_names_enrich_raw_fallbacks_without_replacing_retained_meaning_or_labels() {
        use kyubi_core::{
            adapter_capabilities::{DiscoveredChannel, DiscoveryHints},
            adapter_source::{WireChannel, WireProtocol},
        };
        for name in ["source supplied name", ""] {
            let address = "opaque-resource;s=do-not-parse-this";
            let named = DiscoveredChannel {
                channel: WireChannel {
                    protocol: WireProtocol {
                        namespace: "fixture".into(),
                    },
                    address: address.into(),
                    encoding: "f64be".into(),
                    settings: Default::default(),
                },
                name: name.into(),
                display_name: "Source display label".into(),
                path: vec!["Tank".into(), "Pressure".into()],
                properties: Default::default(),
                hints: DiscoveryHints {
                    parent_type: Some("TankType".into()),
                    unit: Some("bar".into()),
                    range: Some([0.0, 100.0]),
                },
            };
            let (variable, measurement) = BrowseVariable::from_discovered(named).unwrap();
            let expected_name = if name.is_empty() { address } else { name };
            let retained = RawMappingRow {
                device: "fixture-source".into(),
                address: address.into(),
                tag_name: address.into(),
                display_name: "Retained human label".into(),
                equipment: "retained-asset".into(),
                status: MappingStatus::Confirmed.as_str().into(),
                ..Default::default()
            };
            let properties = HashMap::from([(address.to_owned(), measurement)]);
            let merged = merge(
                vec![retained],
                "fixture-source",
                std::slice::from_ref(&variable),
                &[],
                &properties,
                &suggest(),
            );
            assert_eq!(merged.rows[0].tag_name, expected_name);
            assert_eq!(merged.rows[0].display_name, "Retained human label");
            assert_eq!(merged.rows[0].equipment, "retained-asset");
            let fresh = merge(
                Vec::new(),
                "fixture-source",
                &[variable],
                &[],
                &properties,
                &suggest(),
            );
            assert_eq!(fresh.rows[0].tag_name, expected_name);
            assert_eq!(fresh.rows[0].uom, "bar");
            assert_eq!(fresh.rows[0].status, MappingStatus::Suggested.as_str());
        }
    }

    #[test]
    fn suggestions_fill_the_parts_nearest_first() {
        let merged = merge(
            Vec::new(),
            "fixture-source",
            &found(),
            &[],
            &HashMap::new(),
            &suggest(),
        );
        let row = &merged.rows[0];
        assert_eq!(row.device, "fixture-source");
        assert_eq!(row.address, format!("nsu={PLC};s=StepUp"));
        let parts = [&row.signal, &row.equipment, &row.unit, &row.area, &row.site];
        // Site from config; unit and area not guessed from folders that do not look like them.
        assert_eq!(parts, ["step-up", "Basic", "", "", "pbg"]);
        assert_eq!(row.status, "suggested");
        assert_eq!(row.display_name, "StepUp");
        assert_eq!((&*row.equipment_class, &*row.signal_property), ("", ""));
        assert_eq!((merged.added, merged.kept), (2, 0));
    }

    #[test]
    fn a_shallow_tree_leaves_parts_empty() {
        let merged = merge(
            Vec::new(),
            "fixture-source",
            &found(),
            &[],
            &HashMap::new(),
            &suggest(),
        );
        let row = &merged.rows[1];
        assert_eq!(row.signal, "lonely");
        for part in [&row.equipment, &row.unit, &row.area] {
            assert_eq!(part, "");
        }
        assert_eq!(row.batch_role, "");
    }

    #[test]
    fn ontology_columns_are_suggested_only_when_sure() {
        let mut tank = variable("Level", &["TK-201", "Level"]);
        tank.parent_type = None;
        let properties = HashMap::from([(
            tank.node.clone(),
            EngineeringProperties {
                unit: Some(UnitOfMeasure::new("bar").unwrap()),
                range: None,
            },
        )]);
        let merged = merge(
            Vec::new(),
            "fixture-source",
            &[tank],
            &[],
            &properties,
            &suggest(),
        );
        let row = &merged.rows[0];
        assert_eq!(row.equipment_class, "tank");
        assert_eq!(
            row.signal_property, "pressure",
            "the unit decides before the name"
        );
        let typed = BrowseVariable {
            parent_type: Some("PumpType".to_owned()),
            ..variable("X", &["Thing", "Flow"])
        };
        let merged = merge(
            Vec::new(),
            "fixture-source",
            &[typed],
            &[],
            &HashMap::new(),
            &suggest(),
        );
        assert_eq!(merged.rows[0].equipment_class, "pump");
        assert_eq!(merged.rows[0].signal_property, "flow");
    }

    #[test]
    fn tags_are_split_and_prefilled_but_never_confirmed() {
        let tags = [
            variable("TK201_LT01", &["Plant", "TK201_LT01"]),
            variable("P-205.Speed", &["Plant", "P-205", "Speed"]),
            variable("Mystery", &["Plant", "Mystery"]),
        ];
        let merged = merge(Vec::new(), "d", &tags, &[], &HashMap::new(), &suggest());
        let [level, pump, unknown] = &merged.rows[..] else {
            panic!("three rows")
        };
        assert_eq!(
            (level.equipment.as_str(), level.equipment_class.as_str()),
            ("TK-201", "tank")
        );
        assert_eq!(level.signal_property, "level");
        assert_eq!(
            (pump.equipment.as_str(), pump.equipment_class.as_str()),
            ("P-205", "pump")
        );
        assert_eq!(pump.signal_property, "speed");
        // Blank when unsure; the folder name is still the tree's suggestion for equipment.
        assert_eq!(unknown.signal_property, "");
        assert_eq!(unknown.equipment_class, "");
        for row in &merged.rows {
            assert_eq!(row.status, "suggested");
        }
        assert!(level.is_guess("equipment") && level.is_guess("signal_property"));
        assert!(!level.is_guess("site"), "the site comes from config");
    }

    #[test]
    fn site_rules_and_confirmed_rows_shape_the_guesses() {
        use kyubi_core::mapping_prefill::{RuleMeans, SiteRule};
        let rules = [SiteRule {
            contains: "salz".into(),
            means: RuleMeans::Area("salts".into()),
        }];
        let confirmed = RawMappingRow {
            address: "nsu=elsewhere;s=Other".into(),
            equipment: "tk-201".into(),
            unit: "u200".into(),
            area: "old-area".into(),
            status: "confirmed".into(),
            ..RawMappingRow::default()
        };
        let known = Known::from_rows(std::slice::from_ref(&confirmed));
        let suggest = Suggest {
            rules: &rules,
            known: &known,
            ..suggest()
        };
        let tags = [variable("TK201_Temp", &["Salz", "TK201_Temp"])];
        let merged = merge(vec![confirmed], "d", &tags, &[], &HashMap::new(), &suggest);
        let row = &merged.rows[1];
        assert_eq!(row.unit, "u200", "from the confirmed row");
        assert_eq!(
            row.area, "salts",
            "the site's rule wins over the confirmed row"
        );
        assert_eq!(merged.rows[0].guessed, "", "a confirmed row is left alone");
    }

    #[test]
    fn a_childs_suggestion_loses_its_parents_prefix() {
        let child = variable("B", &["Scalar_Static_Mass", "Scalar_Static_Mass_Boolean"]);
        let merged = merge(
            Vec::new(),
            "fixture-source",
            &[child],
            &[],
            &HashMap::new(),
            &suggest(),
        );
        assert_eq!(merged.rows[0].signal, "boolean");
        assert_eq!(merged.rows[0].display_name, "Scalar_Static_Mass_Boolean");
    }

    #[test]
    fn units_and_range_come_from_the_properties() {
        let variables = found();
        let properties = HashMap::from([(
            variables[0].node.clone(),
            EngineeringProperties {
                unit: Some(UnitOfMeasure::new("bar").unwrap()),
                range: Some(EngineeringRange::new(-1.5, 100.0).unwrap()),
            },
        )]);
        let merged = merge(
            Vec::new(),
            "fixture-source",
            &variables,
            &[],
            &properties,
            &suggest(),
        );
        let (with, without) = (&merged.rows[0], &merged.rows[1]);
        assert_eq!((&*with.uom, &*with.min, &*with.max), ("bar", "-1.5", "100"));
        assert_eq!((&*without.uom, &*without.min, &*without.max), ("", "", ""));
    }

    #[test]
    fn rows_already_mapped_are_kept_as_they_are() {
        let edited = RawMappingRow {
            row: 2,
            device: "fixture-source".to_owned(),
            address: format!("nsu={PLC};s=StepUp"),
            site: "gis".to_owned(),
            unit: "u200".to_owned(),
            signal: "level".to_owned(),
            uom: "m".to_owned(),
            batch_role: "phase".to_owned(),
            ..RawMappingRow::default()
        };
        let other_device = RawMappingRow {
            row: 3,
            device: "plc-b".to_owned(),
            address: format!("nsu={PLC};s=Lonely"),
            ..RawMappingRow::default()
        };
        let merged = merge(
            vec![edited.clone(), other_device.clone()],
            "fixture-source",
            &found(),
            &[],
            &HashMap::new(),
            &suggest(),
        );
        // The edited row is untouched; the other device's row does not hide this device's
        // variable of the same address; only that one is added.
        let answers = |rows: &[RawMappingRow]| -> Vec<RawMappingRow> {
            rows.iter()
                .map(|r| RawMappingRow {
                    confidence: String::new(),
                    confidence_reason: String::new(),
                    ..r.clone()
                })
                .collect()
        };
        assert_eq!(answers(&merged.rows[..2]), [edited, other_device]);
        assert_eq!(merged.rows.len(), 3);
        assert_eq!(merged.rows[2].signal, "lonely");
        assert_eq!((merged.added, merged.kept), (1, 2));
    }

    #[test]
    fn confidence_is_recomputed_for_kept_rows_and_answers_are_kept() {
        let stale = RawMappingRow {
            device: "fixture-source".to_owned(),
            address: format!("nsu={PLC};s=StepUp"),
            area: "Salts Area".to_owned(),
            unit: "U200".to_owned(),
            equipment: "TK-201".to_owned(),
            equipment_class: "tank".to_owned(),
            signal: "level".to_owned(),
            signal_property: "level".to_owned(),
            uom: "m".to_owned(),
            status: "confirmed".to_owned(),
            confidence: "Low".to_owned(),
            confidence_reason: "No known pattern matched for: Area.".to_owned(),
            ..RawMappingRow::default()
        };
        let merged = merge(
            vec![stale.clone()],
            "fixture-source",
            &found()[..1],
            &[],
            &HashMap::new(),
            &suggest(),
        );
        let row = &merged.rows[0];
        assert_eq!(row.confidence, "Medium", "the PLC gave no units");
        assert!(
            row.confidence_reason.contains("no units"),
            "{}",
            row.confidence_reason
        );
        assert_eq!((&row.area, &row.status), (&stale.area, &stale.status));
    }

    #[test]
    fn open_rows_of_a_machine_take_its_confirmed_place_as_guesses() {
        let confirmed = RawMappingRow {
            device: "fixture-source".to_owned(),
            address: format!("nsu={PLC};s=Other"),
            area: "Salts Area".to_owned(),
            unit: "U200".to_owned(),
            equipment: "Basic".to_owned(),
            equipment_class: "tank".to_owned(),
            status: "confirmed".to_owned(),
            ..RawMappingRow::default()
        };
        let merged = merge(
            vec![confirmed],
            "fixture-source",
            &found()[..1],
            &[],
            &HashMap::new(),
            &suggest(),
        );
        let added = &merged.rows[1];
        assert_eq!(added.equipment, "Basic");
        assert_eq!((&*added.area, &*added.unit), ("Salts Area", "U200"));
        assert_eq!(added.equipment_class, "tank");
        assert!(added.is_guess("area") && added.is_guess("equipment_class"));
        assert_eq!(added.status, "suggested");
    }

    #[test]
    fn rows_for_variables_no_longer_found_are_not_lost_and_are_marked() {
        let gone = RawMappingRow {
            device: "fixture-source".to_owned(),
            address: format!("nsu={PLC};s=Removed"),
            signal: "removed".to_owned(),
            ..RawMappingRow::default()
        };
        let merged = merge(
            vec![gone.clone()],
            "fixture-source",
            &[],
            &[],
            &HashMap::new(),
            &suggest(),
        );
        assert_eq!(
            merged.rows,
            [RawMappingRow {
                not_found: "yes".to_owned(),
                confidence: "Low".to_owned(),
                confidence_reason: merged.rows[0].confidence_reason.clone(),
                ..gone.clone()
            }]
        );
        // Found again: the mark goes. A browse cut short at a limit proves nothing, and a row of
        // another device is not this browse's to judge.
        let marked = merged.rows[0].clone();
        let back = variable("Removed", &["Removed"]);
        let again = merge(
            vec![marked.clone()],
            "fixture-source",
            std::slice::from_ref(&back),
            &[],
            &HashMap::new(),
            &suggest(),
        );
        assert_eq!(again.rows[0].not_found, "");
        let partial = Suggest {
            complete: false,
            ..suggest()
        };
        let cut = merge(
            vec![gone.clone()],
            "fixture-source",
            &[],
            &[],
            &HashMap::new(),
            &partial,
        );
        assert_eq!(cut.rows[0].not_found, "");
        let other = merge(vec![gone], "other", &[], &[], &HashMap::new(), &suggest());
        assert_eq!(other.rows[0].not_found, "");
    }

    #[test]
    fn the_demo_plant_is_prefilled_by_tag_name_in_mixed_styles() {
        let (report, properties) = crate::demo_plant::browse().unwrap();
        let merged = merge(
            Vec::new(),
            crate::demo_plant::DEVICE,
            &report.variables,
            &report.skipped,
            &properties,
            &suggest(),
        );
        let find = |tail: &str| {
            merged
                .rows
                .iter()
                .find(|r| r.address.ends_with(tail))
                .unwrap_or_else(|| panic!("{tail}"))
        };
        let tank = find("TK-201.LT-201");
        assert_eq!(
            (
                tank.area.as_str(),
                tank.unit.as_str(),
                tank.equipment.as_str()
            ),
            ("Salts Area", "U200", "TK-201")
        );
        assert_eq!(
            (
                tank.signal.as_str(),
                tank.signal_property.as_str(),
                tank.uom.as_str()
            ),
            ("level", "level", "m")
        );
        assert_eq!(tank.instrument_tag, "LT-201");
        assert_eq!(tank.equipment_class, "tank");
        let pump = find("P-205.Speed");
        assert_eq!(
            (pump.equipment.as_str(), pump.equipment_class.as_str()),
            ("P-205", "pump")
        );
        assert_eq!(pump.signal_property, "speed");
        // A synonym sets Measures only: the Signal keeps the PLC's word.
        let running = find("P-205.Running");
        assert_eq!(
            (running.signal.as_str(), running.signal_property.as_str()),
            ("running", "state")
        );
        let reactor = find("R103_TEMP");
        assert_eq!(
            (reactor.equipment.as_str(), reactor.equipment_class.as_str()),
            ("R-103", "reactor")
        );
        assert_eq!(
            (reactor.signal.as_str(), reactor.signal_property.as_str()),
            ("temperature", "temperature")
        );
        assert_eq!(reactor.instrument_tag, "");
        let agitator = find("R103_AGIT_SPEED");
        assert_eq!(
            (
                agitator.instrument_tag.as_str(),
                agitator.signal_property.as_str()
            ),
            ("", "speed"),
            "AGIT is a word, not an instrument tag"
        );
        let flow = find("Instruments.FT-110");
        assert_eq!(
            (
                flow.equipment.as_str(),
                flow.signal.as_str(),
                flow.instrument_tag.as_str(),
                flow.signal_property.as_str()
            ),
            ("", "flow", "FT-110", "flow")
        );
        assert_eq!(find("PSH-300").signal_property, "pressure");
        // The batch unit's tags are batch tags of unit u300.
        for (tail, role) in [
            ("BatchId", "batch_id"),
            ("RecipeName", "recipe"),
            ("CurrentPhase", "phase"),
        ] {
            let row = find(tail);
            assert_eq!((row.batch_role.as_str(), row.unit.as_str()), (role, "U300"));
            assert_eq!(row.equipment, "", "a unit is not a machine");
        }
        // Spares and diagnostics stay Not sure, with "Suggest No: …" in Note; never No.
        for tail in ["Plant_Spare_01", "Diag.Counter"] {
            let row = find(tail);
            assert_eq!(
                (
                    row.equipment.as_str(),
                    row.equipment_class.as_str(),
                    row.signal_property.as_str()
                ),
                ("", "", "")
            );
            assert_eq!(row.status, "suggested", "{tail}");
            assert!(row.reason.starts_with("Suggest No: "), "{tail}");
        }
        assert_eq!(find("Batch.U300.CurrentPhase").signal, "current-phase");
        assert!(
            merged
                .rows
                .iter()
                .filter(|r| r.status == "suggested")
                .count()
                >= 14
        );
        assert_eq!(merged.rows.len(), report.variables.len());
    }

    #[test]
    fn the_demo_plant_workbook_round_trips_and_is_ready_for_an_engineer() {
        let (report, properties) = crate::demo_plant::browse().unwrap();
        let merged = merge(
            Vec::new(),
            crate::demo_plant::DEVICE,
            &report.variables,
            &report.skipped,
            &properties,
            &suggest(),
        );
        let schema = MappingSchema::current().for_standards(&Standards::all());
        let allowed = crate::ontology::allowed_values(None);
        let bytes = kyubi_mapping_xlsx::write_workbook(
            &schema,
            &WorkbookData {
                export: None,
                rows: merged.rows.clone(),
                ..WorkbookData::default()
            },
            &allowed,
        )
        .unwrap();
        let back = read_workbook(&schema, &bytes).unwrap();
        assert_eq!(back.rows.len(), merged.rows.len());
        for (a, b) in merged.rows.iter().zip(&back.rows) {
            assert_eq!(
                (
                    &a.address,
                    &a.area,
                    &a.unit,
                    &a.equipment,
                    &a.signal,
                    &a.signal_property
                ),
                (
                    &b.address,
                    &b.area,
                    &b.unit,
                    &b.equipment,
                    &b.signal,
                    &b.signal_property
                )
            );
            assert_eq!(a.guessed, b.guessed);
        }
    }

    #[test]
    fn the_export_time_is_written_in_utc_to_the_minute() {
        let at = |secs| std::time::UNIX_EPOCH + std::time::Duration::from_secs(secs);
        assert_eq!(utc_text(at(0)), "1970-01-01 00:00 UTC");
        assert_eq!(
            utc_text(at(951_782_400 + 3_600 * 23 + 60 * 59 + 59)),
            "2000-02-29 23:59 UTC"
        );
    }

    #[test]
    fn unreadable_variables_become_ignore_rows_with_a_reason() {
        let unreadable = |id: &str| BrowseIssue {
            resource: format!("source/{id}"),
            address: Some(format!("nsu={PLC};s={id}")),
            reason: "Read access denied by source".into(),
        };
        let folder = BrowseIssue {
            resource: "opaque-folder".into(),
            address: None,
            reason: "Folder discovery denied".into(),
        };
        let skipped = [unreadable("Secret"), folder, unreadable("Other")];
        let merged = merge(
            Vec::new(),
            "fixture-source",
            &found(),
            &skipped,
            &HashMap::new(),
            &suggest(),
        );
        assert_eq!(merged.ignored.len(), 2);
        let row = &merged.rows[merged.rows.len() - 2];
        assert_eq!(row.address, format!("nsu={PLC};s=Secret"));
        assert_eq!(row.status, "ignore");
        assert!(row.reason.contains("Read access denied"), "{}", row.reason);
        assert_eq!(merged.not_listed.len(), 1);
        assert!(merged.not_listed[0].contains("opaque-folder"));
        let bytes = write_mapping(&merged.rows).unwrap();
        assert_eq!(
            read_mapping(&bytes).unwrap().last().unwrap().reason,
            row.reason
        );
    }

    #[test]
    fn exporting_twice_adds_nothing() {
        let first = merge(
            Vec::new(),
            "fixture-source",
            &found(),
            &[],
            &HashMap::new(),
            &suggest(),
        );
        let bytes = write_mapping(&first.rows).unwrap();
        let second = merge(
            read_mapping(&bytes).unwrap(),
            "fixture-source",
            &found(),
            &[],
            &HashMap::new(),
            &suggest(),
        );
        assert_eq!((second.added, second.kept), (0, 2));
        assert_eq!(write_mapping(&second.rows).unwrap(), bytes);
    }

    fn export_args(out: Option<&str>, format: Option<MappingFormat>) -> MappingExportArgs {
        MappingExportArgs {
            device: Some("d".to_owned()),
            demo_plant: false,
            edge: None,
            format,
            out: out.map(PathBuf::from),
            keep: None,
        }
    }

    #[test]
    fn the_format_comes_from_the_flag_then_the_extension_and_a_workbook_needs_a_file() {
        let csv = |a| resolve_format(&a).unwrap();
        assert_eq!(csv(export_args(None, None)), MappingFormat::Csv);
        assert_eq!(csv(export_args(Some("m.csv"), None)), MappingFormat::Csv);
        assert_eq!(csv(export_args(Some("m.XLSX"), None)), MappingFormat::Xlsx);
        assert_eq!(
            csv(export_args(Some("m.xlsx"), Some(MappingFormat::Csv))),
            MappingFormat::Csv
        );
        let error = resolve_format(&export_args(None, Some(MappingFormat::Xlsx))).unwrap_err();
        assert!(error.to_string().contains("--out"), "{error}");
    }

    #[test]
    fn re_exporting_into_a_workbook_keeps_the_edits() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("m.xlsx");
        let edited = RawMappingRow {
            device: "d".into(),
            address: "nsu=urn:x;s=Tank1.Level".into(),
            site: "pbg".into(),
            area: "salts".into(),
            unit: "u200".into(),
            equipment: "tk-201".into(),
            signal: "level".into(),
            status: "confirmed".into(),
            equipment_class: "tank".into(),
            signal_property: "level".into(),
            ..RawMappingRow::default()
        };
        let allowed = crate::ontology::allowed_values(None);
        std::fs::write(
            &path,
            write_xlsx(std::slice::from_ref(&edited), &allowed).unwrap(),
        )
        .unwrap();
        let mut read = read_state(&MappingSchema::current(), &path).unwrap().0;
        assert_eq!(read.len(), 1);
        read[0].row = 0;
        assert_eq!(read, std::slice::from_ref(&edited));
        // The kept rows go through the same merge as the CSV: the edited row is untouched.
        let merged = merge(read, "d", &[], &[], &HashMap::new(), &suggest());
        assert_eq!(merged.rows.len(), 1);
        assert_eq!(merged.rows[0].status, "confirmed");
        assert_eq!(merged.kept, 1);
    }

    #[test]
    fn re_exporting_keeps_columns_the_engineers_added_in_csv_and_xlsx() {
        let mut edited = RawMappingRow {
            device: "d".into(),
            address: "nsu=urn:x;s=Tank1.Level".into(),
            status: "confirmed".into(),
            ..RawMappingRow::default()
        };
        edited.set_cell("Plant note", "check the span".into());
        let dir = tempfile::tempdir().unwrap();
        for (name, bytes) in [
            (
                "m.csv",
                write_mapping(std::slice::from_ref(&edited)).unwrap(),
            ),
            (
                "m.xlsx",
                write_xlsx(
                    std::slice::from_ref(&edited),
                    &crate::ontology::allowed_values(None),
                )
                .unwrap(),
            ),
        ] {
            let path = dir.path().join(name);
            std::fs::write(&path, bytes).unwrap();
            let merged = merge(
                read_state(&MappingSchema::current(), &path).unwrap().0,
                "d",
                &[],
                &[],
                &HashMap::new(),
                &suggest(),
            );
            assert_eq!(
                merged.rows[0].cell("Plant note"),
                "check the span",
                "{name}"
            );
            let again = if name.ends_with("csv") {
                write_mapping(&merged.rows).unwrap()
            } else {
                write_xlsx(&merged.rows, &crate::ontology::allowed_values(None)).unwrap()
            };
            std::fs::write(&path, again).unwrap();
            assert_eq!(
                read_state(&MappingSchema::current(), &path).unwrap().0[0].cell("Plant note"),
                "check the span"
            );
        }
    }

    #[test]
    fn a_failed_write_leaves_the_old_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mapping.csv");
        write_atomically(&path, b"old").unwrap();
        write_atomically(&path, b"new").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"new");
        let left: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(left, ["mapping.csv"], "no temporary file is left");
        let missing = dir.path().join("no-such-folder").join("mapping.csv");
        assert!(write_atomically(&missing, b"x").is_err());
    }

    #[test]
    fn a_second_export_to_the_same_file_fails_clearly_while_the_first_runs() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mapping.xlsx");
        let first = lock_destination(&path).unwrap();
        let message = lock_destination(&path).unwrap_err().to_string();
        assert!(message.contains("another export"), "{message}");
        // Another file is not held up.
        lock_destination(&dir.path().join("other.csv")).unwrap();
        drop(first);
        lock_destination(&path).unwrap();
    }

    #[test]
    fn concurrent_exports_never_mix_content() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mapping.csv");
        let contents: Vec<Vec<u8>> = (0..6u8).map(|i| vec![b'a' + i; 2_000_000]).collect();
        let start = std::sync::Arc::new(std::sync::Barrier::new(contents.len()));
        let writers: Vec<_> = contents
            .iter()
            .cloned()
            .map(|bytes| {
                let path = path.clone();
                let start = std::sync::Arc::clone(&start);
                std::thread::spawn(move || {
                    // As the command does: one attempt; a writer that finds the lock held fails
                    // clearly and writes nothing. How many win depends on timing, never the content.
                    start.wait();
                    match lock_destination(&path) {
                        Ok(_lock) => {
                            write_atomically(&path, &bytes).unwrap();
                            Some(bytes)
                        }
                        Err(e) => {
                            assert!(e.to_string().contains("another export"), "{e}");
                            None
                        }
                    }
                })
            })
            .collect();
        // Without the lock, writers still never mix: each has a temporary file of its own.
        let unlocked: Vec<_> = contents
            .iter()
            .cloned()
            .map(|bytes| {
                let path = dir.path().join("unlocked.csv");
                std::thread::spawn(move || write_atomically(&path, &bytes).unwrap())
            })
            .collect();
        let written: Vec<Vec<u8>> = writers
            .into_iter()
            .filter_map(|w| w.join().unwrap())
            .collect();
        for w in unlocked {
            w.join().unwrap();
        }
        assert!(!written.is_empty(), "the first writer always gets the lock");
        let locked = std::fs::read(&path).unwrap();
        assert!(written.contains(&locked), "mapping.csv holds mixed content");
        let unlocked = std::fs::read(dir.path().join("unlocked.csv")).unwrap();
        assert!(
            contents.contains(&unlocked),
            "unlocked.csv holds mixed content"
        );
    }

    #[test]
    fn the_kept_file_is_keep_then_out_then_the_one_beside_the_config() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("channels.toml");
        // The state folder is the test's own folder, never the working directory's data/.
        std::fs::write(
            &config,
            format!(
                "[edge]\nid = \"e\"\nstate_dir = {:?}\n",
                dir.path().display().to_string()
            ),
        )
        .unwrap();
        let beside = dir.path().join("mapping.csv");
        let out = dir.path().join("out.csv");
        let args = |out: Option<&PathBuf>, keep: Option<&PathBuf>| MappingExportArgs {
            device: Some("d".to_owned()),
            demo_plant: false,
            format: None,
            edge: None,
            out: out.cloned(),
            keep: keep.cloned(),
        };
        assert_eq!(kept_file(&config, &args(Some(&out), None)), None);
        std::fs::write(&beside, "").unwrap();
        assert_eq!(
            kept_file(&config, &args(Some(&out), None)),
            Some(beside.clone())
        );
        std::fs::write(&out, "").unwrap();
        assert_eq!(
            kept_file(&config, &args(Some(&out), None)),
            Some(out.clone())
        );
        let keep = dir.path().join("keep.csv");
        assert_eq!(
            kept_file(&config, &args(Some(&out), Some(&keep))),
            Some(keep)
        );
    }
}
