//! How sure the export is about a tag's suggested parts (ADR 0009): High, Medium or Low, with the
//! reason in plain words. Engineers filter the workbook by it to approve the sure ones in bulk.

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
}
