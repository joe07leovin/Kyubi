//! The three wire families, behind one small port. Every cell comes back as text with its
//! column's kind; nothing here knows a profile.
use crate::profile::{Dialect, Wire};
use async_trait::async_trait;
use kyubi_credentials::CredentialValues;

/// A database failure; the text never carries a password.
#[derive(Debug, thiserror::Error)]
pub enum DbError {
    /// The server could not be reached or refused the login.
    #[error("cannot connect: {0}")]
    Connect(String),
    /// A statement failed.
    #[error("the database refused a statement: {0}")]
    Statement(String),
    /// The session is not read only.
    #[error("the session is not read only ({0}); reading stops")]
    NotReadOnly(String),
    /// More rows than allowed.
    #[error("more than {0} rows")]
    Rows(usize),
}

/// What a column holds, as far as a reading cares.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// true / false.
    Bool,
    /// A whole number.
    Int,
    /// A floating number.
    Float,
    /// An exact decimal.
    Number,
    /// A date or time.
    Time,
    /// Anything else, as text.
    Text,
}

/// Rows of one query, every cell as text.
#[derive(Debug, Clone, Default)]
pub struct Table {
    /// Column names, in order (empty for SQL Server when there are no rows).
    pub names: Vec<String>,
    /// Column kinds, in order (empty when there are no rows).
    pub kinds: Vec<Kind>,
    /// Rows; `None` is SQL NULL.
    pub rows: Vec<Vec<Option<String>>>,
}

/// One open, read-only session.
#[async_trait]
pub trait Database: Send {
    /// Run a statement that returns nothing worth keeping (session settings, begin, end).
    async fn run(&mut self, sql: &str) -> Result<(), DbError>;
    /// Run a query; more than `rows` rows is refused.
    async fn table(&mut self, sql: &str, rows: usize) -> Result<Table, DbError>;
}

/// Connection settings from the set-up form; the login comes from the secret store.
pub struct Target<'a> {
    /// Host name or address.
    pub host: &'a str,
    /// Port.
    pub port: u16,
    /// Database name.
    pub database: &'a str,
    /// TLS required.
    pub tls: bool,
    /// Connect deadline.
    pub timeout: std::time::Duration,
}

fn secret<'a>(c: &'a CredentialValues, field: &str) -> Result<&'a str, DbError> {
    c.get(field)
        .map(|v| v.expose())
        .ok_or_else(|| DbError::Connect(format!("no {field} in the secret store")))
}

/// Open a session for `dialect` and make it read only (session statements, then the check).
///
/// # Errors
/// The server cannot be reached, refuses the login, or the session is not read only.
pub async fn open(
    dialect: &Dialect,
    target: &Target<'_>,
    credentials: &CredentialValues,
) -> Result<Box<dyn Database>, DbError> {
    let user = secret(credentials, "username")?;
    let password = secret(credentials, "password")?;
    let mut db: Box<dyn Database> = match dialect.driver {
        Wire::Postgres => Box::new(postgres::open(target, user, password).await?),
        Wire::Mysql => Box::new(mysql::open(target, user, password).await?),
        Wire::Tds => Box::new(tds::open(target, user, password).await?),
    };
    let ms = target.timeout.as_millis().to_string();
    let s = target.timeout.as_secs().max(1).to_string();
    for statement in &dialect.session {
        db.run(&Dialect::fill(
            statement,
            &[("timeout_ms", &ms), ("timeout_s", &s)],
        ))
        .await?;
    }
    if let Some(check) = &dialect.read_only_check {
        let table = db.table(&check.query, 1).await?;
        let got = table
            .rows
            .first()
            .and_then(|r| r.first().cloned().flatten())
            .unwrap_or_default();
        if got != check.expect {
            return Err(DbError::NotReadOnly(format!("{} gave {got}", check.query)));
        }
    }
    Ok(db)
}

fn statement(e: impl std::fmt::Display) -> DbError {
    DbError::Statement(e.to_string())
}

mod postgres {
    use super::{Database, DbError, Kind, Table, Target};
    use async_trait::async_trait;
    use tokio_postgres::types::Type;

    pub struct Session {
        client: tokio_postgres::Client,
        task: tokio::task::JoinHandle<()>,
    }
    impl Drop for Session {
        fn drop(&mut self) {
            self.task.abort();
        }
    }

    pub async fn open(t: &Target<'_>, user: &str, password: &str) -> Result<Session, DbError> {
        let mut config = tokio_postgres::Config::new();
        config
            .host(t.host)
            .port(t.port)
            .dbname(t.database)
            .user(user)
            .password(password)
            .application_name("kyubi-sql-in")
            .connect_timeout(t.timeout);
        let connect = |e: tokio_postgres::Error| match said(e) {
            DbError::Statement(text) => DbError::Connect(text),
            other => other,
        };
        let (client, task) = if t.tls {
            config.ssl_mode(tokio_postgres::config::SslMode::Require);
            let tls =
                native_tls::TlsConnector::new().map_err(|e| DbError::Connect(e.to_string()))?;
            let (client, connection) = config
                .connect(postgres_native_tls::MakeTlsConnector::new(tls))
                .await
                .map_err(connect)?;
            (client, tokio::spawn(async move { drop(connection.await) }))
        } else {
            let (client, connection) = config
                .connect(tokio_postgres::NoTls)
                .await
                .map_err(connect)?;
            (client, tokio::spawn(async move { drop(connection.await) }))
        };
        Ok(Session { client, task })
    }

    /// The server's own message (tokio-postgres says only "db error").
    fn said(e: tokio_postgres::Error) -> DbError {
        DbError::Statement(e.as_db_error().map_or_else(
            || {
                // tokio-postgres keeps the cause (refused, timed out, TLS) in its source chain.
                let mut text = e.to_string();
                let mut cause = std::error::Error::source(&e);
                while let Some(c) = cause {
                    text = format!("{text}: {c}");
                    cause = c.source();
                }
                text
            },
            |d| d.message().to_owned(),
        ))
    }

    fn kind(t: &Type) -> Kind {
        match *t {
            Type::BOOL => Kind::Bool,
            Type::INT2 | Type::INT4 | Type::INT8 | Type::OID => Kind::Int,
            Type::FLOAT4 | Type::FLOAT8 => Kind::Float,
            Type::NUMERIC => Kind::Number,
            Type::TIMESTAMP | Type::TIMESTAMPTZ | Type::DATE => Kind::Time,
            _ => Kind::Text,
        }
    }

    #[async_trait]
    impl Database for Session {
        async fn run(&mut self, sql: &str) -> Result<(), DbError> {
            self.client.batch_execute(sql).await.map_err(said)
        }
        async fn table(&mut self, sql: &str, rows: usize) -> Result<Table, DbError> {
            // Types from the server's own description; cells as the server writes them.
            let prepared = self.client.prepare(sql).await.map_err(said)?;
            let kinds: Vec<Kind> = prepared.columns().iter().map(|c| kind(c.type_())).collect();
            let names = prepared
                .columns()
                .iter()
                .map(|c| c.name().to_owned())
                .collect();
            let mut table = Table {
                names,
                kinds,
                rows: vec![],
            };
            for message in self.client.simple_query(sql).await.map_err(said)? {
                if let tokio_postgres::SimpleQueryMessage::Row(row) = message {
                    if table.rows.len() == rows {
                        return Err(DbError::Rows(rows));
                    }
                    table.rows.push(
                        (0..row.len())
                            .map(|i| row.get(i).map(str::to_owned))
                            .collect(),
                    );
                }
            }
            Ok(table)
        }
    }
}

mod mysql {
    use super::{Database, DbError, Kind, Table, Target, statement};
    use async_trait::async_trait;
    use mysql_async::consts::ColumnType as C;
    use mysql_async::prelude::Queryable;

    pub struct Session {
        conn: mysql_async::Conn,
    }

    pub async fn open(t: &Target<'_>, user: &str, password: &str) -> Result<Session, DbError> {
        let mut builder = mysql_async::OptsBuilder::default()
            .ip_or_hostname(t.host)
            .tcp_port(t.port)
            .db_name(Some(t.database))
            .user(Some(user))
            .pass(Some(password));
        if t.tls {
            builder = builder.ssl_opts(Some(mysql_async::SslOpts::default()));
        }
        let conn = tokio::time::timeout(t.timeout, mysql_async::Conn::new(builder))
            .await
            .map_err(|_| DbError::Connect("no answer in time".into()))?
            .map_err(|e| DbError::Connect(e.to_string()))?;
        Ok(Session { conn })
    }

    fn kind(t: C) -> Kind {
        match t {
            C::MYSQL_TYPE_TINY
            | C::MYSQL_TYPE_SHORT
            | C::MYSQL_TYPE_LONG
            | C::MYSQL_TYPE_LONGLONG
            | C::MYSQL_TYPE_INT24
            | C::MYSQL_TYPE_YEAR => Kind::Int,
            C::MYSQL_TYPE_FLOAT | C::MYSQL_TYPE_DOUBLE => Kind::Float,
            C::MYSQL_TYPE_DECIMAL | C::MYSQL_TYPE_NEWDECIMAL => Kind::Number,
            C::MYSQL_TYPE_DATE
            | C::MYSQL_TYPE_DATETIME
            | C::MYSQL_TYPE_DATETIME2
            | C::MYSQL_TYPE_TIMESTAMP
            | C::MYSQL_TYPE_TIMESTAMP2 => Kind::Time,
            C::MYSQL_TYPE_BIT => Kind::Bool,
            _ => Kind::Text,
        }
    }

    #[async_trait]
    impl Database for Session {
        async fn run(&mut self, sql: &str) -> Result<(), DbError> {
            self.conn.query_drop(sql).await.map_err(statement)
        }
        async fn table(&mut self, sql: &str, rows: usize) -> Result<Table, DbError> {
            let mut result = self.conn.query_iter(sql).await.map_err(statement)?;
            let columns = result.columns();
            let kinds = columns
                .as_ref()
                .map(|c| c.iter().map(|c| kind(c.column_type())).collect())
                .unwrap_or_default();
            let names = columns
                .as_ref()
                .map(|c| c.iter().map(|c| c.name_str().into_owned()).collect())
                .unwrap_or_default();
            let mut table = Table {
                names,
                kinds,
                rows: vec![],
            };
            let mut too_many = false;
            result
                .for_each(|row: mysql_async::Row| {
                    if table.rows.len() == rows {
                        too_many = true;
                        return;
                    }
                    table.rows.push(
                        (0..row.len())
                            .map(|i| match row.as_ref(i) {
                                None | Some(mysql_async::Value::NULL) => None,
                                Some(mysql_async::Value::Bytes(b)) => {
                                    Some(String::from_utf8_lossy(b).into_owned())
                                }
                                Some(other) => {
                                    Some(other.as_sql(true).trim_matches('\'').to_owned())
                                }
                            })
                            .collect(),
                    );
                })
                .await
                .map_err(statement)?;
            if too_many {
                return Err(DbError::Rows(rows));
            }
            Ok(table)
        }
    }
}

mod tds {
    use super::{Database, DbError, Kind, Table, Target, statement};
    use async_trait::async_trait;
    use tiberius::{ColumnData, FromSqlOwned};
    use tokio_util::compat::{Compat, TokioAsyncWriteCompatExt};

    pub struct Session {
        client: tiberius::Client<Compat<tokio::net::TcpStream>>,
    }

    pub async fn open(t: &Target<'_>, user: &str, password: &str) -> Result<Session, DbError> {
        let mut config = tiberius::Config::new();
        config.host(t.host);
        config.port(t.port);
        config.database(t.database);
        config.application_name("kyubi-sql-in");
        config.authentication(tiberius::AuthMethod::sql_server(user, password));
        if t.tls {
            config.encryption(tiberius::EncryptionLevel::Required);
        } else {
            config.encryption(tiberius::EncryptionLevel::NotSupported);
        }
        let connect = async {
            let tcp = tokio::net::TcpStream::connect(config.get_addr())
                .await
                .map_err(|e| DbError::Connect(e.to_string()))?;
            tcp.set_nodelay(true)
                .map_err(|e| DbError::Connect(e.to_string()))?;
            tiberius::Client::connect(config, tcp.compat_write())
                .await
                .map_err(|e| DbError::Connect(e.to_string()))
        };
        let client = tokio::time::timeout(t.timeout, connect)
            .await
            .map_err(|_| DbError::Connect("no answer in time".into()))??;
        Ok(Session { client })
    }

    fn cell(data: ColumnData<'static>) -> (Kind, Option<String>) {
        let time = |text: Option<String>| (Kind::Time, text);
        match &data {
            ColumnData::Bit(v) => (Kind::Bool, v.map(|b| b.to_string())),
            ColumnData::U8(v) => (Kind::Int, v.map(|n| n.to_string())),
            ColumnData::I16(v) => (Kind::Int, v.map(|n| n.to_string())),
            ColumnData::I32(v) => (Kind::Int, v.map(|n| n.to_string())),
            ColumnData::I64(v) => (Kind::Int, v.map(|n| n.to_string())),
            ColumnData::F32(v) => (Kind::Float, v.map(|n| n.to_string())),
            ColumnData::F64(v) => (Kind::Float, v.map(|n| n.to_string())),
            ColumnData::Numeric(v) => (Kind::Number, v.map(|n| n.to_string())),
            ColumnData::String(v) => (Kind::Text, v.as_ref().map(|s| s.to_string())),
            ColumnData::Guid(v) => (Kind::Text, v.map(|g| g.to_string())),
            ColumnData::DateTimeOffset(_) => time(
                time::OffsetDateTime::from_sql_owned(data)
                    .ok()
                    .flatten()
                    .and_then(crate::dates::offset_text),
            ),
            ColumnData::Date(_) => time(
                time::Date::from_sql_owned(data)
                    .ok()
                    .flatten()
                    .and_then(crate::dates::date_text),
            ),
            ColumnData::DateTime(_) | ColumnData::SmallDateTime(_) | ColumnData::DateTime2(_) => {
                time(
                    time::PrimitiveDateTime::from_sql_owned(data)
                        .ok()
                        .flatten()
                        .and_then(crate::dates::datetime_text),
                )
            }
            _ => (Kind::Text, None),
        }
    }

    #[async_trait]
    impl Database for Session {
        async fn run(&mut self, sql: &str) -> Result<(), DbError> {
            self.client
                .simple_query(sql.to_owned())
                .await
                .map_err(statement)?
                .into_results()
                .await
                .map(drop)
                .map_err(statement)
        }
        async fn table(&mut self, sql: &str, rows: usize) -> Result<Table, DbError> {
            let found = self
                .client
                .simple_query(sql.to_owned())
                .await
                .map_err(statement)?
                .into_first_result()
                .await
                .map_err(statement)?;
            if found.len() > rows {
                return Err(DbError::Rows(rows));
            }
            let mut table = Table::default();
            for row in found {
                if table.names.is_empty() {
                    table.names = row.columns().iter().map(|c| c.name().to_owned()).collect();
                }
                let mut cells = vec![];
                let mut kinds = vec![];
                for data in row.into_iter() {
                    let (kind, text) = cell(data);
                    kinds.push(kind);
                    cells.push(text);
                }
                if table.kinds.is_empty() {
                    table.kinds = kinds;
                }
                table.rows.push(cells);
            }
            Ok(table)
        }
    }
    #[cfg(test)]
    #[allow(clippy::unwrap_used)]
    mod time_tests {
        use super::*;
        use tiberius::time as wire;
        #[test]
        fn decoded_cells_keep_fraction_groups_offsets_nulls_and_refusals() {
            let cases = [
                (ColumnData::Date(None), None),
                (
                    ColumnData::Date(Some(wire::Date::new(0))),
                    Some("0001-01-01"),
                ),
                (ColumnData::DateTime(None), None),
                (
                    ColumnData::DateTime(Some(wire::DateTime::new(0, 0))),
                    Some("1900-01-01 00:00:00"),
                ),
                (
                    ColumnData::DateTime(Some(wire::DateTime::new(0, 1))),
                    Some("1900-01-01 00:00:00.003333333"),
                ),
                (
                    ColumnData::SmallDateTime(Some(wire::SmallDateTime::new(0, 1439))),
                    Some("1900-01-01 23:59:00"),
                ),
                (
                    ColumnData::SmallDateTime(Some(wire::SmallDateTime::new(0, 1440))),
                    None,
                ),
                (
                    ColumnData::DateTime2(Some(wire::DateTime2::new(
                        wire::Date::new(0),
                        wire::Time::new(1, 3),
                    ))),
                    Some("0001-01-01 00:00:00.001"),
                ),
                (
                    ColumnData::DateTime2(Some(wire::DateTime2::new(
                        wire::Date::new(0),
                        wire::Time::new(1, 6),
                    ))),
                    Some("0001-01-01 00:00:00.000001"),
                ),
                (
                    ColumnData::DateTime2(Some(wire::DateTime2::new(
                        wire::Date::new(0),
                        wire::Time::new(1, 7),
                    ))),
                    Some("0001-01-01 00:00:00.000000100"),
                ),
                (
                    ColumnData::DateTimeOffset(Some(wire::DateTimeOffset::new(
                        wire::DateTime2::new(wire::Date::new(0), wire::Time::new(1_234_567, 7)),
                        330,
                    ))),
                    Some("0001-01-01 05:30:00.123456700+05:30"),
                ),
                (
                    ColumnData::DateTimeOffset(Some(wire::DateTimeOffset::new(
                        wire::DateTime2::new(wire::Date::new(0), wire::Time::new(1_234_567, 7)),
                        -30,
                    ))),
                    Some("0000-12-31 23:30:00.123456700-00:30"),
                ),
                (
                    ColumnData::DateTimeOffset(Some(wire::DateTimeOffset::new(
                        wire::DateTime2::new(wire::Date::new(0), wire::Time::new(0, 7)),
                        5000,
                    ))),
                    None,
                ),
            ];
            for (data, expected) in cases {
                let (kind, text) = cell(data);
                assert!(matches!(kind, Kind::Time));
                assert_eq!(text.as_deref(), expected);
            }
        }
    }
}
