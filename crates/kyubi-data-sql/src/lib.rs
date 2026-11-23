//! Ask the data: questions over the read sides, as one read-only SQL query.
//!
//! The read sides a query may use are data: named views, each filled from one read the screens
//! already make (its request and where its rows and columns are in the answer), typed columns
//! and words for a person and a model. Nothing here names a view or a column.
//!
//! A query is checked by SQLite itself on a database holding only the views' empty tables: one
//! statement, read-only, a SELECT that reads only those tables and calls only the allowed
//! functions; anything else (writing, PRAGMA, ATTACH, extensions, another table, a recursive
//! query, a parameter) is refused with the reason, never run. Running it fills only the views it
//! reads, at most `view_rows` rows each, and stops on time, rows and bytes from the settings.

pub mod engine;

use rusqlite::hooks::{AuthAction, AuthContext, Authorization};
use rusqlite::limits::Limit;
use rusqlite::types::ValueRef;
use rusqlite::{Connection, params_from_iter};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How far one query may go (`data-query.toml`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limits {
    /// Most rows filled into one view; a read side with more is cut and the answer says so.
    pub view_rows: usize,
    /// Most rows in an answer.
    pub answer_rows: usize,
    /// Most bytes of an answer's values (as JSON text), and of any one value a query makes.
    pub answer_bytes: usize,
    /// Longest a query may run, filling not included.
    pub time_ms: u64,
    /// Longest query text.
    pub sql_bytes: usize,
    /// Longest value filled from a read side; a longer one is cut.
    pub value_bytes: usize,
    /// SQLite's page cache for one query, in KiB.
    pub cache_kib: u32,
    /// Deepest expression.
    pub expr_depth: u32,
    /// Most SELECTs joined by UNION and the like.
    pub compound_selects: u32,
    /// How often (in SQLite steps) the time limit is looked at.
    pub check_every_ops: u32,
    /// Most views in the views file.
    pub views: usize,
    /// Most columns in one view.
    pub columns: usize,
    /// Query texts kept beside the access log; the oldest goes first.
    pub kept_queries: usize,
    /// The SQL functions a query may call (lower case); every other function is refused.
    pub functions: BTreeSet<String>,
}

impl Limits {
    /// The limits file's text, checked.
    pub fn parse(text: &str) -> Result<Self, String> {
        let limits: Self = toml::from_str(text).map_err(|e| format!("data-query settings: {e}"))?;
        let positive = [
            ("view_rows", limits.view_rows),
            ("answer_rows", limits.answer_rows),
            ("answer_bytes", limits.answer_bytes),
            ("sql_bytes", limits.sql_bytes),
            ("value_bytes", limits.value_bytes),
            ("views", limits.views),
            ("columns", limits.columns),
            ("kept_queries", limits.kept_queries),
        ];
        if let Some((name, _)) = positive.iter().find(|(_, v)| *v == 0) {
            return Err(format!("data-query settings: {name} must be at least 1"));
        }
        if limits.time_ms == 0 || limits.check_every_ops == 0 || limits.expr_depth == 0 {
            return Err(
                "data-query settings: time_ms, check_every_ops and expr_depth must be at least 1"
                    .into(),
            );
        }
        if [limits.answer_bytes, limits.sql_bytes, limits.value_bytes]
            .iter()
            .any(|v| i32::try_from(*v).is_err())
        {
            return Err("data-query settings: a byte limit is larger than SQLite takes".into());
        }
        if let Some(bad) = limits.functions.iter().find(|f| !is_name(f)) {
            return Err(format!(
                "data-query settings: {bad:?} is not a function name"
            ));
        }
        Ok(limits)
    }
}

/// What a column holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Text.
    Text,
    /// Whole numbers (true and false are 1 and 0).
    Integer,
    /// Numbers.
    Real,
}

impl Kind {
    fn sql(self) -> &'static str {
        match self {
            Self::Text => "TEXT",
            Self::Integer => "INTEGER",
            Self::Real => "REAL",
        }
    }
}

/// One column of a view.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Column {
    /// The column's name in SQL.
    pub name: String,
    /// Where the value is in one row of the read (a JSON pointer, `/a/b`).
    #[serde(skip_serializing)]
    pub path: String,
    /// What it holds.
    #[serde(rename = "type")]
    pub kind: Kind,
    /// What it is, in plain words.
    pub description: String,
}

/// One view: a read the screens already make, as a table.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct View {
    /// The table's name in SQL.
    pub name: String,
    /// What a row is, in plain words.
    pub description: String,
    /// The read that fills it, as the engine's read request (its `operation` and fields).
    #[serde(skip_serializing)]
    pub look: serde_json::Map<String, Value>,
    /// Where the rows are in the read's answer (a JSON pointer; empty for the whole answer).
    #[serde(skip_serializing)]
    pub rows: String,
    /// Where the next page's position is, for a read that comes in pages; it is sent back as
    /// `after`.
    #[serde(default, skip_serializing)]
    pub next: Option<String>,
    /// The columns.
    #[serde(rename = "column")]
    pub columns: Vec<Column>,
}

/// The views a query may read (`data-views.toml`).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Views {
    /// In file order.
    pub views: Vec<View>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ViewsFile {
    #[serde(rename = "view", default)]
    views: Vec<View>,
}

/// A lower-case SQL name: a letter, then letters, digits or `_`.
fn is_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

fn is_pointer(text: &str) -> bool {
    text.is_empty() || text.starts_with('/')
}

impl Views {
    /// The views file's text, checked against `limits`.
    pub fn parse(text: &str, limits: &Limits) -> Result<Self, String> {
        let file: ViewsFile = toml::from_str(text).map_err(|e| format!("data views: {e}"))?;
        if file.views.len() > limits.views {
            return Err(format!(
                "data views: {} views, more than the {} allowed",
                file.views.len(),
                limits.views
            ));
        }
        let mut names = BTreeSet::new();
        for view in &file.views {
            let at = format!("data view {:?}", view.name);
            if !is_name(&view.name) || view.name.starts_with("sqlite") {
                return Err(format!("{at}: not a table name (a-z, 0-9, _)"));
            }
            if !names.insert(view.name.as_str()) {
                return Err(format!("{at}: named twice"));
            }
            if !view.look.get("operation").is_some_and(Value::is_string) {
                return Err(format!("{at}: look has no operation"));
            }
            if !is_pointer(&view.rows) || !view.next.as_deref().is_none_or(is_pointer) {
                return Err(format!("{at}: rows and next are JSON pointers (/a/b)"));
            }
            if view.columns.is_empty() || view.columns.len() > limits.columns {
                return Err(format!(
                    "{at}: 1 to {} columns, not {}",
                    limits.columns,
                    view.columns.len()
                ));
            }
            let mut columns = BTreeSet::new();
            for column in &view.columns {
                if !is_name(&column.name) || !columns.insert(column.name.as_str()) {
                    return Err(format!(
                        "{at}: column {:?} is not a name, or named twice",
                        column.name
                    ));
                }
                if !is_pointer(&column.path) {
                    return Err(format!(
                        "{at}: column {:?} path is not a JSON pointer",
                        column.name
                    ));
                }
            }
        }
        Ok(Self { views: file.views })
    }

    /// The view called `name`.
    pub fn get(&self, name: &str) -> Option<&View> {
        self.views.iter().find(|v| v.name == name)
    }
}

/// Why a query is not run or did not finish.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused(pub String);

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Refused {}

fn refused(reason: impl Into<String>) -> Refused {
    Refused(reason.into())
}

/// A query SQLite accepted under the rules, and the views it reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checked {
    /// The query as given.
    pub sql: String,
    /// The views it reads, by name.
    pub views: Vec<String>,
    /// Its answer's column names.
    pub columns: Vec<String>,
}

/// What the authorizer saw: tables read, and the first thing refused.
#[derive(Default)]
struct Seen {
    tables: BTreeSet<String>,
    refused: Option<String>,
}

fn open(views: &Views, limits: &Limits) -> Result<Connection, Refused> {
    let fault = |e: rusqlite::Error| refused(format!("the query engine could not start: {e}"));
    let conn = Connection::open_in_memory().map_err(fault)?;
    for view in &views.views {
        let columns: Vec<String> = view
            .columns
            .iter()
            .map(|c| format!("\"{}\" {}", c.name, c.kind.sql()))
            .collect();
        conn.execute_batch(&format!(
            "CREATE TABLE \"{}\" ({}) STRICT;",
            view.name,
            columns.join(", ")
        ))
        .map_err(fault)?;
    }
    conn.pragma_update(None, "cache_size", -i64::from(limits.cache_kib))
        .map_err(fault)?;
    let as_int = |v: usize| i32::try_from(v).unwrap_or(i32::MAX);
    for (limit, value) in [
        (Limit::SQLITE_LIMIT_SQL_LENGTH, as_int(limits.sql_bytes)),
        (Limit::SQLITE_LIMIT_LENGTH, as_int(limits.answer_bytes)),
        (
            Limit::SQLITE_LIMIT_EXPR_DEPTH,
            i32::try_from(limits.expr_depth).unwrap_or(i32::MAX),
        ),
        (
            Limit::SQLITE_LIMIT_COMPOUND_SELECT,
            i32::try_from(limits.compound_selects).unwrap_or(i32::MAX),
        ),
        (Limit::SQLITE_LIMIT_ATTACHED, 0),
    ] {
        conn.set_limit(limit, value).map_err(fault)?;
    }
    Ok(conn)
}

/// From here on the database only answers: `query_only`, and the authorizer allows nothing but
/// a SELECT reading the views and calling the allowed functions.
fn guard(
    conn: &mut Connection,
    views: &Views,
    limits: &Limits,
) -> Result<Arc<Mutex<Seen>>, Refused> {
    conn.pragma_update(None, "query_only", true)
        .map_err(|e| refused(format!("the query engine could not start: {e}")))?;
    let seen = Arc::new(Mutex::new(Seen::default()));
    let names: BTreeSet<String> = views.views.iter().map(|v| v.name.clone()).collect();
    let functions = limits.functions.clone();
    let record = seen.clone();
    conn.authorizer(Some(move |context: AuthContext<'_>| {
        let Ok(mut seen) = record.lock() else {
            return Authorization::Deny;
        };
        let denied = match context.action {
            AuthAction::Select => None,
            AuthAction::Read { table_name, .. } if names.contains(table_name) => {
                seen.tables.insert(table_name.to_owned());
                None
            }
            AuthAction::Read { table_name, .. } => {
                Some(format!("{table_name} is not one of the data views"))
            }
            AuthAction::Function { function_name }
                if functions.contains(&function_name.to_ascii_lowercase()) =>
            {
                None
            }
            AuthAction::Function { function_name } => {
                Some(format!("the function {function_name} is not allowed"))
            }
            AuthAction::Recursive => Some("a recursive query is not allowed".to_owned()),
            AuthAction::Pragma { .. } => Some("PRAGMA is not allowed".to_owned()),
            AuthAction::Attach { .. } | AuthAction::Detach { .. } => {
                Some("ATTACH is not allowed".to_owned())
            }
            _ => Some("only a SELECT is allowed".to_owned()),
        };
        match denied {
            None => Authorization::Allow,
            Some(reason) => {
                seen.refused.get_or_insert(reason);
                Authorization::Deny
            }
        }
    }))
    .map_err(|e| refused(format!("the query engine could not start: {e}")))?;
    Ok(seen)
}

/// Prepare `sql` under the guard; the reason when SQLite or the rules say no.
fn prepare<'c>(
    conn: &'c Connection,
    sql: &str,
    seen: &Mutex<Seen>,
) -> Result<rusqlite::Statement<'c>, Refused> {
    let statement = conn.prepare(sql).map_err(|e| {
        let rule = seen.lock().ok().and_then(|s| s.refused.clone());
        match (rule, e) {
            (Some(reason), _) => refused(reason),
            (None, rusqlite::Error::MultipleStatement) => {
                refused("one statement only (a single SELECT)")
            }
            (None, rusqlite::Error::SqliteFailure(_, Some(message))) => refused(message),
            (None, e) => refused(e.to_string()),
        }
    })?;
    if !statement.readonly() || statement.is_explain() != 0 {
        return Err(refused("only a SELECT is allowed"));
    }
    if statement.parameter_count() > 0 {
        return Err(refused(
            "a query takes no parameters; write the values in it",
        ));
    }
    if statement.column_count() == 0 {
        return Err(refused("only a SELECT is allowed"));
    }
    Ok(statement)
}

/// Check `sql` against the views and the rules, without any data.
pub fn check(sql: &str, views: &Views, limits: &Limits) -> Result<Checked, Refused> {
    let sql = sql.trim();
    if sql.is_empty() {
        return Err(refused("the query is empty"));
    }
    if sql.len() > limits.sql_bytes {
        return Err(refused(format!(
            "the query is longer than {} bytes",
            limits.sql_bytes
        )));
    }
    let mut conn = open(views, limits)?;
    let seen = guard(&mut conn, views, limits)?;
    let statement = prepare(&conn, sql, &seen)?;
    let columns = statement.column_names().map(str::to_owned).collect();
    drop(statement);
    let tables = seen.lock().map(|s| s.tables.clone()).unwrap_or_default();
    Ok(Checked {
        sql: sql.to_owned(),
        // A query that reads no column of a table still names it (SQLite reports the table
        // with an empty column name), so a count fills its view.
        views: tables.into_iter().collect(),
        columns,
    })
}

/// The rows of one view as read, and whether every row the read side has is there.
#[derive(Debug, Clone, PartialEq)]
pub struct Filled {
    /// The rows, as the read gave them.
    pub rows: Vec<Value>,
    /// False when the read side had more than `view_rows` (or more pages than were read).
    pub complete: bool,
}

/// Read one view through `read` (the read request in, its answer out), page after page up to
/// `view_rows` rows.
pub async fn fill<F, Fut>(view: &View, limits: &Limits, mut read: F) -> Result<Filled, Refused>
where
    F: FnMut(Value) -> Fut,
    Fut: std::future::Future<Output = Result<Value, String>>,
{
    let mut rows = Vec::new();
    let mut request = view.look.clone();
    loop {
        let answer = read(Value::Object(request.clone()))
            .await
            .map_err(|e| refused(format!("the view {} could not be read: {e}", view.name)))?;
        let found = answer
            .pointer(&view.rows)
            .and_then(Value::as_array)
            .ok_or_else(|| refused(format!("the view {} gave no rows", view.name)))?;
        let room = limits.view_rows - rows.len();
        rows.extend(found.iter().take(room).cloned());
        if found.len() > room {
            return Ok(Filled {
                rows,
                complete: false,
            });
        }
        let next = view
            .next
            .as_deref()
            .and_then(|p| answer.pointer(p))
            .filter(|v| !v.is_null())
            .cloned();
        match next {
            None => {
                return Ok(Filled {
                    rows,
                    complete: true,
                });
            }
            Some(_) if rows.len() >= limits.view_rows => {
                return Ok(Filled {
                    rows,
                    complete: false,
                });
            }
            Some(after) => {
                request.insert("after".into(), after);
            }
        }
    }
}

/// One view's filling, as an answer reports it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ViewFilled {
    /// The view.
    pub view: String,
    /// Rows filled.
    pub rows: usize,
    /// False when the read side had more rows than were filled.
    pub complete: bool,
}

/// A query's answer.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Answer {
    /// The column names.
    pub columns: Vec<String>,
    /// The rows (numbers, text or null).
    pub rows: Vec<Vec<Value>>,
    /// Why the rows stop early: `rows` or `bytes` past their limit; none when complete.
    pub truncated: Option<String>,
    /// How each view the query read was filled.
    pub views: Vec<ViewFilled>,
    /// How long the query ran.
    pub elapsed_ms: u64,
}

/// A JSON value as the column's SQL value (null when it is missing or not that type).
fn cell(value: Option<&Value>, kind: Kind, limits: &Limits) -> rusqlite::types::Value {
    use rusqlite::types::Value as Sql;
    let Some(value) = value else {
        return Sql::Null;
    };
    match (kind, value) {
        (_, Value::Null) => Sql::Null,
        (Kind::Integer, Value::Bool(b)) => Sql::Integer(i64::from(*b)),
        (Kind::Integer, Value::Number(n)) => n.as_i64().map_or(Sql::Null, Sql::Integer),
        (Kind::Integer, Value::String(s)) => s.trim().parse().map_or(Sql::Null, Sql::Integer),
        (Kind::Real, Value::Number(n)) => n.as_f64().map_or(Sql::Null, Sql::Real),
        (Kind::Real, Value::String(s)) => s
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .map_or(Sql::Null, Sql::Real),
        (Kind::Text, value) => {
            let text = match value {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            };
            let mut end = text.len().min(limits.value_bytes);
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            Sql::Text(text[..end].to_owned())
        }
        _ => Sql::Null,
    }
}

/// Run a checked query over the filled views (`filled` holds each view it reads).
pub fn run(
    checked: &Checked,
    views: &Views,
    limits: &Limits,
    filled: &BTreeMap<String, Filled>,
) -> Result<Answer, Refused> {
    let fault = |e: rusqlite::Error| refused(format!("the views could not be filled: {e}"));
    let mut conn = open(views, limits)?;
    let mut report = Vec::new();
    for name in &checked.views {
        let view = views
            .get(name)
            .ok_or_else(|| refused(format!("{name} is not one of the data views")))?;
        let rows = filled
            .get(name)
            .ok_or_else(|| refused(format!("the view {name} was not read")))?;
        let marks = vec!["?"; view.columns.len()].join(", ");
        let tx = conn.transaction().map_err(fault)?;
        {
            let mut insert = tx
                .prepare(&format!("INSERT INTO \"{name}\" VALUES ({marks})"))
                .map_err(fault)?;
            for row in &rows.rows {
                let values = view
                    .columns
                    .iter()
                    .map(|c| cell(row.pointer(&c.path), c.kind, limits));
                insert.execute(params_from_iter(values)).map_err(fault)?;
            }
        }
        tx.commit().map_err(fault)?;
        report.push(ViewFilled {
            view: name.clone(),
            rows: rows.rows.len(),
            complete: rows.complete,
        });
    }
    let seen = guard(&mut conn, views, limits)?;
    let started = Instant::now();
    let deadline = started + Duration::from_millis(limits.time_ms);
    conn.progress_handler(
        i32::try_from(limits.check_every_ops).unwrap_or(i32::MAX),
        Some(move || Instant::now() >= deadline),
    )
    .map_err(fault)?;
    let mut statement = prepare(&conn, &checked.sql, &seen)?;
    let columns: Vec<String> = statement.column_names().map(str::to_owned).collect();
    let width = columns.len();
    let time_up = || {
        refused(format!(
            "the query ran longer than {} ms and was stopped",
            limits.time_ms
        ))
    };
    let mut rows = Vec::new();
    let mut bytes = 0usize;
    let mut truncated = None;
    let mut result = statement.query([]).map_err(|_| time_up())?;
    loop {
        let row = match result.next() {
            Ok(Some(row)) => row,
            Ok(None) => break,
            Err(rusqlite::Error::SqliteFailure(e, _))
                if e.code == rusqlite::ErrorCode::OperationInterrupted =>
            {
                return Err(time_up());
            }
            Err(rusqlite::Error::SqliteFailure(_, Some(message))) => return Err(refused(message)),
            Err(e) => return Err(refused(e.to_string())),
        };
        if rows.len() == limits.answer_rows {
            truncated = Some("rows".to_owned());
            break;
        }
        let mut values = Vec::with_capacity(width);
        for i in 0..width {
            let value = match row.get_ref(i).map_err(|e| refused(e.to_string()))? {
                ValueRef::Null => Value::Null,
                ValueRef::Integer(v) => Value::from(v),
                ValueRef::Real(v) => {
                    serde_json::Number::from_f64(v).map_or(Value::Null, Value::Number)
                }
                ValueRef::Text(t) => Value::from(String::from_utf8_lossy(t).into_owned()),
                ValueRef::Blob(_) => Value::from("(binary)"),
            };
            bytes += value.to_string().len();
            values.push(value);
        }
        if bytes > limits.answer_bytes {
            truncated = Some("bytes".to_owned());
            break;
        }
        rows.push(values);
    }
    Ok(Answer {
        columns,
        rows,
        truncated,
        views: report,
        elapsed_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
    })
}

#[cfg(test)]
mod tests;
