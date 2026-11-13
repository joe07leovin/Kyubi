//! SQL Server TDS destination with serializable replay-key insertion.
use async_trait::async_trait;
use kyubi_core::{connection_setup::SetupDraft, credentials::CredentialValues};
use kyubi_sink_process::Error;
use kyubi_sql_sink::{Connect, Database, Row, credential, failure};
use tokio_util::compat::{Compat, TokioAsyncWriteCompatExt};
/// Reviewed package metadata.
pub static DOCUMENTS: kyubi_sql_sink::Documents = kyubi_sql_sink::Documents {
    setup: include_str!("../../../connectors/native-sqlserver/setup.toml"),
    delivery: include_str!("../../../connectors/native-sqlserver/delivery.toml"),
    versions: include_str!("../../../connectors/native-sqlserver/versions.toml"),
    rating: include_str!("../../../connectors/native-sqlserver/rating.toml"),
    namespace: "sqlserver",
};
/// Exact native inventory.
pub fn manifest(
    path: String,
    hash: String,
    bytes: u64,
) -> Result<kyubi_core::adapter::AdapterManifest, String> {
    DOCUMENTS.manifest(path, hash, bytes)
}
/// One authenticated TDS connection.
pub struct Sqlserver {
    client: tiberius::Client<Compat<tokio::net::TcpStream>>,
    table: String,
}
#[async_trait]
impl Connect for Sqlserver {
    async fn connect(s: &SetupDraft, c: &CredentialValues) -> Result<(Self, String), Error> {
        let mut config = tiberius::Config::new();
        config.host(&s.values["host"]);
        config.port(s.values["port"].parse().map_err(failure)?);
        config.database(&s.values["database"]);
        config.authentication(tiberius::AuthMethod::sql_server(
            credential(c, "username")?,
            credential(c, "password")?,
        ));
        config.encryption(if s.values["tls"] == "required" {
            tiberius::EncryptionLevel::Required
        } else {
            tiberius::EncryptionLevel::NotSupported
        });
        let socket = tokio::net::TcpStream::connect(config.get_addr())
            .await
            .map_err(failure)?;
        socket.set_nodelay(true).map_err(failure)?;
        let mut client = tiberius::Client::connect(config, socket.compat_write())
            .await
            .map_err(failure)?;
        let row = client
            .simple_query("SELECT CAST(SERVERPROPERTY('ProductVersion') AS VARCHAR(128))")
            .await
            .map_err(failure)?
            .into_row()
            .await
            .map_err(failure)?
            .ok_or(Error::Protocol)?;
        let version = row.get::<&str, _>(0).ok_or(Error::Protocol)?.to_owned();
        Ok((
            Self {
                client,
                table: kyubi_sql_sink::table(&s.values["table"])?.into(),
            },
            version,
        ))
    }
}
impl Sqlserver {
    async fn execute(&mut self, query: String) -> Result<(), Error> {
        self.client
            .simple_query(query)
            .await
            .map_err(failure)?
            .into_results()
            .await
            .map_err(failure)?;
        Ok(())
    }
}
#[async_trait]
impl Database for Sqlserver {
    async fn prepare(&mut self) -> Result<(), Error> {
        self.execute(format!("IF OBJECT_ID(N'{}', N'U') IS NULL CREATE TABLE {} (log_id VARCHAR(128) COLLATE Latin1_General_100_BIN2 NOT NULL, position VARCHAR(20) COLLATE Latin1_General_100_BIN2 NOT NULL, evidence VARCHAR(MAX) COLLATE Latin1_General_100_BIN2 NOT NULL, PRIMARY KEY(log_id,position))",self.table,self.table)).await?;
        let table = format!("{}_readings", self.table);
        kyubi_sql_sink::table(&table)?;
        self.execute(format!("IF OBJECT_ID(N'{}', N'U') IS NULL CREATE TABLE {} (log_id VARCHAR(128) NOT NULL, position VARCHAR(20) NOT NULL, kind INT NOT NULL, source_time_ms BIGINT NULL, observed_time_ms BIGINT NULL, device NVARCHAR(256) NULL, point NVARCHAR(MAX) NULL, value_type VARCHAR(64) NULL, value_i64 BIGINT NULL, value_u64 DECIMAL(20,0) NULL, value_f64 FLOAT NULL, value_bool INT NULL, value_text NVARCHAR(MAX) NULL, quality INT NULL, native_status BIGINT NULL, PRIMARY KEY(log_id,position))",table,table)).await
    }
    async fn begin(&mut self) -> Result<(), Error> {
        self.execute("SET XACT_ABORT ON; BEGIN TRANSACTION".into())
            .await
    }
    async fn put(&mut self, r: &Row) -> Result<(), Error> {
        self.execute(format!("IF NOT EXISTS (SELECT 1 FROM {} WITH (UPDLOCK,HOLDLOCK) WHERE log_id='{}' AND position='{}') INSERT INTO {} (log_id,position,evidence) VALUES ('{}','{}','{}')",self.table,r.log,r.position,self.table,r.log,r.position,r.evidence)).await?;
        let row = self
            .client
            .simple_query(format!(
                "SELECT evidence FROM {} WHERE log_id='{}' AND position='{}'",
                self.table, r.log, r.position
            ))
            .await
            .map_err(failure)?
            .into_row()
            .await
            .map_err(failure)?
            .ok_or(Error::Protocol)?;
        if row.get::<&str, _>(0) != Some(r.evidence.as_str()) {
            return Err(Error::Protocol);
        }
        let table = format!("{}_readings", self.table);
        self.execute(format!("IF NOT EXISTS (SELECT 1 FROM {} WITH (UPDLOCK,HOLDLOCK) WHERE log_id='{}' AND position='{}') INSERT INTO {} (log_id,position,{}) VALUES ('{}','{}',{})",table,r.log,r.position,table,kyubi_sql_sink::readable::COLUMNS,r.log,r.position,r.readable.sql_values_prefixed("N"))).await?;
        Ok(())
    }
    async fn commit(&mut self) -> Result<(), Error> {
        self.execute("COMMIT TRANSACTION".into()).await
    }
    async fn rollback(&mut self) {
        let _ = self
            .execute("IF @@TRANCOUNT > 0 ROLLBACK TRANSACTION".into())
            .await;
    }
}

#[async_trait]
impl kyubi_sql_sink::poll::PollDatabase for Sqlserver {
    async fn poll(
        &mut self,
        after: u64,
        limit: usize,
    ) -> Result<Vec<kyubi_sql_sink::poll::PollRow>, Error> {
        let query = format!(
            "SELECT TOP ({limit}) CAST(id AS VARCHAR(20)), value, CAST(source_time_ms AS VARCHAR(20)) FROM {} WHERE id > {after} ORDER BY id",
            self.table
        );
        let rows = self
            .client
            .simple_query(query)
            .await
            .map_err(failure)?
            .into_first_result()
            .await
            .map_err(failure)?;
        rows.into_iter()
            .map(|row| {
                Ok(kyubi_sql_sink::poll::PollRow {
                    key: row
                        .get::<&str, _>(0)
                        .ok_or(Error::Protocol)?
                        .parse()
                        .map_err(failure)?,
                    value: row.get::<&str, _>(1).ok_or(Error::Protocol)?.into(),
                    source_time_ms: row
                        .get::<&str, _>(2)
                        .map(str::parse)
                        .transpose()
                        .map_err(failure)?,
                })
            })
            .collect()
    }
}
