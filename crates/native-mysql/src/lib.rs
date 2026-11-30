//! MySQL sealed-row destination using a transaction and a composite replay key.
use async_trait::async_trait;
use kyubi_adapter_contract::connection_setup::SetupDraft;
use kyubi_credentials::CredentialValues;
use kyubi_sink_process::Error;
use kyubi_sql_sink::{Connect, Driver, Param, Parameters, credential, failure};
use mysql_async::prelude::Queryable;
/// Package-owned contract documents.
pub static DOCUMENTS: kyubi_sql_sink::Documents<'static> = kyubi_sql_sink::Documents {
    sql: Some(include_str!("../../../connectors/native-mysql/sql.toml")),
    setup: include_str!("../../../connectors/native-mysql/setup.toml"),
    credentials: include_str!("../../../connectors/native-mysql/credentials.toml"),
    delivery: include_str!("../../../connectors/native-mysql/delivery.toml"),
    versions: include_str!("../../../connectors/native-mysql/versions.toml"),
    rating: include_str!("../../../connectors/native-mysql/rating.toml"),
    namespace: "mysql",
    describes: false,
    writes_lines: true,
};
/// Exact native inventory.
pub fn manifest(
    path: String,
    hash: String,
    bytes: u64,
) -> Result<kyubi_adapter_contract::adapter::AdapterManifest, String> {
    DOCUMENTS.manifest(path, hash, bytes)
}
/// Owned authenticated database session.
pub struct Mysql {
    connection: mysql_async::Conn,
}
#[async_trait]
impl Connect for Mysql {
    async fn connect(s: &SetupDraft, c: &CredentialValues) -> Result<(Self, String), Error> {
        Self::open_session(s, c, None).await
    }
    async fn connect_profile(
        s: &SetupDraft,
        c: &CredentialValues,
        plan: &kyubi_sql_sink::profile::SqlPlan,
    ) -> Result<(Self, String), Error> {
        Self::open_session(s, c, Some(&plan.version_query)).await
    }
}
impl Mysql {
    async fn open_session(
        s: &SetupDraft,
        c: &CredentialValues,
        query: Option<&str>,
    ) -> Result<(Self, String), Error> {
        let mut opts = mysql_async::OptsBuilder::default()
            .ip_or_hostname(&s.values["host"])
            .tcp_port(s.values["port"].parse().map_err(failure)?)
            .db_name(Some(&s.values["database"]))
            .user(Some(credential(c, "username")?))
            .pass(Some(credential(c, "password")?));
        // Anything but the two declared choices is refused, never read as "no TLS".
        match s.values["tls"].as_str() {
            "required" => opts = opts.ssl_opts(Some(mysql_async::SslOpts::default())),
            "disabled" => {}
            _ => return Err(Error::Protocol),
        }
        let mut connection = mysql_async::Conn::new(opts).await.map_err(failure)?;
        let version: Option<String> = connection
            .query_first(query.unwrap_or("SELECT VERSION()"))
            .await
            .map_err(failure)?;
        let version = version.ok_or(Error::Protocol)?;
        let version = if query.is_some() {
            version
        } else {
            version.split('-').next().ok_or(Error::Protocol)?.to_owned()
        };
        Ok((Self { connection }, version))
    }
}
/// The server's own answer keeps its error number; profile data decides what it means.
fn answer(error: mysql_async::Error) -> Error {
    match error {
        mysql_async::Error::Server(server) => kyubi_sql_sink::answered(server.code, server.message),
        error => failure(error),
    }
}
/// Values travel as parameters of a prepared statement, as exact text the server converts.
fn values(params: &[Param]) -> mysql_async::Params {
    if params.is_empty() {
        return mysql_async::Params::Empty;
    }
    mysql_async::Params::Positional(
        params
            .iter()
            .map(|p| match p {
                Param::Null => mysql_async::Value::NULL,
                Param::Bool(b) => mysql_async::Value::Bytes(if *b { b"1" } else { b"0" }.to_vec()),
                // A bytes column takes the bytes as they are.
                Param::Bytes(b) => mysql_async::Value::Bytes(b.clone()),
                other => mysql_async::Value::Bytes(other.text().unwrap_or_default().into_bytes()),
            })
            .collect(),
    )
}
#[async_trait]
impl Parameters for Mysql {
    async fn execute_bound(&mut self, sql: &str, params: &[Param]) -> Result<(), Error> {
        self.connection
            .exec_drop(sql, values(params))
            .await
            .map_err(answer)
    }
    async fn query_bound(&mut self, sql: &str, params: &[Param]) -> Result<Option<String>, Error> {
        self.connection
            .exec_first(sql, values(params))
            .await
            .map_err(answer)
    }
}
#[async_trait]
impl Driver for Mysql {
    fn parameters(&mut self) -> Option<&mut dyn Parameters> {
        Some(self)
    }
    async fn statement(&mut self, sql: &str) -> Result<(), Error> {
        self.connection.query_drop(sql).await.map_err(answer)
    }
    async fn scalar(&mut self, sql: &str) -> Result<Option<String>, Error> {
        self.connection.query_first(sql).await.map_err(answer)
    }
}
