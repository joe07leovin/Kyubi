//! Existing naming suggestions and merge semantics, independent of schema selection.
use crate::mapping_confidence::assess_with_evidence;
use crate::mapping_equipment::{fill_from_confirmed, infer_equipment_classes};
use crate::mapping_evidence::{EvidenceWeights, SiteEvidenceInput, check_equipment_rules};
use crate::mapping_ontology::Ontology;
use crate::mapping_prefill::{Known, Prefill, SiteRule};
use crate::mapping_rules::{MappingStatus, RawMappingRow};
use crate::mapping_schema::MappingSchema;
use crate::mapping_suggest::suggest_segment;
use kyubi_adapter_contract::adapter_capabilities::BrowseIssue;
use kyubi_adapter_contract::discovery::{BrowseVariable, EngineeringProperties};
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
    /// Captured active schema, injected by the composition root.
    pub schema: &'a MappingSchema,
    /// The naming rules: "a tag that contains this means that".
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
    let exceptions = check_equipment_rules(suggest.ontology, &existing);
    let site = suggest
        .schema
        .defaults()
        .get(
            suggest
                .schema
                .naming()
                .get("evidence_scope")
                .map(String::as_str)
                .unwrap_or(""),
        )
        .map(String::as_str)
        .unwrap_or("");
    let weights = EvidenceWeights::recompute(
        suggest.ontology,
        &[SiteEvidenceInput {
            site,
            rows: &existing,
            exceptions: &exceptions,
        }],
        suggest.schema.evidence().site_cap,
        suggest.schema.evidence().shrinkage_gamma,
    );
    let kept = existing.len();
    let mapped: HashSet<(String, String)> = existing
        .iter()
        .map(|r| (r.device.clone(), canonical(&r.address)))
        .collect();
    let mut rows = existing;
    for row in rows.iter_mut().filter(|r| r.device == device) {
        if let Some(variable) = variables.iter().find(|v| v.node == row.address) {
            crate::source_names::browse_metadata(row, variable);
        }
    }
    let mut added = 0;
    for variable in variables {
        if mapped.contains(&(device.to_owned(), variable.node.to_string())) {
            continue;
        }
        let mut row = RawMappingRow {
            device: device.to_owned(),
            address: variable.node.to_string(),
            status: MappingStatus::Suggested.as_str().to_owned(),
            display_name: variable.display_name.clone(),
            tag_name: variable.name.clone(),
            ..RawMappingRow::default()
        };
        Prefill::new(
            suggest.ontology,
            suggest.rules,
            suggest.known,
            suggest.schema,
        )
        .with_weights(&weights)
        .fill_row(&mut row, variable, properties.get(&variable.node));
        crate::source_names::browse_metadata(&mut row, variable);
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
    for row in rows.iter_mut().skip(kept) {
        for (name, value) in suggest.schema.defaults() {
            if suggest.schema.column(name, None).is_some() && row.cell(name).is_empty() {
                row.set_cell(name, value.clone());
            }
        }
    }
    // One machine, one place: open rows take the shared fields an engineer confirmed for it.
    fill_from_confirmed(&mut rows, suggest.schema);
    let inferred: HashSet<(String, String)> = infer_equipment_classes(
        &mut rows,
        suggest.ontology,
        &weights,
        suggest.schema.evidence().tversky_min_score,
    )
    .into_iter()
    .map(|ic| (ic.device, ic.equipment))
    .collect();
    reassess_with_evidence(
        &mut rows,
        device,
        variables,
        properties,
        suggest.schema,
        &weights,
        &inferred,
    );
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
    schema: &MappingSchema,
) {
    let weights = EvidenceWeights::from_ontology(
        &Ontology::new(Vec::new(), Vec::new(), Vec::new()),
        schema.evidence().shrinkage_gamma,
    );
    reassess_with_evidence(
        rows,
        device,
        variables,
        properties,
        schema,
        &weights,
        &HashSet::new(),
    );
}

fn reassess_with_evidence(
    rows: &mut [RawMappingRow],
    device: &str,
    variables: &[BrowseVariable],
    properties: &HashMap<String, EngineeringProperties>,
    schema: &MappingSchema,
    weights: &EvidenceWeights,
    inferred_machines: &HashSet<(String, String)>,
) {
    for row in rows.iter_mut() {
        let status = MappingStatus::parse(&row.status);
        if status == Some(MappingStatus::Ignore) {
            continue;
        }
        let browsed = (row.device == device)
            .then_some(row.address.as_str())
            .filter(|node| variables.iter().any(|v| v.node == *node));
        let units_from_plc = browsed.map_or(
            !row.cell(&schema.namer().data().targets.units).is_empty(),
            |node| properties.get(node).is_some_and(|p| p.unit.is_some()),
        );
        let suggest_no = (status != Some(MappingStatus::Confirmed))
            .then(|| {
                (!schema.namer().data().wording.exclusion_prefix.is_empty())
                    .then(|| {
                        row.reason
                            .strip_prefix(&schema.namer().data().wording.exclusion_prefix)
                    })
                    .flatten()
            })
            .flatten()
            .map(str::to_owned);
        let norm_eq = suggest_segment(row.equipment.trim())
            .unwrap_or_else(|| row.equipment.trim().to_lowercase());
        let class_from_sensors = status != Some(MappingStatus::Confirmed)
            && inferred_machines.contains(&(row.device.clone(), norm_eq));
        let (confidence, why) = assess_with_evidence(
            row,
            units_from_plc,
            suggest_no.as_deref(),
            schema,
            weights,
            class_from_sensors,
        );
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
        schema: &'a MappingSchema,
    ) -> Self {
        Self {
            schema,
            rules,
            known,
            ontology,
            complete,
        }
    }
}
