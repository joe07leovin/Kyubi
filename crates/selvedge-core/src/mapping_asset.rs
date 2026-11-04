//! The one key for a piece of equipment (an asset): site, area, unit and equipment, each in the
//! normalised form the ISA-95 path uses. Validation, the Equipment summary and `model show` all
//! identify an asset through [`AssetKey`], so they cannot disagree about which rows are one machine.

use std::fmt;

use crate::error::ValueError;
use crate::mapping::Isa95Segment;
use crate::mapping_rules::RawMappingRow;
use crate::mapping_suggest::suggest_segment;

/// A path part as the ISA-95 path spells it: engineers type `TK 201` or `Salts Area`; the path
/// form (`tk-201`, `salts-area`) is made here, once.
pub fn path_segment(value: &str) -> Result<Isa95Segment, ValueError> {
    Isa95Segment::new(value).or_else(|_| {
        suggest_segment(value).map_or_else(|| Isa95Segment::new(value), Isa95Segment::new)
    })
}

/// [`path_segment`] as text, for a part that may be blank or unusable: blank stays blank, and a
/// text that cannot be a segment is compared trimmed and lower-cased.
pub fn normalise_part(value: &str) -> String {
    let value = value.trim();
    if value.is_empty() {
        return String::new();
    }
    path_segment(value).map_or_else(|_| value.to_lowercase(), |s| s.as_str().to_owned())
}

/// One piece of equipment: site, area, unit and equipment, normalised.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct AssetKey {
    /// Normalised site.
    pub site: String,
    /// Normalised area.
    pub area: String,
    /// Normalised process unit.
    pub unit: String,
    /// Normalised equipment name.
    pub equipment: String,
}

impl AssetKey {
    /// The key from the four raw parts.
    pub fn new(site: &str, area: &str, unit: &str, equipment: &str) -> Self {
        Self {
            site: normalise_part(site),
            area: normalise_part(area),
            unit: normalise_part(unit),
            equipment: normalise_part(equipment),
        }
    }

    /// The asset a row is on; `None` for a row with no equipment.
    pub fn of(row: &RawMappingRow) -> Option<Self> {
        let key = Self::new(&row.site, &row.area, &row.unit, &row.equipment);
        (!key.equipment.is_empty()).then_some(key)
    }
}

impl fmt::Display for AssetKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}/{}/{}/{}",
            self.site, self.area, self.unit, self.equipment
        )
    }
}

/// A machine type compared the way the ontology words are: trimmed, without regard to case.
pub fn normalise_machine_type(value: &str) -> String {
    value.trim().to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(site: &str, area: &str, unit: &str, equipment: &str) -> RawMappingRow {
        RawMappingRow {
            site: site.into(),
            area: area.into(),
            unit: unit.into(),
            equipment: equipment.into(),
            ..RawMappingRow::default()
        }
    }

    #[test]
    fn spellings_of_one_asset_give_one_key() {
        let a = AssetKey::of(&row("PBG", "Salts Area", "U200", "TK 201")).unwrap();
        let b = AssetKey::of(&row(" pbg ", "salts-area", "u200", "tk-201")).unwrap();
        assert_eq!(a, b);
        assert_eq!(a.to_string(), "pbg/salts-area/u200/tk-201");
    }

    #[test]
    fn the_site_is_part_of_the_key() {
        let a = AssetKey::of(&row("pbg", "salts", "u200", "tk-201"));
        let b = AssetKey::of(&row("ber", "salts", "u200", "tk-201"));
        assert_ne!(a, b);
    }

    #[test]
    fn a_row_without_equipment_is_on_no_asset() {
        assert_eq!(AssetKey::of(&row("pbg", "salts", "u200", "  ")), None);
    }

    #[test]
    fn the_key_part_is_the_path_segment() {
        for text in ["TK 201", "Salts Area", "u200", "Größe"] {
            assert_eq!(
                normalise_part(text),
                path_segment(text).unwrap().as_str(),
                "{text}"
            );
        }
    }

    #[test]
    fn an_unusable_part_is_compared_trimmed_and_lower_cased() {
        assert_eq!(normalise_part(" ??? "), "???");
        assert_eq!(normalise_part(" ÄÖ "), normalise_part("äö"));
    }
}
