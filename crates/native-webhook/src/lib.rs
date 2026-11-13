//! Serial HTTP POST destination; receivers must durably deduplicate Idempotency-Key.
/// SQL-over-HTTP row format available to data profiles.
pub mod http_sql;
use async_trait::async_trait;
use kyubi_core::{
    Envelope, LogId, SeqId, adapter_sink::MappingRow, connection_setup::SetupDraft,
    credentials::CredentialValues,
};
use kyubi_sink_process::{Error, server::Backend};
use kyubi_sql_sink::{credential, failure};
/// Reviewed package documents.
pub static DOCUMENTS: kyubi_sql_sink::Documents<'static> = kyubi_sql_sink::Documents {
    sql: None,
    setup: include_str!("../../../connectors/native-webhook/setup.toml"),
    delivery: include_str!("../../../connectors/native-webhook/delivery.toml"),
    versions: include_str!("../../../connectors/native-webhook/versions.toml"),
    rating: include_str!("../../../connectors/native-webhook/rating.toml"),
    namespace: "webhook",
};
/// Exact native inventory.
pub fn manifest(
    path: String,
    hash: String,
    bytes: u64,
) -> Result<kyubi_core::adapter::AdapterManifest, String> {
    DOCUMENTS.manifest(path, hash, bytes)
}
/// Validate a reviewed HTTP URL without credentials, queries or redirects.
pub fn endpoint(value: &str) -> Result<reqwest::Url, Error> {
    let url = reqwest::Url::parse(value).map_err(failure)?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(Error::Protocol);
    }
    Ok(url)
}
/// Verified TLS, bounded operation deadline, and no redirect credential forwarding.
pub fn client(policy: &kyubi_core::adapter_sink::DeliveryPolicy) -> Result<reqwest::Client, Error> {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_millis(
            policy.ack_timeout_ms.get(),
        ))
        .build()
        .map_err(failure)
}
/// Require an actual final 2xx confirmation, not a transport queue receipt.
pub async fn confirmed(request: reqwest::RequestBuilder) -> Result<(), Error> {
    let response = request.send().await.map_err(failure)?;
    if !response.status().is_success() {
        return Err(Error::Protocol);
    }
    Ok(())
}
/// Owned HTTP destination session.
#[derive(Default)]
pub struct Native {
    client: Option<reqwest::Client>,
    url: Option<reqwest::Url>,
    log: Option<LogId>,
    credentials: CredentialValues,
    layout: Option<kyubi_sql_sink::layout::Layout>,
}
#[async_trait]
impl Backend for Native {
    fn peer_versions(&self) -> Vec<kyubi_core::adapter_versions::PeerVersion> {
        DOCUMENTS
            .compatibility()
            .map(|c| c.unannounced())
            .unwrap_or_default()
    }
    async fn validate(&mut self, s: SetupDraft) -> Result<(), Error> {
        DOCUMENTS.validate(&s)?;
        endpoint(&s.values["endpoint"])?;
        kyubi_sql_sink::layout::Layout::selected(&s)?;
        Ok(())
    }
    async fn open(
        &mut self,
        log: LogId,
        s: SetupDraft,
        _: Vec<MappingRow>,
        credentials: CredentialValues,
    ) -> Result<(), Error> {
        self.validate(s.clone()).await?;
        self.layout = Some(kyubi_sql_sink::layout::Layout::selected(&s)?);
        credential(&credentials, "token")?;
        self.url = Some(endpoint(&s.values["endpoint"])?);
        self.client = Some(client(&DOCUMENTS.delivery().map_err(failure)?)?);
        self.log = Some(log);
        self.credentials = credentials;
        Ok(())
    }
    async fn deliver(&mut self, envelopes: Vec<Envelope>) -> Result<SeqId, Error> {
        let through = envelopes.last().ok_or(Error::Protocol)?.id();
        let log = self.log.as_ref().ok_or(Error::Protocol)?;
        for envelope in envelopes {
            let key = format!("{}:{}", log.genesis(), envelope.id().get());
            let row = kyubi_sql_sink::Row {
                log_name: log.to_string(),
                log: log.genesis().to_string(),
                position: envelope.id().get().to_string(),
                evidence: kyubi_sql_sink::hex(&envelope.to_bytes()),
                readable: kyubi_sql_sink::Readable::from_envelope(&envelope),
            };
            let body = self.layout.as_ref().ok_or(Error::Protocol)?.object(
                &row,
                &log.to_string(),
                true,
            )?;

            confirmed(
                self.client
                    .as_ref()
                    .ok_or(Error::Io)?
                    .post(self.url.clone().ok_or(Error::Io)?)
                    .bearer_auth(credential(&self.credentials, "token")?)
                    .header("Idempotency-Key", key)
                    .json(&body),
            )
            .await?;
        }
        Ok(through)
    }
    async fn close(&mut self) -> Result<(), Error> {
        self.client = None;
        self.credentials.clear();
        self.log = None;
        Ok(())
    }
}
