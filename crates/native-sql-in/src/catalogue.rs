//! What a database holds, read from its own catalogue, and the reads Kyubi builds from it when
//! nobody wrote any: each table's key, change column, time and values, by the rules below.
use crate::profile::{Dialect, Limits, Read};
use std::collections::BTreeMap;

/// What a column holds, from its declared type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Holds {
    /// A number.
    Number,
    /// A date or time.
    Time,
    /// true / false.
    Bool,
    /// Text or anything else.
    Text,
}

/// One table as its catalogue describes it.
#[derive(Debug, Clone, Default)]
pub struct Table {
    /// Name.
    pub name: String,
    /// Estimated rows, when the database keeps an estimate.
    pub rows: Option<i64>,
    /// Columns in order.
    pub columns: Vec<(String, Holds)>,
    /// First primary-key column.
    pub primary: Option<String>,
    /// Foreign keys: column, referenced table, referenced column.
    pub references: Vec<(String, String, String)>,
}

impl Table {
    fn holds(&self, column: &str) -> Option<Holds> {
        self.columns
            .iter()
            .find(|(c, _)| c == column)
            .map(|(_, h)| *h)
    }
}

/// Classify a declared type name with the dialect's lists.
pub fn holds(dialect: &Dialect, type_name: &str) -> Holds {
    let t = type_name.to_ascii_lowercase();
    let is = |list: &[String]| list.iter().any(|n| n.eq_ignore_ascii_case(&t));
    if is(&dialect.bool_types) {
        Holds::Bool
    } else if is(&dialect.number_types) {
        Holds::Number
    } else if is(&dialect.time_types) {
        Holds::Time
    } else {
        Holds::Text
    }
}

/// The time column preferred as a change column: the first in `change_columns`, else the first.
fn preferred_time(table: &Table, limits: &Limits) -> Option<String> {
    let times: Vec<&String> = table
        .columns
        .iter()
        .filter(|(_, h)| *h == Holds::Time)
        .map(|(c, _)| c)
        .collect();
    limits
        .change_columns
        .iter()
        .find_map(|p| {
            times
                .iter()
                .find(|c| c.eq_ignore_ascii_case(p))
                .map(|c| (*c).clone())
        })
        .or_else(|| times.first().map(|c| (*c).clone()))
}

/// The read Kyubi builds for a table, or why there is none.
///
/// - A table with a time column is a log: each row is about the thing its first foreign key
///   points to (else its first text column, else its primary key). Only new rows are read:
///   after a whole-number primary key when it has one, else after the preferred time column.
/// - A table without one holds current values: each row is a thing (its primary key, else its
///   first text column); every poll reads it whole and sends only what changed.
/// - Values are every other column that is not a key, a reference or the change column.
///
/// # Errors
/// The table has no column that can name its rows, or nothing left to read.
pub fn derive(table: &Table, limits: &Limits) -> Result<Read, String> {
    let segment = |t: &str| {
        !t.is_empty()
            && t.len() <= 64
            && t.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    };
    if !segment(&table.name) {
        return Err(format!(
            "{}: the name is not a plain table name",
            table.name
        ));
    }
    let time = preferred_time(table, limits);
    let first_text = table
        .columns
        .iter()
        .find(|(_, h)| *h == Holds::Text)
        .map(|(c, _)| c.clone());
    let log = time.is_some();
    let key = if log {
        table
            .references
            .first()
            .map(|r| r.0.clone())
            .or(first_text)
            .or(table.primary.clone())
    } else {
        table.primary.clone().or(first_text)
    }
    .ok_or_else(|| format!("{}: no column names its rows", table.name))?;
    let watermark = if log {
        match &table.primary {
            Some(p) if table.holds(p) == Some(Holds::Number) && p != &key => Some(p.clone()),
            _ => time.clone(),
        }
    } else {
        None
    };
    let structural: Vec<&String> = [
        Some(&key),
        table.primary.as_ref(),
        watermark.as_ref(),
        time.as_ref(),
    ]
    .into_iter()
    .flatten()
    .chain(table.references.iter().map(|r| &r.0))
    .collect();
    let values: Vec<String> = table
        .columns
        .iter()
        .filter(|(c, _)| !structural.contains(&c))
        .map(|(c, _)| c.clone())
        .collect();
    if values.is_empty() {
        return Err(format!("{}: nothing to read besides its keys", table.name));
    }
    Ok(Read {
        id: table.name.clone(),
        table: Some(table.name.clone()),
        key,
        values,
        time,
        watermark,
        ..Read::default()
    })
}

/// The read for an own SELECT: its first column names the thing; a time column (the preferred
/// one) is the reading's time and its change column; every other column is a value.
///
/// # Errors
/// Fewer than two columns.
pub fn derive_query(
    query: &str,
    names: &[String],
    kinds: &[crate::db::Kind],
    limits: &Limits,
) -> Result<Read, String> {
    let table = Table {
        name: "query".into(),
        rows: None,
        columns: names
            .iter()
            .zip(
                kinds
                    .iter()
                    .chain(std::iter::repeat(&crate::db::Kind::Text)),
            )
            .map(|(n, k)| {
                let holds = match k {
                    crate::db::Kind::Time => Holds::Time,
                    crate::db::Kind::Bool => Holds::Bool,
                    crate::db::Kind::Int | crate::db::Kind::Float | crate::db::Kind::Number => {
                        Holds::Number
                    }
                    crate::db::Kind::Text => Holds::Text,
                };
                (n.clone(), holds)
            })
            .collect(),
        primary: None,
        references: vec![],
    };
    let key = names
        .first()
        .ok_or("The SELECT returns no columns")?
        .clone();
    let time = preferred_time(&table, limits).filter(|t| t != &key);
    let values: Vec<String> = names
        .iter()
        .filter(|n| **n != key && Some(*n) != time.as_ref())
        .cloned()
        .collect();
    if values.is_empty() {
        return Err("The SELECT needs a column naming the thing and at least one value".into());
    }
    Ok(Read {
        id: "query".into(),
        query: Some(query.to_owned()),
        key,
        values,
        watermark: time.clone(),
        time,
        ..Read::default()
    })
}

/// Group the catalogue's rows into tables.
pub fn tables(
    dialect: &Dialect,
    tables: &crate::db::Table,
    columns: &crate::db::Table,
    primary: &crate::db::Table,
    references: &[[String; 4]],
    limit: usize,
) -> Result<Vec<Table>, String> {
    let text =
        |row: &Vec<Option<String>>, i: usize| row.get(i).cloned().flatten().unwrap_or_default();
    let mut by_name: BTreeMap<String, Table> = BTreeMap::new();
    for row in &tables.rows {
        let name = text(row, 0);
        let rows = row
            .get(1)
            .cloned()
            .flatten()
            .and_then(|n| n.parse::<f64>().ok())
            .map(|n| n as i64);
        by_name.insert(
            name.clone(),
            Table {
                name,
                rows: rows.filter(|n| *n >= 0),
                ..Table::default()
            },
        );
    }
    if by_name.len() > limit {
        return Err(format!(
            "The database holds {} tables; the set-up lists at most {limit}",
            by_name.len()
        ));
    }
    for row in &columns.rows {
        if let Some(t) = by_name.get_mut(&text(row, 0)) {
            t.columns
                .push((text(row, 1), holds(dialect, &text(row, 2))));
        }
    }
    for row in &primary.rows {
        if let Some(t) = by_name.get_mut(&text(row, 0)) {
            t.primary = Some(text(row, 1));
        }
    }
    for fk in references {
        if let Some(t) = by_name.get_mut(&fk[0]) {
            t.references
                .push((fk[1].clone(), fk[2].clone(), fk[3].clone()));
        }
    }
    Ok(by_name.into_values().collect())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn limits() -> Limits {
        crate::profile::limits().unwrap()
    }

    fn table(
        name: &str,
        columns: &[(&str, Holds)],
        primary: Option<&str>,
        refs: &[(&str, &str)],
    ) -> Table {
        Table {
            name: name.into(),
            rows: Some(10),
            columns: columns.iter().map(|(c, h)| ((*c).to_owned(), *h)).collect(),
            primary: primary.map(str::to_owned),
            references: refs
                .iter()
                .map(|(c, t)| ((*c).to_owned(), (*t).to_owned(), "id".to_owned()))
                .collect(),
        }
    }

    #[test]
    fn a_log_reads_new_rows_about_the_thing_its_foreign_key_names() {
        use Holds::*;
        let read = derive(
            &table(
                "readings",
                &[
                    ("id", Number),
                    ("machine_id", Number),
                    ("taken_at", Time),
                    ("temperature", Number),
                    ("note", Text),
                ],
                Some("id"),
                &[("machine_id", "machines")],
            ),
            &limits(),
        )
        .unwrap();
        assert_eq!(read.key, "machine_id");
        assert_eq!(read.watermark.as_deref(), Some("id"));
        assert_eq!(read.time.as_deref(), Some("taken_at"));
        assert_eq!(read.values, ["temperature", "note"]);
    }

    #[test]
    fn a_table_without_time_holds_current_values_and_a_bare_one_is_refused() {
        use Holds::*;
        let machines = derive(
            &table(
                "machines",
                &[("id", Number), ("name", Text), ("line_id", Number)],
                Some("id"),
                &[("line_id", "lines")],
            ),
            &limits(),
        )
        .unwrap();
        assert_eq!(machines.key, "id");
        assert_eq!(machines.watermark, None);
        assert_eq!(machines.values, ["name"]);
        // A narrow historian table: no keys at all, a tag name and a timestamp.
        let narrow = derive(
            &table(
                "datalog",
                &[
                    ("_NAME", Text),
                    ("_VALUE", Text),
                    ("_TIMESTAMP", Time),
                    ("_QUALITY", Number),
                ],
                None,
                &[],
            ),
            &limits(),
        )
        .unwrap();
        assert_eq!(narrow.key, "_NAME");
        assert_eq!(narrow.watermark.as_deref(), Some("_TIMESTAMP"));
        assert_eq!(narrow.values, ["_VALUE", "_QUALITY"]);
        assert!(
            derive(
                &table(
                    "links",
                    &[("a_id", Number), ("b_id", Number)],
                    Some("a_id"),
                    &[("b_id", "b")]
                ),
                &limits()
            )
            .is_err()
        );
        assert!(
            derive(
                &table(
                    "odd name",
                    &[("id", Number), ("v", Number)],
                    Some("id"),
                    &[]
                ),
                &limits()
            )
            .is_err()
        );
    }
}
