//! MySQL sealed-row destination using a transaction and a composite replay key.
use async_trait::async_trait;
use kyubi_core::{connection_setup::SetupDraft, credentials::CredentialValues};
use kyubi_sink_process::Error;
use kyubi_sql_sink::{Connect, Database, Row, credential, failure};
use mysql_async::prelude::Queryable;
/// Package-owned contract documents.
pub static DOCUMENTS: kyubi_sql_sink::Documents = kyubi_sql_sink::Documents {
    setup: include_str!("../../../connectors/native-mysql/setup.toml"),
    delivery: include_str!("../../../connectors/native-mysql/delivery.toml"),
    versions: include_str!("../../../connectors/native-mysql/versions.toml"),
    rating: include_str!("../../../connectors/native-mysql/rating.toml"),
    namespace: "mysql",
};
/// Exact native inventory.
pub fn manifest(
    path: String,
    hash: String,
    bytes: u64,
) -> Result<kyubi_core::adapter::AdapterManifest, String> {
    DOCUMENTS.manifest(path, hash, bytes)
}
/// Owned authenticated database session.
pub struct Mysql {
    connection: mysql_async::Conn,
    table: String,
}
#[async_trait]
impl Connect for Mysql {
    async fn connect(s: &SetupDraft, c: &CredentialValues) -> Result<(Self, String), Error> {
        let mut opts = mysql_async::OptsBuilder::default()
            .ip_or_hostname(&s.values["host"])
            .tcp_port(s.values["port"].parse().map_err(failure)?)
            .db_name(Some(&s.values["database"]))
            .user(Some(credential(c, "username")?))
            .pass(Some(credential(c, "password")?));
        if s.values["tls"] == "required" {
            opts = opts.ssl_opts(Some(mysql_async::SslOpts::default()));
        }
        let mut connection = mysql_async::Conn::new(opts).await.map_err(failure)?;
        let version: Option<String> = connection
            .query_first("SELECT VERSION()")
            .await
            .map_err(failure)?;
        let version = version
            .ok_or(Error::Protocol)?
            .split('-')
            .next()
            .ok_or(Error::Protocol)?
            .to_owned();
        Ok((
            Self {
                connection,
                table: kyubi_sql_sink::table(&s.values["table"])?.into(),
            },
            version,
        ))
    }
}
#[async_trait]
impl Database for Mysql {
    async fn prepare(&mut self) -> Result<(), Error> {
        self.connection
            .query_drop("SET SESSION sql_mode=CONCAT(@@sql_mode,',NO_BACKSLASH_ESCAPES')")
            .await
            .map_err(failure)?;
        self.connection.query_drop(format!("CREATE TABLE IF NOT EXISTS {} (log_id VARCHAR(128) CHARACTER SET ascii COLLATE ascii_bin NOT NULL, position VARCHAR(20) CHARACTER SET ascii COLLATE ascii_bin NOT NULL, evidence LONGTEXT CHARACTER SET ascii COLLATE ascii_bin NOT NULL, PRIMARY KEY(log_id,position)) ENGINE=InnoDB",self.table)).await.map_err(failure)?;
        let table = format!("{}_readings", self.table);
        kyubi_sql_sink::table(&table)?;
        self.connection.query_drop(format!("CREATE TABLE IF NOT EXISTS {} (log_id VARCHAR(128) NOT NULL, position VARCHAR(20) NOT NULL, kind INT NOT NULL, source_time_ms BIGINT NULL, observed_time_ms BIGINT NULL, device VARCHAR(256) NULL, point VARCHAR(4096) NULL, value_type VARCHAR(64) NULL, value_i64 BIGINT NULL, value_u64 DECIMAL(20,0) NULL, value_f64 DOUBLE NULL, value_bool INT NULL, value_text LONGTEXT NULL, quality INT NULL, native_status BIGINT NULL, PRIMARY KEY(log_id,position))",table)).await.map_err(failure)
    }
    async fn begin(&mut self) -> Result<(), Error> {
        self.connection
            .query_drop("START TRANSACTION")
            .await
            .map_err(failure)
    }
    async fn put(&mut self, r: &Row) -> Result<(), Error> {
        self.connection.query_drop(format!("INSERT INTO {} (log_id,position,evidence) VALUES ('{}','{}','{}') ON DUPLICATE KEY UPDATE log_id=log_id",self.table,r.log,r.position,r.evidence)).await.map_err(failure)?;
        let found: Option<String> = self
            .connection
            .query_first(format!(
                "SELECT evidence FROM {} WHERE log_id='{}' AND position='{}'",
                self.table, r.log, r.position
            ))
            .await
            .map_err(failure)?;
        if found.as_deref() != Some(r.evidence.as_str()) {
            return Err(Error::Protocol);
        }
        let table = format!("{}_readings", self.table);
        self.connection.query_drop(format!("INSERT INTO {} (log_id,position,{}) VALUES ('{}','{}',{}) ON DUPLICATE KEY UPDATE log_id=log_id",table,kyubi_sql_sink::readable::COLUMNS,r.log,r.position,r.readable.sql_values())).await.map_err(failure)?;
        Ok(())
    }
    async fn commit(&mut self) -> Result<(), Error> {
        self.connection.query_drop("COMMIT").await.map_err(failure)
    }
    async fn rollback(&mut self) {
        let _ = self.connection.query_drop("ROLLBACK").await;
    }
}

#[async_trait]
impl kyubi_sql_sink::poll::PollDatabase for Mysql {
    async fn poll(
        &mut self,
        after: u64,
        limit: usize,
    ) -> Result<Vec<kyubi_sql_sink::poll::PollRow>, Error> {
        let query = format!(
            "SELECT CAST(id AS CHAR), value, CAST(source_time_ms AS CHAR) FROM {} WHERE id > {after} ORDER BY id LIMIT {limit}",
            self.table
        );
        let rows: Vec<(String, String, Option<String>)> =
            self.connection.query(query).await.map_err(failure)?;
        rows.into_iter()
            .map(|(key, value, time)| {
                Ok(kyubi_sql_sink::poll::PollRow {
                    key: key.parse().map_err(failure)?,
                    value,
                    source_time_ms: time.map(|t| t.parse()).transpose().map_err(failure)?,
                })
            })
            .collect()
    }
}
