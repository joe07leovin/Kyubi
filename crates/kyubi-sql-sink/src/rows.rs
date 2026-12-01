//! The tables a SQL output keeps the CLR writer's typed rows in (`rows.toml`): one per table the
//! output's format names, each column of the target's own type for the format's column type, the
//! audit set before the cells. The statements are the SQL profile's own (`{readings}`,
//! `{definitions}`, `{columns}`, `{keys}`, `{values}`); this module only binds them for a row.
use crate::{Error, profile::SqlPlan, values::Param};
use kyubi_clr::output::{Cell, ColumnType, Compiled, Part, Role, Shape, TypedRow};
use std::collections::{BTreeMap, BTreeSet};

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Data {
    table: String,
    /// The SQL profile's type a text cell of a table's own key is declared with (bounded, so a
    /// database can key it).
    key_text: String,
    audit: Vec<AuditColumn>,
}

#[derive(Clone, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct AuditColumn {
    /// The audit set's name for the value (`kyubi_clr::output::Audit::headers`).
    header: String,
    column: String,
    /// A type of the SQL profile's `[types]`.
    sql_type: String,
    #[serde(default)]
    key: bool,
}

/// One table rows of one profile table are written to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RowTable {
    /// The profile's table (`readings`, `gaps`, `context_sets`, `labels`).
    pub table: String,
    /// What the target calls it.
    pub name: String,
    /// Which shape its rows are.
    pub shape: Shape,
    /// The profile's cells in order, each with the target's type and the record part it holds.
    cells: Vec<(String, ColumnType, String, Part)>,
    /// The table's own key (the profile's `key` fields), in profile order; empty: keyed by the
    /// record's log and position, as every other table.
    key: Vec<String>,
    /// The profile's time column: what a time-partitioned target partitions by.
    time: Option<String>,
    /// The profile's observed-time column: what a row partitions by when its time cell holds no
    /// value (a reading the device gave no time).
    observed: Option<String>,
    /// The cell holding the point's id: what a reading refers to the point register by.
    pub point: Option<String>,
}

/// Every table one output's format writes, under one output's table setting.
#[derive(Clone)]
pub struct RowTables {
    tables: Vec<RowTable>,
    audit: Vec<AuditColumn>,
    types: BTreeMap<String, String>,
}

impl RowTables {
    /// The tables `profile` writes for `target` (its `[native.<target>]`), named under `base`.
    ///
    /// # Errors
    /// The profile writes no rows or names no type for this target, a name is not a plain
    /// identifier or too long for this database, an audit column takes a cell's name, or the SQL
    /// profile names no type an audit column needs.
    pub fn new(
        profile: &Compiled,
        target: &str,
        plan: &SqlPlan,
        base: &str,
    ) -> Result<Self, Error> {
        Self::from_data(include_str!("../rows.toml"), profile, target, plan, base)
    }

    fn from_data(
        data: &str,
        profile: &Compiled,
        target: &str,
        plan: &SqlPlan,
        base: &str,
    ) -> Result<Self, Error> {
        let data: Data = toml::from_str(data).map_err(|e| invalid(e.to_string()))?;
        let written = profile.profile();
        let tables = written
            .tables
            .as_ref()
            .ok_or_else(|| invalid(format!("format {} names no tables", profile.cite())))?;
        let shapes = [
            (Shape::Reading, Some(&tables.readings), &written.fields),
            (
                Shape::Context,
                tables.context.as_ref(),
                &written.context_fields,
            ),
            (Shape::Gap, tables.gaps.as_ref(), &written.gap_fields),
            (Shape::Label, tables.labels.as_ref(), &written.label_fields),
        ];
        let identifier = |name: &str| -> Result<(), Error> {
            crate::table(name).map_err(|_| invalid(format!("{name} is not a plain name")))?;
            if plan.identifier_bytes.is_some_and(|n| name.len() > n.get()) {
                return Err(invalid(format!(
                    "{name} is longer than this database takes"
                )));
            }
            Ok(())
        };
        let audit: BTreeSet<&str> = data.audit.iter().map(|a| a.column.as_str()).collect();
        if audit.len() != data.audit.len() || !data.audit.iter().any(|a| a.key) {
            return Err(invalid("the audit columns name a key, each column once"));
        }
        for a in &data.audit {
            identifier(&a.column)?;
            if !plan.types.contains_key(&a.sql_type) {
                return Err(invalid(format!(
                    "this database profile has no {} type for {}",
                    a.sql_type, a.column
                )));
            }
        }
        let key_text = plan.types.get(&data.key_text).ok_or_else(|| {
            invalid(format!(
                "this database profile has no {} type for a key's text",
                data.key_text
            ))
        })?;
        let mut out = Vec::new();
        for (shape, table, fields) in shapes {
            let Some(table) = table else { continue };
            if fields.is_empty() {
                continue;
            }
            let name = named(&data.table, base, table, written.version)?;
            identifier(&name)?;
            let mut cells = Vec::new();
            let mut time = None;
            let mut observed = None;
            let mut point = None;
            let mut key = Vec::new();
            for field in fields {
                identifier(&field.name)?;
                if audit.contains(field.name.as_str()) {
                    return Err(invalid(format!(
                        "{} is both an audit column and a cell of {}",
                        field.name,
                        profile.cite()
                    )));
                }
                let column = field.column_type.ok_or_else(|| {
                    invalid(format!(
                        "{} declares no type for {}",
                        profile.cite(),
                        field.name
                    ))
                })?;
                let native = profile.native(target, column).ok_or_else(|| {
                    invalid(format!(
                        "format {} names no {target} type for {}",
                        profile.cite(),
                        field.name
                    ))
                })?;
                if field.role == Some(Role::Time) {
                    time = Some(field.name.clone());
                }
                if field.part == Part::ObservedTime {
                    observed = Some(field.name.clone());
                }
                if field.part == Part::PointId && field.path.is_none() {
                    point = Some(field.name.clone());
                }
                // A text cell of the table's own key takes the SQL profile's bounded key text.
                let native = if field.key {
                    key.push(field.name.clone());
                    match column {
                        ColumnType::Text => key_text.clone(),
                        _ => native.to_owned(),
                    }
                } else {
                    native.to_owned()
                };
                cells.push((field.name.clone(), column, native, field.part));
            }
            out.push(RowTable {
                table: table.clone(),
                name,
                shape,
                cells,
                key,
                time,
                observed,
                point,
            });
        }
        Ok(Self {
            tables: out,
            audit: data.audit,
            types: plan.types.clone(),
        })
    }

    /// The table the format writes measure labels to, when it has one.
    pub fn labels(&self) -> Option<&RowTable> {
        self.tables.iter().find(|t| t.shape == Shape::Label)
    }

    pub fn tables(&self) -> &[RowTable] {
        &self.tables
    }

    /// The table `row` is written to.
    ///
    /// # Errors
    /// The row names a table this format does not write (never guessed).
    pub fn of(&self, row: &TypedRow) -> Result<&RowTable, Error> {
        self.tables
            .iter()
            .find(|t| t.table == row.table())
            .ok_or_else(|| invalid(format!("no table {} is written", row.table())))
    }

    /// The key column holding the record's log (its genesis), as the point register keys it.
    pub fn log_column(&self) -> Option<&str> {
        self.audit
            .iter()
            .find(|a| a.header == "kyubi-log-genesis")
            .map(|a| a.column.as_str())
    }

    /// The table the format writes readings to.
    ///
    /// # Errors
    /// The format writes no readings.
    pub fn readings(&self) -> Result<&RowTable, Error> {
        self.tables
            .first()
            .ok_or_else(|| invalid("the format writes no readings table"))
    }

    /// The identifiers a statement of the SQL profile takes for `table`: `{readings}` its name,
    /// `{columns}`, `{definitions}`, `{keys}` (its own key, else the record's log and position),
    /// `{identity_log}` and `{identity_position}`; for a table with its own key, the same as a
    /// keyed table's statement takes them (`{current_table}`, `{current_definitions}`,
    /// `{current_keys}`, `{current_references}`).
    ///
    /// # Errors
    /// An audit column's type is not in the SQL profile.
    pub fn bindings(&self, table: &RowTable) -> Result<BTreeMap<String, String>, Error> {
        let mut columns = Vec::new();
        let mut definitions = Vec::new();
        for a in &self.audit {
            columns.push(a.column.clone());
            definitions.push(format!("{} {}", a.column, self.sql_type(&a.sql_type)?));
        }
        for (name, _, native, _) in &table.cells {
            columns.push(name.clone());
            definitions.push(format!("{name} {native}"));
        }
        let keys: Vec<&str> = if table.key.is_empty() {
            self.audit
                .iter()
                .filter(|a| a.key)
                .map(|a| a.column.as_str())
                .collect()
        } else {
            table.key.iter().map(String::as_str).collect()
        };
        let mut out = BTreeMap::from([
            ("readings".into(), table.name.clone()),
            ("columns".into(), columns.join(",")),
            ("definitions".into(), definitions.join(", ")),
            ("keys".into(), keys.join(",")),
        ]);
        if table.keyed() {
            out.insert("current_table".into(), table.name.clone());
            out.insert("current_definitions".into(), definitions.join(", "));
            out.insert("current_keys".into(), keys.join(","));
            out.insert("current_references".into(), String::new());
        }
        for (role, header) in [
            ("identity_log", "kyubi-log-genesis"),
            ("identity_position", "kyubi-position"),
        ] {
            if let Some(a) = self.audit.iter().find(|a| a.header == header) {
                out.insert(role.into(), a.column.clone());
            }
        }
        Ok(out)
    }

    fn sql_type(&self, key: &str) -> Result<&str, Error> {
        self.types
            .get(key)
            .map(String::as_str)
            .ok_or_else(|| invalid(format!("this database profile has no {key} type")))
    }

    /// `row`'s values in the order of [`Self::bindings`]' columns: the audit set, then each cell
    /// as the type it was written as.
    ///
    /// # Errors
    /// The row is not of its table's shape (a cell missing or of another type), or the audit set
    /// lacks a value an audit column takes.
    pub fn values(&self, row: &TypedRow) -> Result<Vec<Param>, Error> {
        let table = self.of(row)?;
        let headers = row.audit().headers();
        let mut out = Vec::with_capacity(self.audit.len() + table.cells.len());
        for a in &self.audit {
            let (_, value) = headers
                .iter()
                .find(|(h, _)| *h == a.header)
                .ok_or_else(|| invalid(format!("the audit set has no {}", a.header)))?;
            out.push(Param::Text(value.clone()));
        }
        let cells = row.cells();
        if cells.len() != table.cells.len() {
            return Err(invalid(format!("a {} row has other cells", table.table)));
        }
        for (cell, (name, column, _, _)) in cells.iter().zip(&table.cells) {
            if cell.name() != name || cell.column_type() != *column {
                return Err(invalid(format!("{} is not the cell {name}", cell.name())));
            }
            out.push(param(cell.cell()));
        }
        Ok(out)
    }

    /// The row's time: what a time-partitioned target partitions it by. Its table's time cell
    /// (whole milliseconds); when that holds no value, its observed-time cell (a reading the
    /// device gave no time of its own is partitioned by when it was received). None when neither
    /// holds a time (or the table has none): never a made-up time.
    pub fn time_ms(&self, row: &TypedRow) -> Option<i64> {
        let table = self.of(row).ok()?;
        let held = |name: &Option<String>| {
            let name = name.as_deref()?;
            row.cells()
                .iter()
                .find(|c| c.name() == name)
                .and_then(|c| match c.cell() {
                    Cell::TimeMs(ms) => Some(*ms),
                    _ => None,
                })
        };
        held(&table.time).or_else(|| held(&table.observed))
    }

    /// The cell of `row` that holds `part` of the record (the format's own mapping of the
    /// record to its columns): what a reviewed key lookup reads, never the record itself.
    pub fn part<'a>(&self, row: &'a TypedRow, part: Part) -> Option<&'a Cell> {
        let table = self.of(row).ok()?;
        let (name, ..) = table.cells.iter().find(|(_, _, _, p)| *p == part)?;
        row.cells()
            .iter()
            .find(|c| c.name() == name)
            .map(kyubi_clr::output::RowCell::cell)
    }

    /// The reading's channel (the text of its point id cell): what it refers to the point
    /// register by. None for a row that is not a reading, or has no channel.
    pub fn channel(&self, row: &TypedRow) -> Option<String> {
        let table = self.of(row).ok()?;
        if table.shape != Shape::Reading {
            return None;
        }
        let point = table.point.as_deref()?;
        row.cells()
            .iter()
            .find(|c| c.name() == point)
            .and_then(|c| match c.cell() {
                Cell::Text(text) => Some(text.clone()),
                _ => None,
            })
    }

    /// Each cell's name with the target's type, for describing the tables: the audit columns
    /// first.
    ///
    /// # Errors
    /// An audit column's type is not in the SQL profile.
    pub fn columns(&self, table: &RowTable) -> Result<Vec<(String, String)>, Error> {
        let mut out = Vec::new();
        for a in &self.audit {
            out.push((a.column.clone(), self.sql_type(&a.sql_type)?.to_owned()));
        }
        out.extend(
            table
                .cells
                .iter()
                .map(|(name, _, native, _)| (name.clone(), native.clone())),
        );
        Ok(out)
    }
}

impl RowTable {
    /// Whether the table has its own key (a labels table): its rows are written by the SQL
    /// profile's keyed statements, and a row whose key is taken fails its batch, never skipped.
    pub fn keyed(&self) -> bool {
        !self.key.is_empty()
    }

    /// The column holding `part`, when the table writes it.
    pub fn column(&self, part: Part) -> Option<&str> {
        self.cells
            .iter()
            .find(|(_, _, _, p)| *p == part)
            .map(|(name, ..)| name.as_str())
    }
}

/// One cell as the value bound for its column: every integer exact, no float narrowed.
pub(crate) fn param(cell: &Cell) -> Param {
    match cell {
        Cell::Null(_) => Param::Null,
        Cell::Bool(b) => Param::Bool(*b),
        Cell::I8(x) => Param::Integer(i64::from(*x)),
        Cell::I16(x) => Param::Integer(i64::from(*x)),
        Cell::I32(x) => Param::Integer(i64::from(*x)),
        Cell::I64(x) | Cell::TimeMs(x) => Param::Integer(*x),
        Cell::U8(x) => Param::Integer(i64::from(*x)),
        Cell::U16(x) => Param::Integer(i64::from(*x)),
        Cell::U32(x) => Param::Integer(i64::from(*x)),
        Cell::U64(x) => Param::Unsigned(*x),
        Cell::F32(x) => Param::Float(f64::from(*x)),
        Cell::F64(x) => Param::Float(*x),
        Cell::Text(s) => Param::Text(s.clone()),
        Cell::Bytes(b) => Param::Bytes(b.clone()),
    }
}

/// The table `profile` writes readings to under the output's table setting `base`, as
/// [`RowTables`] names it: for a reader that only needs the name (a generated query).
///
/// # Errors
/// The profile names no tables, or the name is not a plain identifier.
pub fn readings_table(profile: &Compiled, base: &str) -> Result<String, Error> {
    let data: Data =
        toml::from_str(include_str!("../rows.toml")).map_err(|e| invalid(e.to_string()))?;
    let written = profile.profile();
    let readings = &written
        .tables
        .as_ref()
        .ok_or_else(|| invalid(format!("format {} names no tables", profile.cite())))?
        .readings;
    named(&data.table, base, readings, written.version)
}

/// `pattern` (`rows.toml`'s `table`) for the profile table `rows` of a format at `version`,
/// under the output's table setting `base`: a plain identifier, or refused.
fn named(pattern: &str, base: &str, rows: &str, version: u64) -> Result<String, Error> {
    let name = pattern
        .replace("{table}", crate::table(base)?)
        .replace("{rows}", rows)
        .replace("{version}", &version.to_string());
    crate::table(&name).map_err(|_| invalid(format!("{name} is not a plain name")))?;
    Ok(name)
}

fn invalid(message: impl Into<String>) -> Error {
    Error::Detail(format!("Rows: {}", message.into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan() -> Result<SqlPlan, String> {
        toml::from_str(include_str!("../../../connectors/native-postgres/sql.toml"))
            .map_err(|e| e.to_string())
    }

    fn profile() -> Result<Compiled, String> {
        kyubi_clr::writer::Writer::shipped("readable-row@6").map(|w| w.profile().clone())
    }

    #[test]
    fn every_table_of_the_format_is_named_under_the_setting_with_its_version() -> Result<(), String>
    {
        let tables = RowTables::new(&profile()?, "postgresql", &plan()?, "kyubi_evidence")
            .map_err(|e| e.to_string())?;
        let names: Vec<&str> = tables.tables().iter().map(|t| t.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "kyubi_evidence_readings_v6",
                "kyubi_evidence_context_sets_v6",
                "kyubi_evidence_gaps_v6",
                "kyubi_evidence_labels_v6"
            ]
        );
        let readings = tables.readings().map_err(|e| e.to_string())?;
        let bindings = tables.bindings(readings).map_err(|e| e.to_string())?;
        assert_eq!(bindings["keys"], "log_id,position");
        assert!(bindings["definitions"].starts_with("log_id VARCHAR(128) NOT NULL, position"));
        assert!(bindings["definitions"].contains("value_u64 numeric(20,0)"));
        assert!(bindings["definitions"].contains("quality smallint"));
        assert!(bindings["definitions"].contains("value_bytes bytea"));
        assert_eq!(readings.time.as_deref(), Some("source_time_ms"));
        assert_eq!(readings.point.as_deref(), Some("point_id"));
        assert!(bindings["definitions"].contains("measure_concept numeric(20,0)"));
        assert!(!readings.keyed());
        // The labels table is keyed by the measure, its language and the label's number, its
        // language a bounded text a database can key.
        let labels = tables.labels().ok_or("a labels table")?;
        assert!(labels.keyed());
        let bindings = tables.bindings(labels).map_err(|e| e.to_string())?;
        assert_eq!(bindings["keys"], "concept,language,sequence");
        assert_eq!(bindings["current_keys"], "concept,language,sequence");
        assert!(bindings["definitions"].contains("language VARCHAR(256)"));
        assert!(bindings["definitions"].contains("label text"));
        assert_eq!(labels.column(Part::LabelSequence), Some("sequence"));
        Ok(())
    }

    #[test]
    fn a_name_the_database_cannot_take_or_an_audit_cell_clash_is_refused() -> Result<(), String> {
        let profile = profile()?;
        let mut short = plan()?;
        short.identifier_bytes = std::num::NonZeroUsize::new(20);
        let long = RowTables::new(&profile, "postgresql", &short, "kyubi_evidence");
        assert!(long.is_err_and(|e| e.to_string().contains("longer than")));
        let hostile = RowTables::new(&profile, "postgresql", &plan()?, "x; DROP TABLE y");
        assert!(hostile.is_err());
        let clash = include_str!("../rows.toml").replace("\"kyubi_hash\"", "\"point\"");
        let clash = RowTables::from_data(&clash, &profile, "postgresql", &plan()?, "t");
        assert!(clash.is_err_and(|e| e.to_string().contains("both an audit column")));
        let target = RowTables::new(&profile, "influxdb", &plan()?, "t");
        assert!(target.is_err_and(|e| e.to_string().contains("names no influxdb type")));
        Ok(())
    }

    #[test]
    fn every_cell_is_bound_exactly_as_its_type() {
        assert_eq!(param(&Cell::U64(u64::MAX)), Param::Unsigned(u64::MAX));
        assert_eq!(param(&Cell::I64(i64::MIN)), Param::Integer(i64::MIN));
        assert_eq!(param(&Cell::U8(255)), Param::Integer(255));
        assert_eq!(param(&Cell::TimeMs(-1)), Param::Integer(-1));
        assert_eq!(
            param(&Cell::Bytes(vec![0, 255])),
            Param::Bytes(vec![0, 255])
        );
        assert_eq!(param(&Cell::Null(ColumnType::F64)), Param::Null);
        assert!(matches!(param(&Cell::F64(f64::NAN)), Param::Float(x) if x.is_nan()));
        assert_eq!(param(&Cell::F32(1.5)), Param::Float(1.5));
    }
}
