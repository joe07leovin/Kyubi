//! PostgreSQL sealed-row destination with a data-defined SQL profile port.
use async_trait::async_trait;
use kyubi_core::{connection_setup::SetupDraft, credentials::CredentialValues};
use kyubi_sink_process::Error;
use kyubi_sql_sink::{Connect, Database, credential, failure};
/// Package documents, independent of the engine.
pub static DOCUMENTS: kyubi_sql_sink::Documents<'static> = kyubi_sql_sink::Documents {
    sql: Some(include_str!("../../../connectors/native-postgres/sql.toml")),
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
}
impl Drop for Postgres {
    fn drop(&mut self) {
        self.task.abort();
    }
}
#[async_trait]
impl Connect for Postgres {
    async fn connect(s: &SetupDraft, c: &CredentialValues) -> Result<(Self, String), Error> {
        Self::open_session(s, c, None).await
    }
    async fn connect_profile(
        s: &SetupDraft,
        c: &CredentialValues,
        plan: &kyubi_sql_sink::profile::SqlPlan,
    ) -> Result<(Self, String), Error> {
        if plan.http.is_some() {
            return Err(Error::Protocol);
        }
        Self::open_session(s, c, Some(&plan.version_query)).await
    }
}
impl Postgres {
    async fn open_session(
        s: &SetupDraft,
        c: &CredentialValues,
        query: Option<&str>,
    ) -> Result<(Self, String), Error> {
        let mut config = tokio_postgres::Config::new();
        config
            .host(&s.values["host"])
            .port(s.values["port"].parse().map_err(failure)?)
            .dbname(&s.values["database"])
            .user(credential(c, "username")?)
            .password(credential(c, "password")?);
        config.connect_timeout(std::time::Duration::from_millis(
            DOCUMENTS.delivery().map_err(failure)?.ack_timeout_ms.get(),
        ));
        // Anything but the two declared choices is refused, never read as "no TLS".
        if !matches!(s.values["tls"].as_str(), "required" | "disabled") {
            return Err(Error::Protocol);
        }
        let (client, task) = if s.values["tls"] == "required" {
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
            .simple_query(query.unwrap_or("SHOW server_version"))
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
            .to_owned();
        let version = if query.is_some() {
            version
        } else {
            version
                .split_whitespace()
                .next()
                .ok_or(Error::Protocol)?
                .to_owned()
        };
        Ok((Self { client, task }, version))
    }
}
#[async_trait]
impl Database for Postgres {
    async fn statement(&mut self, sql: &str) -> Result<(), Error> {
        self.client.batch_execute(sql).await.map_err(failure)
    }
    async fn scalar(&mut self, sql: &str) -> Result<Option<String>, Error> {
        let rows = self.client.simple_query(sql).await.map_err(failure)?;
        Ok(rows.iter().find_map(|r| {
            if let tokio_postgres::SimpleQueryMessage::Row(r) = r {
                r.get(0).map(str::to_owned)
            } else {
                None
            }
        }))
    }
}

#[async_trait]
impl kyubi_sql_sink::poll::PollDatabase for Postgres {
    async fn select(&mut self, query: &str) -> Result<Vec<Vec<Option<String>>>, Error> {
        self.client
            .simple_query(query)
            .await
            .map_err(failure)?
            .into_iter()
            .filter_map(|row| {
                if let tokio_postgres::SimpleQueryMessage::Row(row) = row {
                    Some(
                        (0..row.len())
                            .map(|i| row.get(i).map(str::to_owned))
                            .collect(),
                    )
                } else {
                    None
                }
            })
            .map(Ok)
            .collect()
    }
}
