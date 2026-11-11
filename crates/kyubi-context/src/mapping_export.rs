//! Existing naming suggestions and merge semantics, independent of schema selection.
use crate::mapping_confidence::assess;
use crate::mapping_equipment::fill_from_confirmed;
use crate::mapping_ontology::{Ontology, unit_code};
use crate::mapping_prefill::{Known, Prefill, SiteRule, TagGuess};
use crate::mapping_rules::{MappingStatus, RawMappingRow};
use crate::mapping_schema::col;
use crate::mapping_suggest::{SuggestedPart, suggest_parts};
use kyubi_core::adapter_capabilities::BrowseIssue;
use kyubi_core::discovery::{BrowseVariable, EngineeringProperties};
use std::collections::{HashMap, HashSet};
/// The rows to write, and what was done.
#[derive(Debug, PartialEq)]
pub struct Merged {
    /// The retained and discovered rows.
    pub rows: Vec<RawMappingRow>,
    /// Rows for variables not yet mapped.
    pub added: usize,
    /// Rows that were already there.
    /// Number of retained rows.
    pub kept: usize,
    /// The rows added as `ignore` for variables that could not be read, with their reasons.
    pub ignored: Vec<RawMappingRow>,
    /// Nodes left out of the walk that have no address to write a row for (not Variables, or no
    /// `nsu=` address), each with its reason.
    pub not_listed: Vec<String>,
}

/// What the suggestions need besides the browse tree.
pub struct Suggest<'a> {
    /// `[edge] site`, empty if not configured.
    pub site: &'a str,
    /// The site's own rules: "a tag that contains this means that".
    pub rules: &'a [SiteRule],
    /// What the rows already confirmed say about places.
    pub known: &'a Known,
    /// Whether the browse covered the whole tree; only then is a mapped tag the PLC did not list
    /// "no longer found".
    pub complete: bool,
    /// The allowed equipment classes and signal properties.
    pub ontology: &'a Ontology,
}

/// The existing rows, unchanged and in their order, then a row for each variable not yet mapped
/// on `device`, then an `ignore` row with its reason for each Variable that could not be read.
/// Nothing found is left out without a row or a line in the summary.
pub fn merge(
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
pub fn reassess(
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
pub fn canonical(address: &str) -> String {
    address.to_owned()
}

impl<'a> Suggest<'a> {
    /// Bind naming inputs without privileging a hierarchy level.
    pub fn new(
        rules: &'a [SiteRule],
        known: &'a Known,
        ontology: &'a Ontology,
        complete: bool,
    ) -> Self {
        Self {
            site: "",
            rules,
            known,
            ontology,
            complete,
        }
    }
}
