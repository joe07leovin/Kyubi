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
    /// Two or more parts are missing, or the tag looks like a spare or a diagnostic.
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

/// The parts a High tag has all of, by the words the workbook uses.
fn parts_missing<'a>(row: &RawMappingRow, schema: &'a MappingSchema) -> Vec<&'a str> {
    [
        "area",
        "unit",
        "equipment",
        "equipment_class",
        "signal",
        "signal_property",
    ]
    .into_iter()
    .filter_map(|key| schema.naming().get(key))
    .filter(|name| row.cell(name).is_empty())
    .map(|name| schema.label(name))
    .collect()
}

/// The confidence of the suggestions in `row` and why. `units_from_plc` is whether the PLC itself
/// gave the engineering units; `suggest_no` is the reason the tag looks like a spare or a
/// diagnostic, if it does.
pub fn assess(
    row: &RawMappingRow,
    units_from_plc: bool,
    suggest_no: Option<&str>,
    schema: &MappingSchema,
) -> (Confidence, String) {
    if let Some(why) = suggest_no {
        return (Confidence::Low, format!("{why} Suggest saying No."));
    }
    let missing = parts_missing(row, schema);
    match (missing.as_slice(), units_from_plc) {
        ([], true) => (
            Confidence::High,
            "Area, process unit, equipment, machine type, signal and measures all matched known patterns, and the PLC gave the units."
                .to_owned(),
        ),
        ([], false) => (
            Confidence::Medium,
            "Every part matched a known pattern, but the PLC gave no units.".to_owned(),
        ),
        ([one], _) => (
            Confidence::Medium,
            format!("No known pattern matched for: {one}."),
        ),
        (several, _) => (
            Confidence::Low,
            format!("No known pattern matched for: {}.", several.join(", ")),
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
