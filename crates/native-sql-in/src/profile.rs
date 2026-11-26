//! What to read (a profile) and how this database speaks (a dialect): data, never code.
use crate::statement;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::fmt::Write as _;

/// Why a profile, dialect or limit file is refused; the text says what to change.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
#[error("{0}")]
pub struct Refused(pub String);

fn refused(text: impl Into<String>) -> Refused {
    Refused(text.into())
}

/// The package's limits (`limits.toml`; a site may replace it).
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limits {
    /// Rows one poll reads from one read, at most.
    pub rows_per_poll: usize,
    /// Rows a current-values read may hold.
    pub snapshot_rows: usize,
    /// Bytes of a read-only query.
    pub query_bytes: usize,
    /// Reads in one profile.
    pub reads: usize,
    /// Foreign-key steps followed to place a thing.
    pub relation_depth: usize,
    /// Catalogue rows read for browsing.
    pub foreign_keys: usize,
    /// Columns naming a table's rows when the profile names none.
    pub label_columns: Vec<String>,
    /// Tables the set-up screen lists, at most.
    pub tables: usize,
    /// Time columns preferred as a table's change column, in this order.
    pub change_columns: Vec<String>,
    /// Connections to the server open at once, at most.
    pub pool_size: usize,
    /// Seconds an idle connection is kept.
    pub pool_idle_s: u64,
    /// Seconds a connection is used for at most, then replaced.
    pub pool_lifetime_s: u64,
}

/// A version the database reports, and the query that asks for it.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VersionQuery {
    /// Label declared in versions.toml.
    pub label: String,
    /// One read-only query returning one text cell.
    pub query: String,
}

/// A query whose single cell proves the session is read only.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Expect {
    /// The query.
    pub query: String,
    /// Its one cell when the session is read only.
    pub expect: String,
}

/// The wire family a dialect speaks; the only place code differs per product.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Wire {
    /// PostgreSQL frontend/backend protocol (PostgreSQL, TimescaleDB).
    Postgres,
    /// MySQL client/server protocol (MySQL, MariaDB).
    Mysql,
    /// Tabular Data Stream (SQL Server).
    Tds,
}

/// One database product's SQL, as data.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Dialect {
    /// Dialect id (the set-up choice).
    pub id: String,
    /// Wire family.
    pub driver: Wire,
    /// Statement parser: postgres, mysql or mssql.
    pub parser: String,
    /// Identifier quotes, opening and closing.
    pub quote: [String; 2],
    /// Statements run once per session, before anything is read.
    pub session: Vec<String>,
    /// Proof the session is read only, where the product has such a mode.
    #[serde(default)]
    pub read_only_check: Option<Expect>,
    /// Starts each read's transaction.
    pub begin: String,
    /// Ends it, undoing anything (there is never anything).
    pub end: String,
    /// Rows after a position.
    pub page: String,
    /// Rows from the start.
    pub first: String,
    /// Distinct keys, for browsing.
    pub keys: String,
    /// Foreign keys: table, column, referenced table, referenced column.
    pub foreign_keys: String,
    /// Columns: table, column, type name.
    pub columns: String,
    /// Tables: name, estimated rows.
    pub tables: String,
    /// First primary-key column: table, column.
    pub primary_keys: String,
    /// The newest rows first.
    pub newest: String,
    /// Type names read as numbers.
    pub number_types: Vec<String>,
    /// Type names read as times.
    pub time_types: Vec<String>,
    /// Type names read as true / false.
    pub bool_types: Vec<String>,
    /// Functions a read never needs.
    pub denied_functions: Vec<String>,
    /// Version queries.
    pub versions: Vec<VersionQuery>,
}

/// The shipped dialects, by id.
pub const DIALECTS: [(&str, &str); 5] = [
    (
        "postgres",
        include_str!("../../../connectors/native-sql-in/dialects/postgres.toml"),
    ),
    (
        "timescale",
        include_str!("../../../connectors/native-sql-in/dialects/timescale.toml"),
    ),
    (
        "mysql",
        include_str!("../../../connectors/native-sql-in/dialects/mysql.toml"),
    ),
    (
        "mariadb",
        include_str!("../../../connectors/native-sql-in/dialects/mariadb.toml"),
    ),
    (
        "sqlserver",
        include_str!("../../../connectors/native-sql-in/dialects/sqlserver.toml"),
    ),
];

/// The shipped system profiles, by id.
pub const PROFILES: [(&str, &str); 1] = [(
    "kepware-datalogger-narrow",
    include_str!("../../../connectors/native-sql-in/profiles/kepware-datalogger-narrow.toml"),
)];

/// The compiled limits.
pub const LIMITS: &str = include_str!("../../../connectors/native-sql-in/limits.toml");

impl Dialect {
    /// The dialect `id`: the site's reviewed `dialects/<id>.toml`, or the shipped one.
    ///
    /// # Errors
    /// Unknown id, or a file that does not parse or check.
    pub fn named(id: &str) -> Result<Self, Refused> {
        let shipped = DIALECTS
            .iter()
            .find(|(name, _)| *name == id)
            .ok_or_else(|| refused(format!("No database dialect \"{id}\"")))?;
        let dialect: Self =
            kyubi_source_process::data::toml(&format!("dialects/{id}.toml"), shipped.1)
                .map_err(refused)?;
        if dialect.id != id {
            return Err(refused(format!(
                "Dialect file {id} names itself {}",
                dialect.id
            )));
        }
        Ok(dialect)
    }
    /// Quote one identifier; only plain names are accepted (letters, digits, `_`, `$`).
    ///
    /// # Errors
    /// Anything else, an empty name or one over 128 bytes.
    pub fn ident(&self, name: &str) -> Result<String, Refused> {
        let mut out = String::new();
        for (i, part) in name.split('.').enumerate() {
            let plain = !part.is_empty()
                && part.len() <= 128
                && part
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
                && part
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$');
            if !plain || i > 1 {
                return Err(refused(format!(
                    "\"{name}\" is not a plain table or column name (letters, digits, _ and $, optionally schema.table)"
                )));
            }
            if i > 0 {
                out.push('.');
            }
            let _ = write!(out, "{}{part}{}", self.quote[0], self.quote[1]);
        }
        Ok(out)
    }
    /// Fill a statement template; every value was built by this module.
    pub fn fill(template: &str, values: &[(&str, &str)]) -> String {
        let mut out = template.to_owned();
        for (name, value) in values {
            out = out.replace(&format!("{{{name}}}"), value);
        }
        out
    }
    /// A literal for a position value read back from this database: a number column's value
    /// stays a number (digits, one `.`), anything else becomes a quoted string. Text with a
    /// quote, backslash or control character is refused, never escaped.
    ///
    /// # Errors
    /// See above.
    pub fn literal(value: &str, number: bool) -> Result<String, Refused> {
        if number {
            let digits = value.strip_prefix('-').unwrap_or(value);
            let ok = !digits.is_empty()
                && value.len() <= 64
                && digits.chars().filter(|c| *c == '.').count() <= 1
                && digits.chars().all(|c| c.is_ascii_digit() || c == '.');
            return if ok {
                Ok(value.to_owned())
            } else {
                Err(refused("A position number is not a plain number"))
            };
        }
        if value.len() > 256
            || value
                .chars()
                .any(|c| c == '\'' || c == '\\' || c.is_control())
        {
            return Err(refused(
                "A position value holds a character a literal cannot carry",
            ));
        }
        Ok(format!("'{value}'"))
    }
}

/// One table or query to read.
#[derive(Debug, Clone, Default, Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct Read {
    /// First part of each signal's address.
    pub id: String,
    /// A table (schema.table) ...
    #[serde(default)]
    pub table: Option<String>,
    /// ... or one read-only SELECT.
    #[serde(default)]
    pub query: Option<String>,
    /// The column naming the thing a row is about.
    pub key: String,
    /// Value columns.
    pub values: Vec<String>,
    /// Text columns whose numbers are sent as numbers.
    #[serde(default)]
    pub numbers: Vec<String>,
    /// Units, by value column.
    #[serde(default)]
    pub units: BTreeMap<String, String>,
    /// The reading's own time.
    #[serde(default)]
    pub time: Option<String>,
    /// The source's own status code.
    #[serde(default)]
    pub status: Option<String>,
    /// How a status code reads as good, uncertain or bad (the shared flag table); required
    /// with `status`.
    #[serde(default)]
    pub quality: Option<kyubi_clr::flags::FlagQuality>,
    /// Rows after the last sealed one only; absent: a current-values table.
    #[serde(default)]
    pub watermark: Option<String>,
}

/// What a site reads.
#[derive(Debug, Clone, Default, Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    /// Profile id.
    pub id: String,
    /// Shown name.
    pub title: String,
    /// The reads.
    pub reads: Vec<Read>,
    /// The column naming each table's rows.
    #[serde(default)]
    pub labels: BTreeMap<String, String>,
}

/// One read, checked and turned into SQL for one dialect.
#[derive(Debug, Clone)]
pub struct Plan {
    /// The profile's read.
    pub read: Read,
    /// `FROM` target: a quoted table, or the checked query as a sub-select.
    pub source: String,
    /// Selected columns, quoted, in order: key, values, then time, status, watermark.
    pub columns: Vec<String>,
    /// Their names, in the same order.
    pub names: Vec<String>,
    /// The table the key column lives in, when the read is a table.
    pub table: Option<String>,
}

impl Profile {
    /// This source's own reads (`reads`: the profile text in its settings, built by the
    /// set-up screen), the site's profile (`site`: its reviewed profile.toml) or a shipped
    /// one, with `{table}` filled from the settings.
    ///
    /// # Errors
    /// Unknown profile, no reads yet, or a text that does not parse.
    pub fn named(id: &str, table: Option<&str>, reads: Option<&str>) -> Result<Self, Refused> {
        let text = if id == "reads" {
            reads.unwrap_or_default().to_owned()
        } else if id == "site" {
            kyubi_source_process::data::text("profile.toml", "").map_err(refused)?
        } else {
            PROFILES
                .iter()
                .find(|(name, _)| *name == id)
                .ok_or_else(|| refused(format!("No shipped profile \"{id}\"")))?
                .1
                .to_owned()
        };
        if id == "reads" && !text.trim().is_empty() {
            // A set-up value is one line: the same profile, as JSON.
            let profile: Self =
                serde_json::from_str(&text).map_err(|e| refused(format!("reads: {e}")))?;
            return profile.with_table(table);
        }
        if text.trim().is_empty() {
            return Err(refused(if id == "reads" {
                "Nothing to read yet: tick tables or write a SELECT"
            } else {
                "This site has no profile.toml yet: write one (see the package README) and review it"
            }));
        }
        Self::parse(&text, table)
    }
    /// Parse profile text.
    ///
    /// # Errors
    /// Bad TOML, or `{table}` used without a table in the settings.
    pub fn parse(text: &str, table: Option<&str>) -> Result<Self, Refused> {
        let profile: Self =
            toml::from_str(text).map_err(|e| refused(format!("profile: {}", e.message())))?;
        profile.with_table(table)
    }
    fn with_table(mut self, table: Option<&str>) -> Result<Self, Refused> {
        for read in &mut self.reads {
            if read.table.as_deref() == Some("{table}") {
                read.table = Some(
                    table
                        .filter(|t| !t.is_empty())
                        .ok_or_else(|| {
                            refused("This profile reads the table named in the settings; set Table")
                        })?
                        .to_owned(),
                );
            }
        }
        Ok(self)
    }
    /// Check every read and build its SQL pieces for `dialect`.
    ///
    /// # Errors
    /// The first read that cannot run read only, with the reason.
    pub fn plans(&self, dialect: &Dialect, limits: &Limits) -> Result<Vec<Plan>, Refused> {
        if self.reads.is_empty() || self.reads.len() > limits.reads {
            return Err(refused(format!(
                "A profile has 1 to {} reads; this one has {}",
                limits.reads,
                self.reads.len()
            )));
        }
        let mut seen = std::collections::BTreeSet::new();
        let mut plans = vec![];
        for read in &self.reads {
            if !seen.insert(read.id.as_str()) || !segment(&read.id) {
                return Err(refused(format!(
                    "Read id \"{}\" is repeated or not a plain name",
                    read.id
                )));
            }
            if read.status.is_some() != read.quality.is_some() {
                return Err(refused(format!(
                    "Read {}: a status column and its quality table go together",
                    read.id
                )));
            }
            if read.values.is_empty() {
                return Err(refused(format!("Read {} names no value columns", read.id)));
            }
            let (source, table) = match (&read.table, &read.query) {
                (Some(table), None) => (dialect.ident(table)?, Some(table.clone())),
                (None, Some(query)) => {
                    if query.len() > limits.query_bytes {
                        return Err(refused(format!(
                            "Read {}: the query is over {} bytes",
                            read.id, limits.query_bytes
                        )));
                    }
                    statement::check(query, dialect)
                        .map_err(|e| refused(format!("Read {}: {e}", read.id)))?;
                    (format!("({query}) AS kyubi_read"), None)
                }
                _ => {
                    return Err(refused(format!(
                        "Read {} needs a table or a query, not both",
                        read.id
                    )));
                }
            };
            let mut names = vec![read.key.clone()];
            names.extend(read.values.iter().cloned());
            for extra in [&read.time, &read.status, &read.watermark]
                .into_iter()
                .flatten()
            {
                if !names.contains(extra) {
                    names.push(extra.clone());
                }
            }
            if read.numbers.iter().any(|n| !read.values.contains(n))
                || read.units.keys().any(|n| !read.values.contains(n))
            {
                return Err(refused(format!(
                    "Read {}: numbers and units name only value columns",
                    read.id
                )));
            }
            let columns = names
                .iter()
                .map(|n| dialect.ident(n))
                .collect::<Result<Vec<_>, _>>()?;
            let plan = Plan {
                read: read.clone(),
                source,
                columns,
                names,
                table,
            };
            // The SQL this read will run must itself pass the check.
            statement::check(&plan.first_sql(dialect, 1)?, dialect)
                .map_err(|e| refused(format!("Read {}: {e}", read.id)))?;
            plans.push(plan);
        }
        Ok(plans)
    }
}

impl Plan {
    fn order(&self, dialect: &Dialect) -> Result<String, Refused> {
        let key = dialect.ident(&self.read.key)?;
        Ok(match &self.read.watermark {
            Some(w) if w != &self.read.key => format!("{}, {key}", dialect.ident(w)?),
            _ => key,
        })
    }
    /// Rows from the start.
    ///
    /// # Errors
    /// A name that is not plain (checked before).
    pub fn first_sql(&self, dialect: &Dialect, rows: usize) -> Result<String, Refused> {
        Ok(Dialect::fill(
            &dialect.first,
            &[
                ("columns", &self.columns.join(", ")),
                ("source", &self.source),
                ("order", &self.order(dialect)?),
                ("rows", &rows.to_string()),
            ],
        ))
    }
    /// Rows after the position (watermark, key).
    ///
    /// # Errors
    /// No watermark, or a position value a literal cannot carry.
    pub fn page_sql(
        &self,
        dialect: &Dialect,
        at: &crate::position::At,
        rows: usize,
    ) -> Result<String, Refused> {
        let column = self
            .read
            .watermark
            .as_ref()
            .ok_or_else(|| refused("A current-values read has no position"))?;
        let w = dialect.ident(column)?;
        let k = dialect.ident(&self.read.key)?;
        let lit = Dialect::literal(&at.watermark, at.watermark_number)?;
        let after = if column == &self.read.key {
            format!("{w} > {lit}")
        } else {
            format!(
                "({w} > {lit} OR ({w} = {lit} AND {k} > {}))",
                Dialect::literal(&at.key, at.key_number)?
            )
        };
        Ok(Dialect::fill(
            &dialect.page,
            &[
                ("columns", &self.columns.join(", ")),
                ("source", &self.source),
                ("after", &after),
                ("order", &self.order(dialect)?),
                ("rows", &rows.to_string()),
            ],
        ))
    }
    /// Distinct keys, for browsing.
    ///
    /// # Errors
    /// A name that is not plain.
    pub fn keys_sql(&self, dialect: &Dialect, rows: usize) -> Result<String, Refused> {
        Ok(Dialect::fill(
            &dialect.keys,
            &[
                ("key", &dialect.ident(&self.read.key)?),
                ("source", &self.source),
                ("rows", &rows.to_string()),
            ],
        ))
    }
}

/// A read id or key is one address segment: no `/`.
fn segment(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 64
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// The package limits: the site's reviewed limits.toml, or the shipped one.
///
/// # Errors
/// A replacement that does not parse.
pub fn limits() -> Result<Limits, Refused> {
    kyubi_source_process::data::toml("limits.toml", LIMITS).map_err(refused)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    const SITE: &str = r#"
id = "plant-db"
title = "Plant database"
[[reads]]
id = "readings"
table = "readings"
key = "machine_id"
values = ["temperature", "speed"]
units = { temperature = "°C" }
time = "taken_at"
watermark = "id"
"#;

    #[test]
    fn every_shipped_dialect_and_profile_parses() {
        let limits = limits().unwrap();
        for (id, _) in DIALECTS {
            let dialect = Dialect::named(id).unwrap();
            for (profile, _) in PROFILES {
                Profile::named(profile, Some("datalog"), None)
                    .unwrap()
                    .plans(&dialect, &limits)
                    .unwrap();
            }
            Profile::parse(SITE, None)
                .unwrap()
                .plans(&dialect, &limits)
                .unwrap();
        }
    }

    #[test]
    fn a_page_reads_after_the_position_in_order() {
        let dialect = Dialect::named("postgres").unwrap();
        let plans = Profile::parse(SITE, None)
            .unwrap()
            .plans(&dialect, &limits().unwrap())
            .unwrap();
        assert_eq!(
            plans[0]
                .page_sql(
                    &dialect,
                    &crate::position::At {
                        watermark: "41".into(),
                        watermark_number: true,
                        key: "7".into(),
                        key_number: true,
                        skip: 0,
                    },
                    500
                )
                .unwrap(),
            r#"SELECT "machine_id", "temperature", "speed", "taken_at", "id" FROM "readings" WHERE ("id" > 41 OR ("id" = 41 AND "machine_id" > 7)) ORDER BY "id", "machine_id" LIMIT 500"#
        );
        let tds = Dialect::named("sqlserver").unwrap();
        let plans = Profile::parse(SITE, None)
            .unwrap()
            .plans(&tds, &limits().unwrap())
            .unwrap();
        assert!(
            plans[0]
                .first_sql(&tds, 5)
                .unwrap()
                .starts_with("SELECT TOP (5) [machine_id]")
        );
    }

    #[test]
    fn names_and_positions_that_could_carry_sql_are_refused() {
        let dialect = Dialect::named("mysql").unwrap();
        for name in ["a`b", "a; drop", "x\"y", "", "a.b.c", "1abc", "a b"] {
            assert!(dialect.ident(name).is_err(), "{name}");
        }
        assert_eq!(
            dialect.ident("plant.readings").unwrap(),
            "`plant`.`readings`"
        );
        for value in ["x' OR '1'='1", "a\\", "a\nb"] {
            assert!(Dialect::literal(value, false).is_err(), "{value}");
        }
        for value in ["1 OR 1=1", "1;", "", "1.2.3", "0x1"] {
            assert!(Dialect::literal(value, true).is_err(), "{value}");
        }
        assert_eq!(Dialect::literal("-12", true).unwrap(), "-12");
        assert_eq!(Dialect::literal("7", false).unwrap(), "'7'");
        assert_eq!(
            Dialect::literal("2026-11-21 10:00:00.5+00", false).unwrap(),
            "'2026-11-21 10:00:00.5+00'"
        );
    }

    #[test]
    fn a_profile_that_cannot_run_is_refused_with_the_reason() {
        let dialect = Dialect::named("postgres").unwrap();
        let limits = limits().unwrap();
        let bad = [
            (
                SITE.replace("table = \"readings\"", "table = \"readings; drop table x\""),
                "plain",
            ),
            (SITE.replace("table = \"readings\"", ""), "table or a query"),
            (
                SITE.replace("values = [\"temperature\", \"speed\"]", "values = []"),
                "no value",
            ),
            (
                SITE.replace("id = \"readings\"", "id = \"a/b\""),
                "plain name",
            ),
            (
                SITE.replace(
                    "table = \"readings\"",
                    "query = \"DELETE FROM readings RETURNING *\"",
                ),
                "only a SELECT",
            ),
        ];
        for (text, reason) in bad {
            let error = Profile::parse(&text, None)
                .and_then(|p| p.plans(&dialect, &limits))
                .unwrap_err();
            assert!(error.0.contains(reason), "{error} lacks {reason}");
        }
        assert!(
            Profile::named("kepware-datalogger-narrow", None, None)
                .unwrap_err()
                .0
                .contains("set Table")
        );
    }
}
