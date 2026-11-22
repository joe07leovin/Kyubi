//! How sure the export is about a tag's suggested parts (ADR 0009): High, Medium or Low, with the
//! reason in plain words. Engineers filter the workbook by it to approve the sure ones in bulk.

use crate::mapping_evidence::EvidenceWeights;
use crate::mapping_rules::RawMappingRow;
use crate::mapping_schema::MappingSchema;

/// How much the export trusts what it suggested for one tag.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Confidence {
    /// Every part matched a known pattern and the PLC gave the units.
    High,
    /// One part is missing, or the PLC gave no units.
    Medium,
    /// Several completeness requirements are missing, or exclusion was proposed.
    Low,
}

impl Confidence {
    /// The word written in the file and the workbook.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::High => "High",
            Self::Medium => "Medium",
            Self::Low => "Low",
        }
    }
}

/// Assess captured fields in pack order; absence is explicit and never a naming fallback.
pub fn assess(
    row: &RawMappingRow,
    units_from_plc: bool,
    suggest_no: Option<&str>,
    schema: &MappingSchema,
) -> (Confidence, String) {
    let naming = schema.namer();
    if naming.data().fields.is_empty() {
        return (Confidence::Low, "Naming is not configured.".into());
    }
    if naming.data().confidence_fields.is_empty() {
        return (Confidence::Low, "Confidence is not configured.".into());
    }
    let copy = &naming.data().wording;
    if let Some(reason) = suggest_no {
        return (Confidence::Low, copy.excluded.replace("{reason}", reason));
    }
    let missing: Vec<&str> = naming
        .data()
        .confidence_fields
        .iter()
        .filter(|field| naming.declares(field) && row.cell(field).is_empty())
        .map(|field| schema.label(field))
        .collect();
    match (missing.as_slice(), units_from_plc) {
        ([], true) => (Confidence::High, copy.complete.clone()),
        ([], false) => (Confidence::Medium, copy.no_units.clone()),
        ([_], _) => (
            Confidence::Medium,
            copy.missing.replace("{fields}", &missing.join(", ")),
        ),
        (_, _) => (
            Confidence::Low,
            copy.missing.replace("{fields}", &missing.join(", ")),
        ),
    }
}

/// Shipped value from config/evidence-policy.toml (build time).
const RARE: f64 = crate::mapping_evidence::RARE_SHARE;

/// Evaluates row confidence with ontology evidence weights: downgrades prohibited or rare
/// `(class, measure)` pairs (`theta < 0.05`) to `Low`, and caps sensor-inferred equipment classes
/// at `Medium` until confirmed.
pub fn assess_with_evidence(
    row: &RawMappingRow,
    units_from_plc: bool,
    suggest_no: Option<&str>,
    schema: &MappingSchema,
    weights: &EvidenceWeights,
    class_from_sensors: bool,
) -> (Confidence, String) {
    let (level, why) = assess(row, units_from_plc, suggest_no, schema);
    if suggest_no.is_some() {
        return (level, why);
    }
    let class = row.equipment_class.trim().to_lowercase();
    let measure = row.signal_property.trim().to_lowercase();
    if !class.is_empty() && !measure.is_empty() && weights.theta(&class, &measure) < RARE {
        return (
            Confidence::Low,
            format!(
                "A {class} rarely has {measure} (ontology rules and confirmed machines); check the machine type or the measure."
            ),
        );
    }
    if class_from_sensors {
        let note = "Machine type guessed from the machine's sensor set; please confirm.";
        return match level {
            Confidence::High => (Confidence::Medium, note.to_owned()),
            other => (other, format!("{why} {note}")),
        };
    }
    (level, why)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn full() -> RawMappingRow {
        RawMappingRow {
            equipment: "TK-201".into(),
            equipment_class: "tank".into(),
            signal: "level".into(),
            signal_property: "level".into(),
            ..RawMappingRow::default()
        }
        .with_cells([("area", "Salts Area".into()), ("unit", "U200".into())])
    }

    #[test]
    fn high_needs_every_part_and_units_from_the_plc() {
        let (level, why) = assess(&full(), true, None, &crate::test_schema::schema());
        assert_eq!(level, Confidence::High);
        assert!(why.contains("PLC gave the units"), "{why}");
    }

    #[test]
    fn missing_units_or_one_part_is_medium_two_parts_is_low() {
        assert_eq!(
            assess(&full(), false, None, &crate::test_schema::schema()).0,
            Confidence::Medium
        );
        let mut one = full();
        one.set_cell("unit", String::new());
        let (level, why) = assess(&one, true, None, &crate::test_schema::schema());
        assert_eq!(level, Confidence::Medium);
        assert!(why.contains("Process unit"), "{why}");
        let mut two = one.clone();
        two.equipment_class.clear();
        let (level, why) = assess(&two, true, None, &crate::test_schema::schema());
        assert_eq!(level, Confidence::Low);
        assert!(why.contains("Process unit, Machine type"), "{why}");
    }

    #[test]
    fn a_spare_or_diagnostic_is_low_whatever_else_matched() {
        let (level, why) = assess(
            &full(),
            true,
            Some("Looks like a counter, not a process signal."),
            &crate::test_schema::schema(),
        );
        assert_eq!(level, Confidence::Low);
        assert!(why.contains("counter"), "{why}");
    }

    fn weights() -> EvidenceWeights {
        use crate::mapping_ontology::{Ontology, Term};
        let mut tank = Term::new("tank");
        tank.must_have = vec!["level".into()];
        tank.cannot_have = vec!["speed".into()];
        let properties = ["level", "speed"].into_iter().map(Term::new).collect();
        EvidenceWeights::from_ontology(&Ontology::new(vec![tank], properties, Vec::new()), 0.5)
    }

    #[test]
    fn a_measure_the_type_rarely_has_is_low() {
        let schema = crate::test_schema::schema();
        let mut row = full();
        row.signal_property = "speed".into();
        let (level, why) = assess_with_evidence(&row, true, None, &schema, &weights(), false);
        assert_eq!(level, Confidence::Low);
        assert!(why.contains("rarely has speed"), "{why}");
        assert_eq!(
            assess_with_evidence(&full(), true, None, &schema, &weights(), false).0,
            Confidence::High
        );
    }

    #[test]
    fn a_type_guessed_from_sensors_is_never_high() {
        let schema = crate::test_schema::schema();
        let (level, why) = assess_with_evidence(&full(), true, None, &schema, &weights(), true);
        assert_eq!(level, Confidence::Medium);
        assert!(why.contains("sensor set"), "{why}");
    }
}
