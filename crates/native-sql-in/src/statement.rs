//! Every statement is parsed and checked before it runs: one SELECT, nothing else.
use crate::profile::Dialect;
use sqlparser::ast::{Expr, ObjectName, Query, SetExpr, Statement, Visit, Visitor};
use std::ops::ControlFlow;

/// Why a statement is refused.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum Refusal {
    /// It does not parse in this dialect.
    #[error("the statement does not parse as {0} SQL")]
    Parse(String),
    /// Not exactly one statement.
    #[error("only one statement is allowed; this text holds {0}")]
    Count(usize),
    /// Not a query.
    #[error("only a SELECT is allowed, not {0}")]
    NotSelect(String),
    /// A query that writes, locks or stores its result.
    #[error("only a SELECT that reads is allowed: {0}")]
    Writes(&'static str),
    /// A function or table function a read never needs.
    #[error("{0} is not allowed in a read")]
    Denied(String),
}

/// Check `sql` for `dialect`.
///
/// # Errors
/// See [`Refusal`].
pub fn check(sql: &str, dialect: &Dialect) -> Result<(), Refusal> {
    let parsed = match dialect.parser.as_str() {
        "postgres" => {
            sqlparser::parser::Parser::parse_sql(&sqlparser::dialect::PostgreSqlDialect {}, sql)
        }
        "mysql" => sqlparser::parser::Parser::parse_sql(&sqlparser::dialect::MySqlDialect {}, sql),
        "mssql" => sqlparser::parser::Parser::parse_sql(&sqlparser::dialect::MsSqlDialect {}, sql),
        other => return Err(Refusal::Parse(other.to_owned())),
    }
    .map_err(|_| Refusal::Parse(dialect.parser.clone()))?;
    let [statement] = parsed.as_slice() else {
        return Err(Refusal::Count(parsed.len()));
    };
    if !matches!(statement, Statement::Query(_)) {
        let text = statement.to_string();
        let word = text
            .split_whitespace()
            .next()
            .unwrap_or("this")
            .to_uppercase();
        return Err(Refusal::NotSelect(word));
    }
    let mut walk = Walk {
        denied: &dialect.denied_functions,
    };
    match statement.visit(&mut walk) {
        ControlFlow::Break(refusal) => Err(refusal),
        ControlFlow::Continue(()) => Ok(()),
    }
}

struct Walk<'a> {
    denied: &'a [String],
}

impl Walk<'_> {
    fn name(&self, name: &ObjectName) -> ControlFlow<Refusal> {
        let text = name.to_string();
        let last = text
            .rsplit('.')
            .next()
            .unwrap_or(&text)
            .trim_matches(|c| matches!(c, '"' | '`' | '[' | ']'))
            .to_ascii_lowercase();
        if self.denied.iter().any(|d| d.eq_ignore_ascii_case(&last)) {
            return ControlFlow::Break(Refusal::Denied(last));
        }
        ControlFlow::Continue(())
    }
    fn body(body: &SetExpr) -> ControlFlow<Refusal> {
        match body {
            SetExpr::Select(select) => {
                if select.into.is_some() {
                    return ControlFlow::Break(Refusal::Writes("SELECT INTO stores rows"));
                }
                ControlFlow::Continue(())
            }
            SetExpr::Query(query) => Self::body(&query.body),
            SetExpr::SetOperation { left, right, .. } => {
                Self::body(left)?;
                Self::body(right)
            }
            SetExpr::Values(_) => ControlFlow::Continue(()),
            _ => ControlFlow::Break(Refusal::Writes("a statement inside the query changes data")),
        }
    }
}

impl Visitor for Walk<'_> {
    type Break = Refusal;
    fn pre_visit_query(&mut self, query: &Query) -> ControlFlow<Refusal> {
        if !query.locks.is_empty() {
            return ControlFlow::Break(Refusal::Writes("FOR UPDATE / FOR SHARE takes locks"));
        }
        Self::body(&query.body)
    }
    fn pre_visit_relation(&mut self, relation: &ObjectName) -> ControlFlow<Refusal> {
        self.name(relation)
    }
    fn pre_visit_expr(&mut self, expr: &Expr) -> ControlFlow<Refusal> {
        if let Expr::Function(function) = expr {
            return self.name(&function.name);
        }
        ControlFlow::Continue(())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_plain_select_passes_in_every_dialect() {
        for (id, _) in crate::profile::DIALECTS {
            let dialect = Dialect::named(id).unwrap();
            check(
                "SELECT m.name, r.value FROM readings r JOIN machines m ON m.id = r.machine_id \
                 WHERE r.id > 10 UNION ALL SELECT 'x', 1",
                &dialect,
            )
            .unwrap();
        }
    }

    #[test]
    fn hostile_statements_are_refused_before_they_run() {
        let pg = Dialect::named("postgres").unwrap();
        let cases = [
            ("SELECT 1; DROP TABLE readings", "only one statement"),
            ("DROP TABLE readings", "not DROP"),
            ("DELETE FROM readings", "not DELETE"),
            ("UPDATE readings SET value = 0", "not UPDATE"),
            ("INSERT INTO readings VALUES (1)", "not INSERT"),
            ("COPY readings TO '/tmp/x'", "not COPY"),
            ("SET default_transaction_read_only = off", "not SET"),
            ("SELECT * INTO stolen FROM readings", "SELECT INTO"),
            ("SELECT * FROM readings FOR UPDATE", "locks"),
            ("SELECT pg_sleep(100)", "pg_sleep"),
            (
                "SELECT * FROM readings WHERE pg_catalog.pg_sleep(1) IS NULL",
                "pg_sleep",
            ),
            ("SELECT pg_read_file('/etc/passwd')", "pg_read_file"),
            (
                "SELECT * FROM dblink('host=x', 'select 1') AS t(a int)",
                "dblink",
            ),
            (
                "WITH gone AS (DELETE FROM readings RETURNING *) SELECT * FROM gone",
                "",
            ),
            ("SELECT (SELECT set_config('a','b',false))", "set_config"),
            ("SELECT 1 /* ; DROP TABLE readings */", ""),
            ("SELECT * FROM readings WHERE id = 1 -- ; DROP", ""),
            ("not sql at all", "does not parse"),
        ];
        for (sql, reason) in cases {
            match check(sql, &pg) {
                Err(refusal) => assert!(refusal.to_string().contains(reason), "{sql}: {refusal}"),
                // Comments are not statements: these two are a single harmless SELECT.
                Ok(()) => assert!(sql.contains("--") || sql.contains("/*"), "{sql} passed"),
            }
        }
        let mysql = Dialect::named("mysql").unwrap();
        for sql in [
            "SELECT SLEEP(10)",
            "SELECT BENCHMARK(1000000000, MD5('x'))",
            "SELECT LOAD_FILE('/etc/passwd')",
            "SELECT * FROM readings INTO OUTFILE '/tmp/x'",
        ] {
            assert!(check(sql, &mysql).is_err(), "{sql}");
        }
        let mssql = Dialect::named("sqlserver").unwrap();
        for sql in [
            "SELECT * FROM OPENROWSET('SQLNCLI', 'x', 'select 1')",
            "EXEC xp_cmdshell 'dir'",
            "SELECT 1; WAITFOR DELAY '00:01:00'",
            "SELECT * INTO #copy FROM readings",
        ] {
            assert!(check(sql, &mssql).is_err(), "{sql}");
        }
    }
}
