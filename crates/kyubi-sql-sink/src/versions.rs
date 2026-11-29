//! A readings table Kyubi made, against what its layout writes now (docs/designs/output-tables.md):
//! the table is kept as it is, a column is widened in place, or the readings go to a new version
//! of the table named by its shape. Nothing here drops, rewrites or empties a table.
use crate::{Error, profile::SqlPlan};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

/// How a layout versions its readings table (layout data).
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Versions {
    /// The new version's name over `{name}` (the table's name) and `{shape}` (its shape digest).
    pub table: String,
    /// Digest characters a version's name carries.
    pub shape_chars: std::num::NonZeroUsize,
    /// The stable view readers use whichever version is in use, over `{readings}` (the table's
    /// own name). Absent: no view.
    #[serde(default)]
    pub view: Option<String>,
}

/// One readings column as the target's catalog reports it.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Found {
    /// Its name.
    pub name: String,
    /// Its type, with width or precision.
    #[serde(rename = "type")]
    pub data_type: String,
    /// Whether it takes NULL.
    pub nullable: bool,
}

/// What the table needs before readings go on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    /// It takes what the layout writes (a missing added column is added as before).
    Keep,
    /// These columns are widened in place to these types; nothing else changes.
    Widen(Vec<(String, String)>),
    /// Readings go to a new version; why the old one cannot take them.
    Version(String),
}

/// The SQL type of a column definition without its NOT NULL.
pub(crate) fn bare(definition: &str) -> String {
    let lower = definition.to_lowercase();
    match lower.rfind(" not null") {
        Some(at) if at + " not null".len() == lower.len() => definition[..at].trim().to_owned(),
        _ => definition.trim().to_owned(),
    }
}

/// Compare the table's columns with what the layout writes (`wanted`: name and definition,
/// in table order; `added`: columns the layout marks as added later).
#[must_use]
pub fn decide(
    wanted: &[(String, String)],
    added: &BTreeSet<String>,
    found: &[Found],
    plan: &SqlPlan,
) -> Change {
    if found.is_empty() {
        return Change::Keep;
    }
    let by_name: BTreeMap<&str, &Found> = found.iter().map(|f| (f.name.as_str(), f)).collect();
    let mut widen = Vec::new();
    for (name, definition) in wanted {
        let Some(have) = by_name.get(name.as_str()) else {
            if added.contains(name) {
                continue;
            }
            return Change::Version(format!(
                "column {name} is new and the table cannot gain it without a value for the rows it has"
            ));
        };
        if crate::existing::fits(definition, &have.data_type, plan) {
            continue;
        }
        let (Some((want, need)), Some((got, size))) = (
            crate::existing::split_type(definition, plan),
            crate::existing::split_type(&have.data_type, plan),
        ) else {
            return Change::Version(format!(
                "column {name} is {}, the layout writes {definition}",
                have.data_type
            ));
        };
        let wider_same =
            want == got && need.len() == size.len() && need.iter().zip(&size).all(|(n, s)| n >= s);
        let wider_named = plan
            .readings_widen
            .get(&got)
            .is_some_and(|types| types.contains(&want));
        if (wider_same || wider_named) && !plan.readings_alter_column.is_empty() {
            widen.push((name.clone(), bare(definition)));
        } else {
            return Change::Version(format!(
                "column {name} is {}, the layout writes {}",
                have.data_type,
                bare(definition)
            ));
        }
    }
    let written: BTreeSet<&str> = wanted.iter().map(|(n, _)| n.as_str()).collect();
    for column in found {
        if !written.contains(column.name.as_str())
            && !column.nullable
            && !plan.readings_profile_columns.contains(&column.name)
        {
            return Change::Version(format!(
                "column {} needs a value (NOT NULL) and the layout no longer writes it",
                column.name
            ));
        }
    }
    if widen.is_empty() {
        Change::Keep
    } else {
        Change::Widen(widen)
    }
}

/// The shape digest of what the layout writes (its column definitions in order).
///
/// # Errors
/// The policy asks for more characters than a digest has.
pub fn shape(wanted: &[(String, String)], versions: &Versions) -> Result<String, Error> {
    use sha2::{Digest, Sha256};
    let text: Vec<String> = wanted.iter().map(|(n, d)| format!("{n} {d}")).collect();
    let digest = kyubi_fs::hex::encode(&Sha256::digest(text.join(",").as_bytes()));
    digest
        .get(..versions.shape_chars.get())
        .map(str::to_owned)
        .ok_or_else(|| Error::Detail("Shape digest length exceeds digest".into()))
}

/// The version's name: `versions.table` over the table's name and the shape, refused when the
/// target would not keep the whole name.
///
/// # Errors
/// The template does not render, or the name is longer than the target allows.
pub fn named(
    versions: &Versions,
    name: &str,
    shape: &str,
    plan: &SqlPlan,
) -> Result<String, Error> {
    let out = crate::profile::render(
        &versions.table,
        &BTreeMap::from([
            ("name".into(), name.to_owned()),
            ("shape".into(), shape.to_owned()),
        ]),
    )?;
    within(&out, plan)?;
    Ok(out)
}

/// Refuse a name the target would cut short.
///
/// # Errors
/// The name is longer than the profile's identifier limit.
pub fn within(name: &str, plan: &SqlPlan) -> Result<(), Error> {
    if let Some(limit) = plan.identifier_bytes
        && name.replace("{table}", "").len() > limit.get()
    {
        return Err(Error::Detail(format!(
            "the readings table's new version {name} would be longer than the {} bytes this database allows: choose a shorter output table name",
            limit.get()
        )));
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// A plan with only what these rules read (a package's own data is tested in its crate).
    fn plan(identifier_bytes: usize) -> SqlPlan {
        toml::from_str(&format!(
            r#"
identifier_bytes = {identifier_bytes}
version_query = "SELECT 1"
prepare = []
put = []
true_literal = "1"
false_literal = "0"
replay = "exact"
catalog_aliases = {{ varchar = "character varying", int = "integer" }}
catalog_widening = {{ "character varying" = ["text"], integer = ["bigint"] }}
readings_widen = {{ integer = ["bigint"] }}
readings_alter_column = ["ALTER TABLE {{readings}} ALTER COLUMN {{column}} TYPE {{type}}"]
[values]
mode = "bound"
placeholder = "$"
"#
        ))
        .unwrap()
    }
    fn pg() -> SqlPlan {
        plan(63)
    }
    fn col(name: &str, ty: &str, nullable: bool) -> Found {
        Found {
            name: name.into(),
            data_type: ty.into(),
            nullable,
        }
    }
    fn want(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs
            .iter()
            .map(|(n, d)| ((*n).to_owned(), (*d).to_owned()))
            .collect()
    }

    #[test]
    fn a_table_that_takes_what_is_written_is_kept_and_a_new_one_is_made() {
        let plan = pg();
        let w = want(&[("position", "VARCHAR(20) NOT NULL"), ("t", "BIGINT")]);
        assert_eq!(decide(&w, &BTreeSet::new(), &[], &plan), Change::Keep);
        let found = [
            col("position", "character varying(20)", false),
            col("t", "bigint", true),
        ];
        assert_eq!(decide(&w, &BTreeSet::new(), &found, &plan), Change::Keep);
    }

    #[test]
    fn a_safe_widening_is_done_in_place() {
        let plan = pg();
        let w = want(&[("t", "BIGINT"), ("name", "VARCHAR(256)")]);
        let found = [
            col("t", "integer", true),
            col("name", "character varying(64)", true),
        ];
        assert_eq!(
            decide(&w, &BTreeSet::new(), &found, &plan),
            Change::Widen(vec![
                ("t".into(), "BIGINT".into()),
                ("name".into(), "VARCHAR(256)".into())
            ])
        );
    }

    #[test]
    fn a_real_type_change_or_a_required_column_no_longer_written_makes_a_new_version() {
        let plan = pg();
        let w = want(&[("t", "BIGINT")]);
        let text = [col("t", "text", true)];
        assert!(
            matches!(decide(&w, &BTreeSet::new(), &text, &plan), Change::Version(why) if why.contains("column t is text"))
        );
        let narrower = [col("t", "bigint", true), col("old", "text", false)];
        assert!(
            matches!(decide(&w, &BTreeSet::new(), &narrower, &plan), Change::Version(why) if why.contains("old needs a value"))
        );
        // A column no longer written that takes NULL stays, and gets NULL.
        let nullable = [col("t", "bigint", true), col("old", "text", true)];
        assert_eq!(decide(&w, &BTreeSet::new(), &nullable, &plan), Change::Keep);
    }

    #[test]
    fn columns_the_profile_adds_and_columns_marked_added_are_not_changes() {
        let mut plan = pg();
        plan.readings_profile_columns = vec!["partition_time_ms".into()];
        let w = want(&[("t", "BIGINT"), ("later", "TEXT")]);
        let found = [
            col("t", "bigint", true),
            col("partition_time_ms", "bigint", false),
        ];
        assert_eq!(
            decide(&w, &BTreeSet::from(["later".to_owned()]), &found, &plan),
            Change::Keep
        );
        assert!(
            matches!(decide(&w, &BTreeSet::new(), &found, &plan), Change::Version(why) if why.contains("later is new"))
        );
    }

    #[test]
    fn a_version_name_the_target_would_cut_short_is_refused_plainly() {
        let versions = Versions {
            table: "{name}_{shape}".into(),
            shape_chars: std::num::NonZeroUsize::new(16).unwrap(),
            view: None,
        };
        let w = want(&[("t", "BIGINT")]);
        let shape = shape(&w, &versions).unwrap();
        assert_eq!(shape.len(), 16);
        let sqlserver = plan(128);
        let long = "r".repeat(120);
        let refused = named(&versions, &long, &shape, &sqlserver)
            .unwrap_err()
            .to_string();
        assert!(refused.contains("128 bytes"), "{refused}");
        assert!(named(&versions, "site_readings", &shape, &sqlserver).is_ok());
        // The same columns always give the same name: a site and its cloud copy agree.
        assert_eq!(super::shape(&w, &versions).unwrap(), shape);
    }
}
