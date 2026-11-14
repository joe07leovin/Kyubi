//! MySQL sealed-row destination using a transaction and a composite replay key.
use async_trait::async_trait;
use kyubi_core::{connection_setup::SetupDraft, credentials::CredentialValues};
use kyubi_sink_process::Error;
use kyubi_sql_sink::{Connect, Database, credential, failure};
use mysql_async::prelude::Queryable;
/// Package-owned contract documents.
pub static DOCUMENTS: kyubi_sql_sink::Documents<'static> = kyubi_sql_sink::Documents {
    sql: Some(include_str!("../../../connectors/native-mysql/sql.toml")),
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
        if plan.http.is_some() {
            return Err(Error::Protocol);
        }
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
#[async_trait]
impl Database for Mysql {
    async fn statement(&mut self, sql: &str) -> Result<(), Error> {
        self.connection.query_drop(sql).await.map_err(failure)
    }
    async fn scalar(&mut self, sql: &str) -> Result<Option<String>, Error> {
        self.connection.query_first(sql).await.map_err(failure)
    }
}

#[async_trait]
impl kyubi_sql_sink::poll::PollDatabase for Mysql {
    async fn select(&mut self, query: &str) -> Result<Vec<Vec<Option<String>>>, Error> {
        let rows: Vec<mysql_async::Row> = self.connection.query(query).await.map_err(failure)?;
        rows.into_iter()
            .map(|row| {
                (0..row.len())
                    .map(|i| {
                        row.get_opt::<Option<String>, _>(i)
                            .ok_or(Error::Protocol)?
                            .map_err(failure)
                    })
                    .collect()
            })
            .collect()
    }
}
