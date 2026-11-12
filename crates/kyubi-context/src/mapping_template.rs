//! Reviewed equipment patterns propose semantic bindings; never approvals or collection.
use crate::mapping_asset::{AssetKey, normalise_machine_type};
use crate::mapping_evidence::{EvidenceWeights, SimilarEquipmentGroup};
use crate::mapping_rules::{MappingStatus, RawMappingRow};
use crate::mapping_schema::MappingSchema;
use crate::mapping_suggest::suggest_segment;
use crate::mapping_workspace::{MappingWorkspace, SignalKey};
use crate::{DeviceId, PayloadEncoding};
use std::collections::{BTreeMap, BTreeSet};

/// A semantic field learned only from a reviewed Yes row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TemplateField {
    /// Name to propose within the target equipment.
    pub signal: String,
    /// Ontology measurement/property; empty for non-measurement fields.
    pub measure: String,
    /// Engineering unit. Conflicting nonempty target units require manual review.
    pub uom: String,
    /// Declared context role, if any.
    pub role: String,
    /// Exact reviewed wire encoding; no implicit type conversion.
    pub encoding: PayloadEncoding,
}
/// Named reviewed equipment pattern. It contains no source addresses or place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EquipmentTemplate {
    /// User-chosen name.
    pub name: String,
    /// Reviewed ontology class.
    pub class: String,
    /// Reviewed semantic roles, bounded to 256 per equipment.
    pub fields: Vec<TemplateField>,
}
/// Outcome for one template field; uncertainty stays explicit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TemplateOutcome {
    /// One unreviewed compatible source can receive a proposal.
    Match(SignalKey),
    /// No matching source was found.
    Missing,
    /// Multiple candidates, or one source would serve multiple roles.
    Ambiguous(Vec<SignalKey>),
    /// The candidate already has a Yes or No decision and is left unchanged.
    Reviewed(SignalKey),
    /// Encoding or nonempty units disagree; conversion is not inferred.
    Incompatible(Vec<SignalKey>),
}
/// One visible field-level result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TemplateMatch {
    /// The semantic role being proposed.
    pub field: TemplateField,
    /// Exact, missing, ambiguous, reviewed or incompatible outcome.
    pub outcome: TemplateOutcome,
}
/// Immutable preview. Acceptance checks every expected row before changing any.
#[derive(Debug, Clone)]
pub struct TemplateProposal {
    /// Pattern name.
    pub name: String,
    /// Full target equipment identity; source addresses never get rewritten.
    pub target: AssetKey,
    /// Target connection.
    pub device: DeviceId,
    /// Every template role, including unresolved roles.
    pub matches: Vec<TemplateMatch>,
    pub(crate) changes: Vec<(SignalKey, RawMappingRow, RawMappingRow)>,
}
/// Invalid patterns or stale previews are refused without partial changes.
#[derive(Debug, thiserror::Error)]
pub enum TemplateError {
    /// Pattern/equipment is invalid or has no reviewed roles.
    #[error("equipment template: {0}")]
    Invalid(String),
    /// Source or full equipment identity no longer exists.
    #[error("template source missing: {0:?}")]
    Missing(SignalKey),
    /// A row changed since preview; regenerate before accepting.
    #[error("template preview is stale at {0:?}; regenerate it; nothing changed")]
    Stale(SignalKey),
}
fn role_name(text: &str) -> String {
    crate::mapping_suggest::suggest_segment(text).unwrap_or_default()
}
impl EquipmentTemplate {
    /// Validate persisted patterns before proposing anything.
    pub fn validate(&self) -> Result<(), TemplateError> {
        if self.name.trim().is_empty()
            || self.name.chars().count() > 64
            || self.class.trim().is_empty()
            || self.fields.is_empty()
            || self.fields.len() > 256
        {
            return Err(TemplateError::Invalid(
                "name/class and 1..=256 reviewed fields are required".into(),
            ));
        }
        let mut names = BTreeSet::new();
        for field in &self.fields {
            if role_name(&field.signal).is_empty() || !names.insert(role_name(&field.signal)) {
                return Err(TemplateError::Invalid(
                    "signal roles must have distinct nonempty names".into(),
                ));
            }
        }
        Ok(())
    }
}
fn target(workspace: &MappingWorkspace, key: &SignalKey) -> Result<AssetKey, TemplateError> {
    workspace
        .review()
        .entries()
        .iter()
        .find(|e| SignalKey::of_row(&e.row).ok().as_ref() == Some(key))
        .and_then(|e| AssetKey::of(&e.row, workspace.review().schema()))
        .ok_or_else(|| TemplateError::Missing(key.clone()))
}
fn belongs(
    row: &RawMappingRow,
    device: &DeviceId,
    asset: &AssetKey,
    schema: &MappingSchema,
) -> bool {
    row.device == device.as_str() && AssetKey::of(row, schema).as_ref() == Some(asset)
}
/// Capture only Yes fields from the focused equipment, without changing it.
pub fn capture(
    workspace: &MappingWorkspace,
    key: &SignalKey,
    name: &str,
) -> Result<EquipmentTemplate, TemplateError> {
    let asset = target(workspace, key)?;
    let rows = workspace.review().snapshot().rows;
    let catalog = workspace.catalog();
    let mut fields = Vec::new();
    let mut classes = BTreeSet::new();
    for row in rows.iter().filter(|r| {
        belongs(r, &key.device, &asset, workspace.review().schema())
            && MappingStatus::parse(&r.status) == Some(MappingStatus::Confirmed)
    }) {
        let source = catalog
            .iter()
            .find(|c| c.device.as_str() == row.device && c.address.as_str() == row.address)
            .ok_or_else(|| TemplateError::Missing(key.clone()))?;
        classes.insert(normalise_machine_type(&row.equipment_class));
        fields.push(TemplateField {
            signal: row.signal.clone(),
            measure: row.signal_property.clone(),
            uom: row.uom.clone(),
            role: workspace
                .review()
                .schema()
                .role_field()
                .map_or(String::new(), |name| row.cell(name).to_owned()),
            encoding: source.encoding,
        });
    }
    if classes.len() != 1 {
        return Err(TemplateError::Invalid(
            "reviewed equipment needs one explicit consistent class".into(),
        ));
    }
    let result = EquipmentTemplate {
        name: name.trim().into(),
        class: classes.into_iter().next().unwrap_or_default(),
        fields,
    };
    result.validate()?;
    Ok(result)
}
/// Match role names first, otherwise measurement/batch role. Missing or ambiguous
/// roles are visible; reviewed answers and incompatible units/types are protected.
pub fn propose(
    workspace: &MappingWorkspace,
    template: &EquipmentTemplate,
    key: &SignalKey,
) -> Result<TemplateProposal, TemplateError> {
    template.validate()?;
    let asset = target(workspace, key)?;
    let rows = workspace.review().snapshot().rows;
    let catalog = workspace.catalog();
    let candidates = rows
        .iter()
        .filter(|r| belongs(r, &key.device, &asset, workspace.review().schema()))
        .collect::<Vec<_>>();
    if candidates.iter().any(|r| {
        !r.equipment_class.is_empty()
            && normalise_machine_type(&r.equipment_class) != normalise_machine_type(&template.class)
    }) {
        return Err(TemplateError::Invalid(
            "target class disagrees with reviewed pattern; no reclassification is inferred".into(),
        ));
    }
    let mut matches = Vec::new();
    let mut changes = Vec::new();
    for field in &template.fields {
        let exact = candidates
            .iter()
            .copied()
            .filter(|r| role_name(&r.signal) == role_name(&field.signal))
            .collect::<Vec<_>>();
        let found = if exact.is_empty() {
            candidates
                .iter()
                .copied()
                .filter(|r| {
                    (!field.role.is_empty()
                        && workspace
                            .review()
                            .schema()
                            .role_field()
                            .is_some_and(|name| r.cell(name) == field.role))
                        || (!field.measure.is_empty()
                            && role_name(&r.signal_property) == role_name(&field.measure))
                })
                .collect::<Vec<_>>()
        } else {
            exact
        };
        let identities = found
            .iter()
            .filter_map(|r| SignalKey::of_row(r).ok())
            .collect::<Vec<_>>();
        let outcome = if found.is_empty() {
            TemplateOutcome::Missing
        } else if found.len() > 1 {
            TemplateOutcome::Ambiguous(identities)
        } else {
            let row = found[0];
            let identity = identities[0].clone();
            let source = catalog
                .iter()
                .find(|c| SignalKey::of(c) == identity)
                .ok_or_else(|| TemplateError::Missing(identity.clone()))?;
            if MappingStatus::parse(&row.status) != Some(MappingStatus::Suggested) {
                TemplateOutcome::Reviewed(identity)
            } else if source.encoding != field.encoding
                || (!row.uom.is_empty() && !field.uom.is_empty() && row.uom != field.uom)
            {
                TemplateOutcome::Incompatible(identities)
            } else {
                let mut after = row.clone();
                after.signal = field.signal.clone();
                after.signal_property = field.measure.clone();
                if let Some(name) = workspace.review().schema().role_field() {
                    after.set_cell(name, field.role.clone());
                }
                if !field.uom.is_empty() {
                    after.uom = field.uom.clone();
                }
                if after.equipment_class.is_empty() {
                    after.equipment_class = template.class.clone();
                }
                after.status = MappingStatus::Suggested.as_str().into();
                changes.push((identity.clone(), row.clone(), after));
                TemplateOutcome::Match(identity)
            }
        };
        matches.push(TemplateMatch {
            field: field.clone(),
            outcome,
        });
    }
    // A source cannot silently satisfy two roles, even when each match was unique.
    let mut counts = BTreeMap::new();
    for (key, _, _) in &changes {
        *counts.entry(key.clone()).or_insert(0usize) += 1;
    }
    for matched in &mut matches {
        if let TemplateOutcome::Match(key) = &matched.outcome
            && counts.get(key).copied().unwrap_or(0) > 1
        {
            matched.outcome = TemplateOutcome::Ambiguous(vec![key.clone()]);
        }
    }
    changes.retain(|(key, _, _)| counts.get(key) == Some(&1));
    Ok(TemplateProposal {
        name: template.name.clone(),
        target: asset,
        device: key.device.clone(),
        matches,
        changes,
    })
}

/// Matches unconfirmed machines to confirmed machines by specificity-weighted Jaccard overlap of
/// their observed measures, returning matches with `jaccard_score >= min_jaccard` in descending
/// order.
pub fn discover_similar_equipment(
    rows: &[RawMappingRow],
    weights: &EvidenceWeights,
    min_jaccard: f64,
) -> Vec<SimilarEquipmentGroup> {
    #[derive(Default)]
    struct Machine {
        device: String,
        equipment: String,
        class: String,
        confirmed: bool,
        measures: BTreeSet<String>,
    }
    let mut machines: BTreeMap<(String, String), Machine> = BTreeMap::new();
    for row in rows {
        if MappingStatus::parse(&row.status) == Some(MappingStatus::Ignore) {
            continue;
        }
        let equipment = suggest_segment(row.equipment.trim())
            .unwrap_or_else(|| row.equipment.trim().to_lowercase());
        if equipment.is_empty() {
            continue;
        }
        let machine = machines
            .entry((row.device.clone(), equipment.clone()))
            .or_insert_with(|| Machine {
                device: row.device.clone(),
                equipment,
                ..Machine::default()
            });
        if MappingStatus::parse(&row.status) == Some(MappingStatus::Confirmed) {
            machine.confirmed = true;
        }
        let class = normalise_machine_type(&row.equipment_class);
        if machine.class.is_empty() && !class.is_empty() {
            machine.class = class;
        }
        let measure = row.signal_property.trim().to_lowercase();
        if !measure.is_empty() {
            machine.measures.insert(measure);
        }
    }
    let mut specificity: BTreeMap<String, f64> = BTreeMap::new();
    let mut points = |set: &mut dyn Iterator<Item = &String>| -> f64 {
        set.map(|m| {
            *specificity
                .entry(m.clone())
                .or_insert_with(|| weights.measure_specificity(m))
        })
        .sum()
    };
    let sources: Vec<&Machine> = machines
        .values()
        .filter(|m| m.confirmed && !m.class.is_empty() && !m.measures.is_empty())
        .collect();
    let mut found = Vec::new();
    for target in machines
        .values()
        .filter(|m| !m.confirmed && !m.measures.is_empty())
    {
        let mut best: Option<(f64, &Machine)> = None;
        for source in &sources {
            let shared = points(&mut source.measures.intersection(&target.measures));
            let all = points(&mut source.measures.union(&target.measures));
            let score = if all > 0.0 { shared / all } else { 0.0 };
            if best.is_none_or(|(top, _)| score > top) {
                best = Some((score, source));
            }
        }
        let Some((score, source)) = best else {
            continue;
        };
        if score < min_jaccard {
            continue;
        }
        found.push(SimilarEquipmentGroup {
            source_device: source.device.clone(),
            source_equipment: source.equipment.clone(),
            target_device: target.device.clone(),
            target_equipment: target.equipment.clone(),
            equipment_class: source.class.clone(),
            jaccard_score: score,
            shared_measures: source
                .measures
                .intersection(&target.measures)
                .cloned()
                .collect(),
        });
    }
    found.sort_by(|a, b| b.jaccard_score.total_cmp(&a.jaccard_score));
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mapping_ontology::fixture::ontology;

    fn row(equipment: &str, class: &str, measure: &str, status: &str) -> RawMappingRow {
        RawMappingRow {
            device: "plc".into(),
            equipment: equipment.into(),
            equipment_class: class.into(),
            signal_property: measure.into(),
            status: status.into(),
            ..RawMappingRow::default()
        }
    }

    #[test]
    fn weighted_jaccard_clusters_clones() {
        let weights = EvidenceWeights::from_ontology(&ontology(), 0.5);
        let mut rows = Vec::new();
        for m in ["level", "temperature", "speed"] {
            rows.push(row("U200.X201", "reactor", m, "confirmed"));
            rows.push(row("U300.X301", "", m, "suggested"));
        }
        for m in ["pressure", "speed"] {
            rows.push(row("U200.P205", "pump", m, "confirmed"));
        }
        let found = discover_similar_equipment(&rows, &weights, 0.0);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].target_equipment, "u300-x301");
        assert_eq!(found[0].source_equipment, "u200-x201");
        assert_eq!(found[0].equipment_class, "reactor");
        assert!(found[0].jaccard_score > 0.99);
        assert_eq!(found[0].shared_measures.len(), 3);
        let mut pumpish = rows.clone();
        pumpish.retain(|r| r.equipment != "U300.X301");
        for m in ["pressure", "flow"] {
            pumpish.push(row("U300.P305", "", m, "suggested"));
        }
        let found = discover_similar_equipment(&pumpish, &weights, 0.0);
        assert_eq!(found[0].source_equipment, "u200-p205", "{found:?}");
        let strict = discover_similar_equipment(&pumpish, &weights, 0.99);
        assert!(strict.is_empty(), "{strict:?}");
    }
}
