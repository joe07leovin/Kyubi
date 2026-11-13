//! PostgreSQL sealed-row destination. TimescaleDB uses the same ordinary-table shape.
use async_trait::async_trait;
use kyubi_core::{connection_setup::SetupDraft, credentials::CredentialValues};
use kyubi_sink_process::Error;
use kyubi_sql_sink::{Connect, Database, Row, credential, failure};
/// Package documents, independent of the engine.
pub static DOCUMENTS: kyubi_sql_sink::Documents = kyubi_sql_sink::Documents {
    setup: include_str!("../../../connectors/native-postgres/setup.toml"),
    delivery: include_str!("../../../connectors/native-postgres/delivery.toml"),
    versions: include_str!("../../../connectors/native-postgres/versions.toml"),
    rating: include_str!("../../../connectors/native-postgres/rating.toml"),
    namespace: "postgres",
};
/// Exact immutable package inventory.
pub fn manifest(
    path: String,
    hash: String,
    bytes: u64,
) -> Result<kyubi_core::adapter::AdapterManifest, String> {
    DOCUMENTS.manifest(path, hash, bytes)
}
/// One owned PostgreSQL client; transport ends when dropped.
pub struct Postgres {
    client: tokio_postgres::Client,
    task: tokio::task::JoinHandle<()>,
    table: String,
}
impl Drop for Postgres {
    fn drop(&mut self) {
        self.task.abort();
    }
}
#[async_trait]
impl Connect for Postgres {
    async fn connect(
        settings: &SetupDraft,
        credentials: &CredentialValues,
    ) -> Result<(Self, String), Error> {
        let mut config = tokio_postgres::Config::new();
        config
            .host(&settings.values["host"])
            .port(settings.values["port"].parse().map_err(failure)?)
            .dbname(&settings.values["database"])
            .user(credential(credentials, "username")?)
            .password(credential(credentials, "password")?);
        config.connect_timeout(std::time::Duration::from_millis(
            DOCUMENTS.delivery().map_err(failure)?.ack_timeout_ms.get(),
        ));
        let (client, task) = if settings.values["tls"] == "required" {
            config.ssl_mode(tokio_postgres::config::SslMode::Require);
            let tls = native_tls::TlsConnector::new().map_err(failure)?;
            let (client, connection) = config
                .connect(postgres_native_tls::MakeTlsConnector::new(tls))
                .await
                .map_err(failure)?;
            (
                client,
                tokio::spawn(async move {
                    let _ = connection.await;
                }),
            )
        } else {
            config.ssl_mode(tokio_postgres::config::SslMode::Disable);
            let (client, connection) = config
                .connect(tokio_postgres::NoTls)
                .await
                .map_err(failure)?;
            (
                client,
                tokio::spawn(async move {
                    let _ = connection.await;
                }),
            )
        };
        let row = client
            .simple_query("SHOW server_version")
            .await
            .map_err(failure)?;
        let version = row
            .iter()
            .find_map(|r| {
                if let tokio_postgres::SimpleQueryMessage::Row(r) = r {
                    r.get(0)
                } else {
                    None
                }
            })
            .ok_or(Error::Protocol)?
            .split_whitespace()
            .next()
            .ok_or(Error::Protocol)?
            .to_owned();
        Ok((
            Self {
                client,
                task,
                table: kyubi_sql_sink::table(&settings.values["table"])?.into(),
            },
            version,
        ))
    }
}
#[async_trait]
impl Database for Postgres {
    async fn prepare(&mut self) -> Result<(), Error> {
        self.client.batch_execute(&format!("CREATE TABLE IF NOT EXISTS {} (log_id VARCHAR(128) NOT NULL, position VARCHAR(20) NOT NULL, evidence TEXT NOT NULL, PRIMARY KEY(log_id,position))",self.table)).await.map_err(failure)?;
        let table = format!("{}_readings", self.table);
        kyubi_sql_sink::table(&table)?;
        self.client.batch_execute(&format!("CREATE TABLE IF NOT EXISTS {} (log_id VARCHAR(128) NOT NULL, position VARCHAR(20) NOT NULL, kind INT NOT NULL, source_time_ms BIGINT NULL, observed_time_ms BIGINT NULL, device VARCHAR(256) NULL, point VARCHAR(4096) NULL, value_type VARCHAR(64) NULL, value_i64 BIGINT NULL, value_u64 DECIMAL(20,0) NULL, value_f64 DOUBLE PRECISION NULL, value_bool INT NULL, value_text TEXT NULL, quality INT NULL, native_status BIGINT NULL, PRIMARY KEY(log_id,position))",table)).await.map_err(failure)
    }
    async fn begin(&mut self) -> Result<(), Error> {
        self.client.batch_execute("BEGIN").await.map_err(failure)
    }
    async fn put(&mut self, r: &Row) -> Result<(), Error> {
        self.client.batch_execute(&format!("INSERT INTO {} (log_id,position,evidence) VALUES ('{}','{}','{}') ON CONFLICT (log_id,position) DO NOTHING",self.table,r.log,r.position,r.evidence)).await.map_err(failure)?;
        let rows = self
            .client
            .simple_query(&format!(
                "SELECT evidence FROM {} WHERE log_id='{}' AND position='{}'",
                self.table, r.log, r.position
            ))
            .await
            .map_err(failure)?;
        let found = rows.iter().find_map(|r| {
            if let tokio_postgres::SimpleQueryMessage::Row(r) = r {
                r.get(0)
            } else {
                None
            }
        });
        if found != Some(r.evidence.as_str()) {
            return Err(Error::Protocol);
        }
        let table = format!("{}_readings", self.table);
        self.client.batch_execute(&format!("INSERT INTO {} (log_id,position,{}) VALUES ('{}','{}',{}) ON CONFLICT (log_id,position) DO NOTHING",table,kyubi_sql_sink::readable::COLUMNS,r.log,r.position,r.readable.sql_values())).await.map_err(failure)?;
        Ok(())
    }
    async fn commit(&mut self) -> Result<(), Error> {
        self.client.batch_execute("COMMIT").await.map_err(failure)
    }
    async fn rollback(&mut self) {
        let _ = self.client.batch_execute("ROLLBACK").await;
    }
}

#[async_trait]
impl kyubi_sql_sink::poll::PollDatabase for Postgres {
    async fn poll(
        &mut self,
        after: u64,
        limit: usize,
    ) -> Result<Vec<kyubi_sql_sink::poll::PollRow>, Error> {
        let query = format!(
            "SELECT CAST(id AS VARCHAR(20)) AS source_key, value, CAST(source_time_ms AS VARCHAR(20)) FROM {} WHERE id > {after} ORDER BY id LIMIT {limit}",
            self.table
        );
        self.client
            .simple_query(&query)
            .await
            .map_err(failure)?
            .into_iter()
            .filter_map(|row| {
                if let tokio_postgres::SimpleQueryMessage::Row(row) = row {
                    Some(row)
                } else {
                    None
                }
            })
            .map(|row| {
                Ok(kyubi_sql_sink::poll::PollRow {
                    key: row
                        .get(0)
                        .ok_or(Error::Protocol)?
                        .parse()
                        .map_err(failure)?,
                    value: row.get(1).ok_or(Error::Protocol)?.into(),
                    source_time_ms: row.get(2).map(str::parse).transpose().map_err(failure)?,
                })
            })
            .collect()
    }
}
