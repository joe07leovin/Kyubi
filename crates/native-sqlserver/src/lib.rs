//! SQL Server TDS destination with serializable replay-key insertion.
use async_trait::async_trait;
use kyubi_adapter_contract::connection_setup::SetupDraft;
use kyubi_credentials::CredentialValues;
use kyubi_sink_process::Error;
use kyubi_sql_sink::{Connect, Driver, Param, Parameters, credential, failure};
use tokio_util::compat::{Compat, TokioAsyncWriteCompatExt};
pub static DOCUMENTS: kyubi_sql_sink::Documents<'static> = kyubi_sql_sink::Documents {
    sql: Some(include_str!(
        "../../../connectors/native-sqlserver/sql.toml"
    )),
    setup: include_str!("../../../connectors/native-sqlserver/setup.toml"),
    credentials: include_str!("../../../connectors/native-sqlserver/credentials.toml"),
    delivery: include_str!("../../../connectors/native-sqlserver/delivery.toml"),
    versions: include_str!("../../../connectors/native-sqlserver/versions.toml"),
    rating: include_str!("../../../connectors/native-sqlserver/rating.toml"),
    namespace: "sqlserver",
    describes: false,
    writes_lines: true,
};
pub fn manifest(
    path: String,
    hash: String,
    bytes: u64,
) -> Result<kyubi_adapter_contract::adapter::AdapterManifest, String> {
    let mut manifest = DOCUMENTS.manifest(path, hash, bytes)?;
    // The same capabilities as every SQL output on the shared runner: it describes its target
    // from its catalog, writes from its contract's lines, shows what it will send.
    kyubi_sql_sink::profile::declare(false, &DOCUMENTS, &mut manifest, false)?;
    Ok(manifest)
}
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
/// The server's own answer keeps its error number; profile data decides what it means.
fn answer(error: tiberius::error::Error) -> Error {
    match error {
        tiberius::error::Error::Server(token) => {
            kyubi_sql_sink::answered(token.code(), token.message())
        }
        error => failure(error),
    }
}
impl Sqlserver {
    async fn execute(&mut self, query: String) -> Result<(), Error> {
        self.client
            .simple_query(query)
            .await
            .map_err(answer)?
            .into_results()
            .await
            .map_err(answer)?;
        Ok(())
    }
}
/// One RPC parameter: exact text the server converts, or bytes for a bytes column.
enum Value {
    Text(Option<String>),
    Bytes(Vec<u8>),
}
impl tiberius::ToSql for Value {
    fn to_sql(&self) -> tiberius::ColumnData<'_> {
        match self {
            Self::Text(text) => text.to_sql(),
            Self::Bytes(bytes) => bytes.to_sql(),
        }
    }
}
/// Values travel as RPC parameters (@P1 …), as exact text the server converts; bytes as bytes.
fn values(params: &[Param]) -> Vec<Value> {
    params
        .iter()
        .map(|p| match p {
            Param::Null => Value::Text(None),
            Param::Bool(b) => Value::Text(Some(if *b { "1" } else { "0" }.into())),
            Param::Bytes(b) => Value::Bytes(b.clone()),
            other => Value::Text(other.text()),
        })
        .collect()
}
#[async_trait]
impl Parameters for Sqlserver {
    async fn execute_bound(&mut self, sql: &str, params: &[Param]) -> Result<(), Error> {
        let values = values(params);
        let values: Vec<&dyn tiberius::ToSql> =
            values.iter().map(|v| v as &dyn tiberius::ToSql).collect();
        self.client
            .execute(sql, &values)
            .await
            .map(|_| ())
            .map_err(answer)
    }
    async fn query_bound(&mut self, sql: &str, params: &[Param]) -> Result<Option<String>, Error> {
        let values = values(params);
        let values: Vec<&dyn tiberius::ToSql> =
            values.iter().map(|v| v as &dyn tiberius::ToSql).collect();
        let row = self
            .client
            .query(sql, &values)
            .await
            .map_err(answer)?
            .into_row()
            .await
            .map_err(answer)?;
        Ok(row.and_then(|r| r.get::<&str, _>(0).map(str::to_owned)))
    }
}
#[async_trait]
impl Driver for Sqlserver {
    fn parameters(&mut self) -> Option<&mut dyn Parameters> {
        Some(self)
    }
    async fn statement(&mut self, sql: &str) -> Result<(), Error> {
        self.execute(sql.into()).await
    }
    async fn scalar(&mut self, sql: &str) -> Result<Option<String>, Error> {
        let row = self
            .client
            .simple_query(sql)
            .await
            .map_err(answer)?
            .into_row()
            .await
            .map_err(answer)?;
        Ok(row.and_then(|r| r.get::<&str, _>(0).map(str::to_owned)))
    }
}
