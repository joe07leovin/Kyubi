//! What an import changes (ADR 0009): the mapped rows of the stored mapping against the mapped
//! rows of the file, as added, changed and removed mappings. Pure: the import hands in both sets
//! (rows with "Use it?" = Yes) and prints the result before it asks to apply.
//!
//! A mapping is identified by its tag (`device` and `address`). Two rows are the same mapping when
//! every column that gives it meaning is the same once written the way it is stored (a name as its
//! segment, a number as a number); the review columns (`status`, `display_name`, `reason`,
//! `guessed`, `not_found`) are not part of the meaning.

use std::collections::HashMap;
use std::fmt;

use crate::mapping_rules::RawMappingRow;
use crate::mapping_schema::{MappingSchema, col};
use crate::mapping_suggest::suggest_segment;

/// Columns that say who and when, not what the mapping is.
const NOT_MEANING: [&str; 8] = [
    col::DEVICE,
    col::ADDRESS,
    col::STATUS,
    col::DISPLAY_NAME,
    col::TAG_NAME,
    col::REASON,
    col::GUESSED,
    col::NOT_FOUND,
];

/// A tag as the PLC names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TagRef {
    /// The row's device.
    pub device: String,
    /// The row's address.
    pub address: String,
    /// Adapter-supplied display name, or the raw address.
    pub name: String,
}

impl fmt::Display for TagRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ({})", self.name, self.device)
    }
}

/// One mapped tag and where it sits, for the lists of added and removed mappings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MappedTag {
    /// The tag.
    pub tag: TagRef,
    /// Where it sits, as `site/area/unit/equipment/signal` with the empty parts left out.
    pub place: String,
}

impl fmt::Display for MappedTag {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.place.is_empty() {
            write!(f, "{}", self.tag)
        } else {
            write!(f, "{} -> {}", self.tag, self.place)
        }
    }
}

/// One cell that differs, by the column's plain header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldChange {
    /// The column's plain header (`Signal`, `Eng. units`).
    pub header: String,
    /// The stored value; empty if there was none.
    pub before: String,
    /// The value in the file; empty if none.
    pub after: String,
}

impl fmt::Display for FieldChange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let show = |v: &str| {
            if v.is_empty() {
                "(empty)".to_owned()
            } else {
                format!("{v:?}")
            }
        };
        write!(
            f,
            "{}: {} -> {}",
            self.header,
            show(&self.before),
            show(&self.after)
        )
    }
}

/// A mapped tag whose cells changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangedTag {
    /// The tag.
    pub tag: TagRef,
    /// Each cell that differs, in the schema's column order.
    pub fields: Vec<FieldChange>,
}

impl fmt::Display for ChangedTag {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let fields: Vec<String> = self.fields.iter().map(ToString::to_string).collect();
        write!(f, "{}: {}", self.tag, fields.join("; "))
    }
}

/// The difference between two sets of mapped rows.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MappingChanges {
    /// In the file, not stored: new mappings.
    pub added: Vec<MappedTag>,
    /// In both, with different cells.
    pub changed: Vec<ChangedTag>,
    /// Stored, not in the file: mappings that stop.
    pub removed: Vec<MappedTag>,
}

impl MappingChanges {
    /// Whether nothing is added, changed or removed.
    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.changed.is_empty() && self.removed.is_empty()
    }
}

/// A cell the way it is stored, so two spellings of one value are not a change: names as their
/// segment, numbers as numbers, everything else trimmed.
fn stored_form(name: &str, value: &str) -> String {
    let value = value.trim();
    match name {
        col::SITE | col::AREA | col::UNIT | col::EQUIPMENT | col::SIGNAL => {
            suggest_segment(value).unwrap_or_else(|| value.to_owned())
        }
        col::MIN | col::MAX => value
            .parse::<f64>()
            .map_or_else(|_| value.to_owned(), |n| n.to_string()),
        col::BATCH_ROLE if value == "none" => String::new(),
        _ => value.to_owned(),
    }
}

fn place_of(row: &RawMappingRow) -> String {
    [col::SITE, col::AREA, col::UNIT, col::EQUIPMENT, col::SIGNAL]
        .iter()
        .map(|name| stored_form(name, row.cell(name)))
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("/")
}

fn key(row: &RawMappingRow) -> (String, String) {
    (row.device.trim().to_owned(), row.address.trim().to_owned())
}

fn tag_ref(row: &RawMappingRow) -> TagRef {
    let (device, address) = key(row);
    TagRef {
        device,
        address,
        name: row.source_name().to_owned(),
    }
}

/// What importing `new` over `old` changes. Both are the mapped rows only (the caller has left out
/// every row that is not "Yes"). Lists are in the file's order for added and changed, and in the
/// stored order for removed.
pub fn diff_mappings(
    schema: &MappingSchema,
    old: &[RawMappingRow],
    new: &[RawMappingRow],
) -> MappingChanges {
    let old_by_tag: HashMap<(String, String), &RawMappingRow> =
        old.iter().map(|r| (key(r), r)).collect();
    let new_tags: HashMap<(String, String), &RawMappingRow> =
        new.iter().map(|r| (key(r), r)).collect();
    let columns: Vec<_> = schema
        .flat_columns()
        .into_iter()
        .filter(|c| !NOT_MEANING.contains(&c.name.as_str()))
        .collect();
    let mut changes = MappingChanges::default();
    for row in new {
        let Some(before) = old_by_tag.get(&key(row)) else {
            changes.added.push(MappedTag {
                tag: tag_ref(row),
                place: place_of(row),
            });
            continue;
        };
        let fields: Vec<FieldChange> = columns
            .iter()
            .filter_map(|column| {
                let was = stored_form(&column.name, before.cell(&column.name));
                let now = stored_form(&column.name, row.cell(&column.name));
                (was != now).then(|| FieldChange {
                    header: column.header.clone(),
                    before: was,
                    after: now,
                })
            })
            .collect();
        if !fields.is_empty() {
            changes.changed.push(ChangedTag {
                tag: tag_ref(row),
                fields,
            });
        }
    }
    for row in old {
        if !new_tags.contains_key(&key(row)) {
            changes.removed.push(MappedTag {
                tag: tag_ref(row),
                place: place_of(row),
            });
        }
    }
    changes
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(address: &str, equipment: &str, signal: &str) -> RawMappingRow {
        RawMappingRow {
            device: "plc".into(),
            address: format!("nsu=x;s={address}"),
            tag_name: address.into(),
            site: "pbg".into(),
            area: "salts".into(),
            unit: "u200".into(),
            equipment: equipment.into(),
            signal: signal.into(),
            status: "confirmed".into(),
            ..RawMappingRow::default()
        }
    }

    fn diff(old: &[RawMappingRow], new: &[RawMappingRow]) -> MappingChanges {
        diff_mappings(&MappingSchema::current(), old, new)
    }

    #[test]
    fn the_same_rows_change_nothing() {
        let rows = [row("TK201.Level", "tk-201", "level")];
        assert!(diff(&rows, &rows).is_empty());
        assert!(diff(&[], &[]).is_empty());
    }

    #[test]
    fn a_new_tag_is_added_and_a_dropped_one_removed() {
        let old = [row("A", "tk-201", "level"), row("B", "tk-201", "temp")];
        let new = [row("B", "tk-201", "temp"), row("C", "p-205", "speed")];
        let changes = diff(&old, &new);
        assert_eq!(changes.added.len(), 1);
        assert_eq!(
            changes.added[0].to_string(),
            "C (plc) -> pbg/salts/u200/p-205/speed"
        );
        assert_eq!(changes.removed.len(), 1);
        assert_eq!(changes.removed[0].tag.address, "nsu=x;s=A");
        assert!(changes.changed.is_empty());
    }

    #[test]
    fn a_changed_cell_is_named_by_its_plain_header_with_before_and_after() {
        let old = [row("A", "tk-201", "level")];
        let mut now = row("A", "tk-201", "level");
        now.signal = "tank-level".into();
        now.uom = "m".into();
        let changes = diff(&old, &[now]);
        assert_eq!(changes.changed.len(), 1);
        assert_eq!(
            changes.changed[0].to_string(),
            "A (plc): Signal: \"level\" -> \"tank-level\"; Eng. units: (empty) -> \"m\""
        );
    }

    #[test]
    fn another_spelling_of_the_same_value_is_not_a_change() {
        let old = [row("A", "tk-201", "level")];
        let mut now = row("A", "TK 201", "Level");
        now.min = "0".into();
        let mut was = old[0].clone();
        was.min = "0.0".into();
        assert!(diff(&[was], &[now]).is_empty());
        // The review columns are not part of the meaning.
        let mut reviewed = old[0].clone();
        reviewed.display_name = "Tank".into();
        reviewed.guessed = "area=salts".into();
        assert!(diff(&old, &[reviewed]).is_empty());
    }

    #[test]
    fn a_batch_role_of_none_is_no_role() {
        let old = [row("A", "u300", "phase")];
        let mut now = old[0].clone();
        now.batch_role = "none".into();
        assert!(diff(&old, &[now]).is_empty());
    }
}
