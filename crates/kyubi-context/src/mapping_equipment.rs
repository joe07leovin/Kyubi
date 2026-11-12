//! One machine, consistent rows: the rows of one equipment (device + equipment name) should agree
//! on declared shared fields. [`fill_from_confirmed`] pre-fills the open rows from
//! what an engineer confirmed; [`disagreements`] names the rows that still differ.

use std::collections::BTreeSet;
use std::fmt;

use crate::mapping_evidence::{EvidenceWeights, part_classes_in};
use crate::mapping_ontology::Ontology;
use crate::mapping_rules::{MappingStatus, RawMappingRow};
use crate::mapping_schema::{MappingSchema, col};
use crate::mapping_suggest::suggest_segment;

/// A device-qualified owner label for propagation across unresolved ancestor fields.
fn key(row: &RawMappingRow, schema: &MappingSchema) -> Option<(String, String)> {
    let field = schema.owner_field()?;
    let owner = schema.normalized(field, row.cell(field));
    (!owner.is_empty()).then(|| (row.device.clone(), owner))
}
fn compared(row: &RawMappingRow, column: &str, schema: &MappingSchema) -> String {
    schema.normalized(column, row.cell(column))
}

fn status(row: &RawMappingRow) -> Option<MappingStatus> {
    MappingStatus::parse(&row.status)
}

/// Machines in the order their first row appears, with the indexes of their rows. Rows answered
/// No are on no machine.
fn machines(rows: &[RawMappingRow], schema: &MappingSchema) -> Vec<((String, String), Vec<usize>)> {
    let mut out: Vec<((String, String), Vec<usize>)> = Vec::new();
    for (at, row) in rows.iter().enumerate() {
        if status(row) == Some(MappingStatus::Ignore) {
            continue;
        }
        let Some(key) = key(row, schema) else {
            continue;
        };
        match out.iter_mut().find(|(k, _)| *k == key) {
            Some((_, members)) => members.push(at),
            None => out.push((key, vec![at])),
        }
    }
    out
}

/// Pre-fills, as guesses, the declared shared fields of the rows of a machine that are
/// not confirmed (blank, or still holding a guess) from a confirmed row of that machine. A cell an
/// engineer typed is left alone; a column the confirmed rows disagree on is left alone. Returns
/// how many cells were filled.
pub fn fill_from_confirmed(rows: &mut [RawMappingRow], schema: &MappingSchema) -> usize {
    let mut filled = 0;
    for (_, members) in machines(rows, schema) {
        for column in schema.shared_fields() {
            let mut values = members
                .iter()
                .filter(|&&at| status(&rows[at]) == Some(MappingStatus::Confirmed))
                .filter(|&&at| !rows[at].cell(column).is_empty())
                .map(|&at| rows[at].cell(column).to_owned());
            let Some(value) = values.next() else { continue };
            let wanted = |text: &str| schema.normalized(column, text);
            if values.any(|other| wanted(&other) != wanted(&value)) {
                continue;
            }
            for &at in &members {
                let row = &mut rows[at];
                let open = status(row) != Some(MappingStatus::Confirmed);
                let own = row.cell(column);
                if open && (own.is_empty() || row.is_guess(column)) && wanted(own) != wanted(&value)
                {
                    row.set_cell(column, value.clone());
                    row.record_guess(column);
                    filled += 1;
                }
            }
        }
    }
    filled
}

/// Equipment class inferred from a machine's observed sensor set.
#[derive(Debug, Clone, PartialEq)]
pub struct InferredClass {
    /// Device identifier.
    pub device: String,
    /// Normalised equipment identifier.
    pub equipment: String,
    /// Inferred equipment class.
    pub equipment_class: String,
    /// Tversky similarity score in `[0, 1]`.
    pub score: f64,
}

/// Infers `equipment_class` via Tversky sensor-set matching for unconfirmed machines whose rows
/// lack an explicit class. Requires `score >= min_score` and either at least two distinct measures
/// or one expected measure paired with a recognized ontology part.
pub fn infer_equipment_classes(
    rows: &mut [RawMappingRow],
    ontology: &Ontology,
    weights: &EvidenceWeights,
    min_score: f64,
) -> Vec<InferredClass> {
    let mut equipment_groups: Vec<((String, String), Vec<usize>)> = Vec::new();
    for (at, row) in rows.iter().enumerate() {
        if status(row) == Some(MappingStatus::Ignore) {
            continue;
        }
        let owner = suggest_segment(row.equipment.trim())
            .unwrap_or_else(|| row.equipment.trim().to_lowercase());
        if owner.is_empty() {
            continue;
        }
        let k = (row.device.clone(), owner);
        match equipment_groups.iter_mut().find(|(key, _)| *key == k) {
            Some((_, members)) => members.push(at),
            None => equipment_groups.push((k, vec![at])),
        }
    }
    let comparable_classes = ontology
        .classes()
        .iter()
        .filter(|term| {
            ontology
                .properties()
                .iter()
                .any(|prop| weights.theta(&term.name, &prop.name) >= 0.70)
        })
        .count();
    if comparable_classes < 2 {
        return Vec::new();
    }
    let mut inferred = Vec::new();
    for ((device, equipment), members) in equipment_groups {
        let any_class = members
            .iter()
            .any(|&at| !rows[at].equipment_class.trim().is_empty());
        let any_confirmed = members
            .iter()
            .any(|&at| status(&rows[at]) == Some(MappingStatus::Confirmed));
        if any_class || any_confirmed {
            continue;
        }
        let measures: BTreeSet<String> = members
            .iter()
            .map(|&at| rows[at].signal_property.trim().to_lowercase())
            .filter(|m| !m.is_empty())
            .collect();
        let words: Vec<String> = members
            .iter()
            .flat_map(|&at| {
                rows[at]
                    .signal
                    .split(['-', '_', ' ', '.'])
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            })
            .collect();
        let parts = part_classes_in(ontology, &words);
        let Some(best) = weights
            .rank_classes(ontology, &measures, &parts)
            .into_iter()
            .next()
        else {
            continue;
        };
        let enough =
            measures.len() >= 2 || (!best.matched_measures.is_empty() && !parts.is_empty());
        if !enough || best.tversky_score < min_score {
            continue;
        }
        for &at in &members {
            let row = &mut rows[at];
            row.equipment_class.clone_from(&best.equipment_class);
            row.record_guess(col::EQUIPMENT_CLASS);
        }
        inferred.push(InferredClass {
            device,
            equipment,
            equipment_class: best.equipment_class,
            score: best.tversky_score,
        });
    }
    inferred
}

/// Rows of one machine that give different values for one column.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Disagreement {
    /// The device the machine is on.
    pub device: String,
    /// The equipment name as its first row writes it.
    pub equipment: String,
    /// The column's word in the workbook (the declared header).
    pub column: String,
    /// Each row with the value it gives, in row order.
    pub rows: Vec<(usize, String)>,
}

impl fmt::Display for Disagreement {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} on {} has different {} in its rows: ",
            self.equipment, self.device, self.column
        )?;
        for (n, (row, value)) in self.rows.iter().enumerate() {
            if n > 0 {
                f.write_str(", ")?;
            }
            write!(f, "row {row} \"{value}\"")?;
        }
        Ok(())
    }
}

/// The machines whose rows disagree on declared shared fields, Not sure rows included
/// (a blank cell is not a disagreement), one entry per machine and column.
pub fn disagreements(rows: &[RawMappingRow], schema: &MappingSchema) -> Vec<Disagreement> {
    let mut out = Vec::new();
    for ((device, _), members) in machines(rows, schema) {
        for column in schema.shared_fields() {
            let word = schema.label(column);
            let given: Vec<&RawMappingRow> = members
                .iter()
                .map(|&at| &rows[at])
                .filter(|r| !r.cell(column).is_empty())
                .collect();
            let first = given.first().map(|r| compared(r, column, schema));
            if given
                .iter()
                .all(|r| Some(compared(r, column, schema)) == first)
            {
                continue;
            }
            out.push(Disagreement {
                device: device.clone(),
                equipment: schema.owner_field().map_or(String::new(), |field| {
                    rows[members[0]].cell(field).to_owned()
                }),
                column: word.to_owned(),
                rows: given
                    .iter()
                    .map(|r| (r.row, r.cell(column).to_owned()))
                    .collect(),
            });
        }
    }
    out
}

/// The columns of the machine of `row` (by shared-column label) that disagree in `rows`; empty when it
/// is consistent. For the Equipment summary's conflict marker.
pub fn disagreeing_columns(rows: &[&RawMappingRow], schema: &MappingSchema) -> Vec<String> {
    schema
        .shared_fields()
        .iter()
        .filter(|column| {
            let mut seen = rows
                .iter()
                .filter(|r| !r.cell(column).is_empty())
                .map(|r| compared(r, column, schema));
            seen.next()
                .is_some_and(|first| seen.any(|other| other != first))
        })
        .map(|column| schema.label(column).to_owned())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(n: usize, status: &str, area: &str, unit: &str, class: &str) -> RawMappingRow {
        RawMappingRow {
            row: n,
            device: "plc".into(),
            equipment: "TK-201".into(),
            status: status.into(),
            equipment_class: class.into(),
            ..RawMappingRow::default()
        }
        .with_cells([("area", area.into()), ("unit", unit.into())])
    }

    #[test]
    fn open_rows_get_the_confirmed_place_as_guesses() {
        let mut rows = vec![
            row(2, "confirmed", "Salts Area", "U200", "tank"),
            row(3, "suggested", "", "", ""),
            row(4, "suggested", "Own Area", "", "tank"),
        ];
        assert_eq!(
            fill_from_confirmed(&mut rows, &crate::test_schema::schema()),
            4
        );
        assert_eq!(rows[1].cell("area"), "Salts Area");
        assert!(rows[1].is_guess("area") && rows[1].is_guess("unit"));
        assert_eq!(rows[2].cell("area"), "Own Area", "a typed answer stays");
        assert_eq!(rows[2].cell("unit"), "U200");
        assert_eq!(
            fill_from_confirmed(&mut rows, &crate::test_schema::schema()),
            0,
            "nothing more to fill"
        );
    }

    #[test]
    fn confirmed_rows_that_disagree_fill_nothing() {
        let mut rows = vec![
            row(2, "confirmed", "A", "", ""),
            row(3, "confirmed", "B", "", ""),
            row(4, "suggested", "", "", ""),
        ];
        assert_eq!(
            fill_from_confirmed(&mut rows, &crate::test_schema::schema()),
            0
        );
    }

    #[test]
    fn rows_that_differ_are_named_and_blanks_are_not_a_difference() {
        let rows = vec![
            row(2, "confirmed", "Salts Area", "U200", "tank"),
            row(3, "suggested", "Mixing", "U200", ""),
            row(4, "ignore", "Other", "", ""),
        ];
        let found = disagreements(&rows, &crate::test_schema::schema());
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(
            found[0].to_string(),
            "TK-201 on plc has different Area in its rows: row 2 \"Salts Area\", row 3 \"Mixing\""
        );
    }

    #[test]
    fn spellings_of_one_value_agree() {
        let rows = vec![
            row(2, "confirmed", "Salts Area", "", "Tank"),
            row(3, "suggested", "salts-area", "", "tank"),
        ];
        assert!(disagreements(&rows, &crate::test_schema::schema()).is_empty());
    }

    fn ruled_ontology() -> Ontology {
        use crate::mapping_ontology::fixture::ontology;
        let base = ontology();
        let classes = base
            .classes()
            .iter()
            .cloned()
            .map(|mut t| {
                match t.name.as_str() {
                    "reactor" => {
                        t.must_have = vec!["temperature".into()];
                        t.parts = vec!["agitator".into()];
                    }
                    "agitator" => t.must_have = vec!["speed".into()],
                    "pump" => {
                        t.must_have = vec!["speed".into()];
                        t.can_have = vec!["pressure".into(), "flow".into()];
                    }
                    "tank" => t.cannot_have = vec!["speed".into()],
                    _ => {}
                }
                t
            })
            .collect();
        Ontology::new(classes, base.properties().to_vec(), base.units().to_vec())
    }

    #[test]
    fn infers_x201_reactor_and_m305_pump() {
        use crate::mapping_evidence::{DEFAULT_SHRINKAGE_GAMMA, DEFAULT_TVERSKY_MIN_SCORE};
        use crate::mapping_prefill::{Known, Prefill, TagGuess};
        let ontology = ruled_ontology();
        let weights = EvidenceWeights::from_ontology(&ontology, DEFAULT_SHRINKAGE_GAMMA);
        let known = Known::default();
        let schema = crate::test_schema::schema();
        let prefill = Prefill::new(&ontology, &[], &known, &schema).with_weights(&weights);
        let tags = [
            ("U200.X201_LT", "%"),
            ("U200.X201_TT_JKT", "degC"),
            ("U200.X201_SI_AGIT", "rpm"),
            ("U200.M305_PT", "bar"),
            ("U200.M305_SI", "rpm"),
            ("SYS_PLC_CPU_LOAD", "%"),
        ];
        let mut rows: Vec<RawMappingRow> = tags
            .iter()
            .enumerate()
            .map(|(n, (tag, uom))| {
                let g = prefill.guess(
                    &[*tag],
                    &format!("nsu=x;s={tag}"),
                    Some(uom),
                    TagGuess::default(),
                );
                RawMappingRow {
                    row: n + 2,
                    device: "plc".into(),
                    status: "suggested".into(),
                    equipment: g.cell("equipment").into(),
                    equipment_class: g.cell("equipment_class").into(),
                    signal: g.cell("signal").into(),
                    signal_property: g.cell("signal_property").into(),
                    ..RawMappingRow::default()
                }
                .with_cells([("unit", g.cell("unit").into())])
            })
            .collect();
        let measures: Vec<&str> = rows.iter().map(|r| r.signal_property.as_str()).collect();
        assert_eq!(
            measures,
            ["level", "temperature", "speed", "pressure", "speed", ""]
        );
        assert!(
            rows[..3]
                .iter()
                .all(|r| r.equipment == "X-201" && r.cell("unit") == "U200"),
            "{rows:?}"
        );
        assert!(
            rows[3..5].iter().all(|r| r.equipment == "M-305"),
            "{rows:?}"
        );
        assert!(rows[5].equipment.is_empty());

        let inferred =
            infer_equipment_classes(&mut rows, &ontology, &weights, DEFAULT_TVERSKY_MIN_SCORE);
        assert_eq!(inferred.len(), 2, "{inferred:?}");
        for r in &rows[..3] {
            assert_eq!(r.equipment_class, "reactor");
            assert!(r.is_guess(col::EQUIPMENT_CLASS));
        }
        assert!(rows[3..5].iter().all(|r| r.equipment_class == "pump"));
        assert!(rows[5].equipment_class.is_empty());
        assert!(
            infer_equipment_classes(&mut rows, &ontology, &weights, 0.65).is_empty(),
            "idempotent"
        );
    }

    #[test]
    fn single_generic_state_tag_does_not_guess_class() {
        let ontology = ruled_ontology();
        let weights = EvidenceWeights::from_ontology(&ontology, 0.5);
        let mut lone = vec![RawMappingRow {
            device: "plc".into(),
            equipment: "X-101".into(),
            status: "suggested".into(),
            signal: "speed".into(),
            signal_property: "speed".into(),
            ..RawMappingRow::default()
        }];
        assert!(infer_equipment_classes(&mut lone, &ontology, &weights, 0.65).is_empty());
        let mut confirmed = lone.clone();
        confirmed.push(RawMappingRow {
            signal_property: "pressure".into(),
            ..lone[0].clone()
        });
        confirmed[0].status = "confirmed".into();
        assert!(infer_equipment_classes(&mut confirmed, &ontology, &weights, 0.65).is_empty());
    }
}
