//! Generic SQL-over-HTTP choice. SQL, version and row settings belong to profile data.
use async_trait::async_trait;
use kyubi_core::{connection_setup::SetupDraft, credentials::CredentialValues};
use kyubi_sink_process::Error;
use kyubi_sql_sink::{
    Connect, Database, Row, credential, failure,
    profile::{HttpPlan, SqlPlan},
};
use std::collections::BTreeMap;
/// One owned HTTP session with an explicit body and confirmation budget.
pub struct HttpDatabase {
    client: reqwest::Client,
    endpoint: reqwest::Url,
    settings: SetupDraft,
    credentials: CredentialValues,
    http: HttpPlan,
    plan: SqlPlan,
    layout: kyubi_sql_sink::layout::Layout,
}
impl HttpDatabase {
    async fn request(&self, sql: &str, row: Option<&Row>) -> Result<String, Error> {
        let mut parameters = self.settings.values.clone();
        if let Some(row) = row {
            parameters.extend(kyubi_sql_sink::profile::row_bindings(
                row,
                &self.settings.values["table"],
                &self.plan,
                &self.layout,
            )?);
        }
        let mut query: BTreeMap<String, String> = self
            .http
            .parameters
            .iter()
            .map(|(k, v)| Ok((k.clone(), kyubi_sql_sink::profile::render(v, &parameters)?)))
            .collect::<Result<_, Error>>()?;
        if row.is_some() {
            for (k, v) in &self.http.row_parameters {
                query.insert(k.clone(), kyubi_sql_sink::profile::render(v, &parameters)?);
            }
        }
        query.insert("query".into(), sql.into());
        let mut request = self.client.post(self.endpoint.clone()).query(&query);
        request = match self.http.authentication.as_str() {
            "basic" => request.basic_auth(
                credential(&self.credentials, "username")?,
                Some(credential(&self.credentials, "password")?),
            ),
            "bearer" => request.bearer_auth(credential(&self.credentials, "token")?),
            _ => return Err(Error::Protocol),
        };
        let body = if let Some(row) = row {
            kyubi_sql_sink::profile::flat_row(
                row,
                &self.layout,
                self.http.evidence_field.as_deref().ok_or(Error::Protocol)?,
            )?
        } else {
            Vec::new()
        };
        let mut response = request
            .header(reqwest::header::CONTENT_LENGTH, body.len())
            .body(body)
            .send()
            .await
            .map_err(failure)?;
        if !response.status().is_success() {
            return Err(Error::Protocol);
        }
        let mut output = Vec::new();
        while let Some(bytes) = response.chunk().await.map_err(failure)? {
            if output.len().saturating_add(bytes.len()) > self.http.response_bytes.get() {
                return Err(Error::Protocol);
            }
            output.extend_from_slice(&bytes);
        }
        String::from_utf8(output).map_err(failure)
    }
    async fn send(&self, sql: &str, row: Option<&Row>) -> Result<(), Error> {
        let body = self.request(sql, row).await?;
        if !self.http.success_bodies.iter().any(|b| b == body.trim()) {
            return Err(Error::Protocol);
        }
        Ok(())
    }
}
#[async_trait]
impl Connect for HttpDatabase {
    async fn connect(_: &SetupDraft, _: &CredentialValues) -> Result<(Self, String), Error> {
        Err(Error::Protocol)
    }
    async fn connect_profile(
        settings: &SetupDraft,
        credentials: &CredentialValues,
        plan: &SqlPlan,
    ) -> Result<(Self, String), Error> {
        let http = plan.http.clone().ok_or(Error::Protocol)?;
        let connection = Self {
            client: super::client(&super::DOCUMENTS.delivery().map_err(failure)?)?,
            endpoint: super::endpoint(&settings.values["endpoint"])?,
            settings: settings.clone(),
            credentials: credentials.clone(),
            http,
            plan: plan.clone(),
            layout: kyubi_sql_sink::layout::Layout::selected(settings)?,
        };
        let version = connection.scalar_version(&plan.version_query).await?;
        Ok((connection, version))
    }
}
impl HttpDatabase {
    async fn scalar_version(&self, sql: &str) -> Result<String, Error> {
        self.request(sql, None).await.map(|s| s.trim().to_owned())
    }
}
#[async_trait]
impl Database for HttpDatabase {
    async fn statement(&mut self, sql: &str) -> Result<(), Error> {
        self.send(sql, None).await
    }
    async fn scalar(&mut self, sql: &str) -> Result<Option<String>, Error> {
        let text = self.request(sql, None).await?;
        let text = text.trim_end_matches(['\r', '\n']);
        if text.is_empty() {
            return Ok(None);
        }
        if text.contains(['\r', '\n']) {
            return Err(Error::Protocol);
        }
        Ok(Some(text.into()))
    }
    async fn statement_row(&mut self, sql: &str, row: &Row) -> Result<(), Error> {
        self.send(sql, Some(row)).await
    }
    async fn prepare(&mut self) -> Result<(), Error> {
        Err(Error::Protocol)
    }
    async fn begin(&mut self) -> Result<(), Error> {
        Err(Error::Protocol)
    }
    async fn put(&mut self, _: &Row) -> Result<(), Error> {
        Err(Error::Protocol)
    }
    async fn commit(&mut self) -> Result<(), Error> {
        Err(Error::Protocol)
    }
    async fn rollback(&mut self) {}
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    #[tokio::test]
    async fn successful_headers_with_query_error_body_never_confirm() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("http://{}/", listener.local_addr().unwrap());
        let peer = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut headers = Vec::new();
            while !headers.ends_with(b"\r\n\r\n") {
                headers.push(socket.read_u8().await.unwrap());
            }
            assert!(
                String::from_utf8(headers)
                    .unwrap()
                    .to_ascii_lowercase()
                    .contains("content-length: 0")
            );
            socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 12\r\nConnection: close\r\n\r\nquery failed").await.unwrap();
        });
        let plan: SqlPlan = toml::from_str(
            r#"
version_query="SELECT version()"
prepare=[]
put=["INSERT {values}"]
true_literal="true"
false_literal="false"
replay="may-repeat"
[values]
mode="escaped"
escape="double-quote"
[http]
authentication="basic"
parameters={}
row_parameters={}
response_bytes=1024
success_bodies=[""]
row_format="json-lines"
"#,
        )
        .unwrap();
        let connection = HttpDatabase {
            client: super::super::client(&super::super::DOCUMENTS.delivery().unwrap()).unwrap(),
            endpoint: reqwest::Url::parse(&endpoint).unwrap(),
            settings: SetupDraft {
                adapter: "profile".into(),
                values: BTreeMap::new(),
            },
            credentials: BTreeMap::from([
                (
                    "username".into(),
                    kyubi_core::credentials::SecretValue::new(
                        "fixture".into(),
                        64_usize.try_into().unwrap(),
                    )
                    .unwrap(),
                ),
                (
                    "password".into(),
                    kyubi_core::credentials::SecretValue::new(
                        "fixture-secret".into(),
                        64_usize.try_into().unwrap(),
                    )
                    .unwrap(),
                ),
            ]),
            http: plan.http.clone().unwrap(),
            plan,
            layout: kyubi_sql_sink::layout::Layout::parse(include_str!(
                "../../kyubi-sql-sink/layouts/default.toml"
            ))
            .unwrap(),
        };
        assert!(
            connection
                .send("CREATE TABLE evidence", None)
                .await
                .is_err()
        );
        peer.await.unwrap();
    }
}
