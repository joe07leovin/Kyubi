//! SQL Server TDS destination with serializable replay-key insertion.
use async_trait::async_trait;
use kyubi_core::{connection_setup::SetupDraft, credentials::CredentialValues};
use kyubi_sink_process::Error;
use kyubi_sql_sink::{Connect, Database, credential, failure};
use tokio_util::compat::{Compat, TokioAsyncWriteCompatExt};
/// Reviewed package metadata.
pub static DOCUMENTS: kyubi_sql_sink::Documents<'static> = kyubi_sql_sink::Documents {
    sql: Some(include_str!(
        "../../../connectors/native-sqlserver/sql.toml"
    )),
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
}
#[async_trait]
impl Connect for Sqlserver {
    async fn connect(s: &SetupDraft, c: &CredentialValues) -> Result<(Self, String), Error> {
        let plan: kyubi_sql_sink::profile::SqlPlan = DOCUMENTS
            .sql_plan()
            .map_err(failure)?
            .ok_or(Error::Protocol)?;
        Self::open_session(s, c, &plan.version_query).await
    }
    async fn connect_profile(
        s: &SetupDraft,
        c: &CredentialValues,
        plan: &kyubi_sql_sink::profile::SqlPlan,
    ) -> Result<(Self, String), Error> {
        Self::open_session(s, c, &plan.version_query).await
    }
}
impl Sqlserver {
    async fn open_session(
        s: &SetupDraft,
        c: &CredentialValues,
        query: &str,
    ) -> Result<(Self, String), Error> {
        let mut config = tiberius::Config::new();
        config.host(&s.values["host"]);
        config.port(s.values["port"].parse().map_err(failure)?);
        config.database(&s.values["database"]);
        config.authentication(tiberius::AuthMethod::sql_server(
            credential(c, "username")?,
            credential(c, "password")?,
        ));
        // Anything but the two declared choices is refused, never read as "no TLS".
        if !matches!(s.values["tls"].as_str(), "required" | "disabled") {
            return Err(Error::Protocol);
        }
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
            .simple_query(query)
            .await
            .map_err(failure)?
            .into_row()
            .await
            .map_err(failure)?
            .ok_or(Error::Protocol)?;
        let version = row.get::<&str, _>(0).ok_or(Error::Protocol)?.to_owned();
        Ok((Self { client }, version))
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
    async fn statement(&mut self, sql: &str) -> Result<(), Error> {
        self.execute(sql.into()).await
    }
    async fn scalar(&mut self, sql: &str) -> Result<Option<String>, Error> {
        let row = self
            .client
            .simple_query(sql)
            .await
            .map_err(failure)?
            .into_row()
            .await
            .map_err(failure)?;
        Ok(row.and_then(|r| r.get::<&str, _>(0).map(str::to_owned)))
    }
}

#[async_trait]
impl kyubi_sql_sink::poll::PollDatabase for Sqlserver {
    async fn select(&mut self, query: &str) -> Result<Vec<Vec<Option<String>>>, Error> {
        let rows = self
            .client
            .simple_query(query)
            .await
            .map_err(failure)?
            .into_first_result()
            .await
            .map_err(failure)?;
        Ok(rows
            .into_iter()
            .map(|row| {
                (0..row.columns().len())
                    .map(|i| row.get::<&str, _>(i).map(str::to_owned))
                    .collect()
            })
            .collect())
    }
}
