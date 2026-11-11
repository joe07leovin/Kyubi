//! Entity identity uses ordered field names from the captured schema.
use crate::{RawMappingRow, mapping_schema::MappingSchema};
use std::fmt;

/// Human name normalization for open ontology labels and comparisons.
pub fn normalise_part(value: &str, naming: &crate::naming_pack::Naming) -> String {
    naming
        .normalize(value.trim(), usize::MAX)
        .unwrap_or_else(|| value.trim().to_lowercase())
}
/// One owning entity, including every pack-declared ancestor field.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct AssetKey {
    /// Ordered declared field/value pairs, never an assumed hierarchy.
    pub parts: Vec<(String, String)>,
}
impl AssetKey {
    /// Identity from already-normalized named components.
    pub fn new(parts: Vec<(String, String)>) -> Self {
        Self { parts }
    }
    /// No owning entity is inferred when the pack declares none or the owner is empty.
    pub fn of(row: &RawMappingRow, schema: &MappingSchema) -> Option<Self> {
        let owner = schema.owner_field()?;
        if row.cell(owner).trim().is_empty() {
            return None;
        }
        Some(Self::new(
            schema
                .entity_fields()
                .iter()
                .map(|field| (field.clone(), schema.normalized(field, row.cell(field))))
                .collect(),
        ))
    }
}
impl fmt::Display for AssetKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(
            &self
                .parts
                .iter()
                .map(|(_, value)| value.as_str())
                .collect::<Vec<_>>()
                .join("/"),
        )
    }
}
/// An open ontology label is compared without regard to case or surrounding whitespace.
pub fn normalise_machine_type(value: &str) -> String {
    value.trim().to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(site: &str, area: &str, unit: &str, equipment: &str) -> RawMappingRow {
        RawMappingRow {
            equipment: equipment.into(),
            ..RawMappingRow::default()
        }
        .with_cells([
            ("site", site.into()),
            ("area", area.into()),
            ("unit", unit.into()),
        ])
    }

    #[test]
    fn spellings_of_one_asset_give_one_key() {
        let a = AssetKey::of(
            &row("PBG", "Salts Area", "U200", "TK 201"),
            &crate::test_schema::schema(),
        )
        .unwrap();
        let b = AssetKey::of(
            &row(" pbg ", "salts-area", "u200", "tk-201"),
            &crate::test_schema::schema(),
        )
        .unwrap();
        assert_eq!(a, b);
        assert_eq!(a.to_string(), "pbg/salts-area/u200/tk-201");
    }

    #[test]
    fn the_site_is_part_of_the_key() {
        let a = AssetKey::of(
            &row("pbg", "salts", "u200", "tk-201"),
            &crate::test_schema::schema(),
        );
        let b = AssetKey::of(
            &row("ber", "salts", "u200", "tk-201"),
            &crate::test_schema::schema(),
        );
        assert_ne!(a, b);
    }

    #[test]
    fn a_row_without_equipment_is_on_no_asset() {
        assert_eq!(
            AssetKey::of(
                &row("pbg", "salts", "u200", "  "),
                &crate::test_schema::schema()
            ),
            None
        );
    }

    #[test]
    fn the_key_part_is_the_path_segment() {
        for text in ["TK 201", "Salts Area", "u200", "Größe"] {
            assert_eq!(
                normalise_part(text, &crate::test_schema::naming()),
                crate::test_schema::schema().normalized("equipment", text),
                "{text}"
            );
        }
    }

    #[test]
    fn an_unusable_part_is_compared_trimmed_and_lower_cased() {
        assert_eq!(
            normalise_part(" ??? ", &crate::test_schema::naming()),
            "???"
        );
        assert_eq!(
            normalise_part(" ÄÖ ", &crate::test_schema::naming()),
            normalise_part("äö", &crate::test_schema::naming())
        );
    }
}
