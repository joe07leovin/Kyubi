//! Serial HTTP POST destination; receivers must durably deduplicate Idempotency-Key.
/// SQL-over-HTTP row format available to data profiles.
pub mod http_sql;
use async_trait::async_trait;
use kyubi_adapter_contract::{adapter_sink::MappingRow, connection_setup::SetupDraft};
use kyubi_core::{Envelope, LogId, SeqId};
use kyubi_credentials::CredentialValues;
use kyubi_sink_process::{Error, server::Backend};
use kyubi_sql_sink::{credential, failure};
/// Reviewed package documents.
pub static DOCUMENTS: kyubi_sql_sink::Documents<'static> = kyubi_sql_sink::Documents {
    sql: None,
    setup: include_str!("../../../connectors/native-webhook/setup.toml"),
    credentials: include_str!("../../../connectors/native-webhook/credentials.toml"),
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
) -> Result<kyubi_adapter_contract::adapter::AdapterManifest, String> {
    let mut manifest = DOCUMENTS.manifest(path, hash, bytes)?;
    // It writes from its signed contract's lines and keeps copies of what it sent.
    kyubi_sink_process::package::enable_mapped(&mut manifest)?;
    kyubi_sink_process::package::enable_arrived(&mut manifest)?;
    kyubi_sink_process::package::enable_preview(&mut manifest)?;
    kyubi_sink_context::enable(&mut manifest)?;
    Ok(manifest)
}
/// Shared HTTP family mechanics, also used by other HTTP destinations.
pub use kyubi_http_sink::{client, confirmed, endpoint};
/// Owned HTTP destination session.
#[derive(Default)]
pub struct Native {
    client: Option<reqwest::Client>,
    url: Option<reqwest::Url>,
    log: Option<LogId>,
    credentials: CredentialValues,
    layout: Option<kyubi_sql_sink::layout::Layout>,
    /// The signed contract's lines the next delivery is written from (the layout is only the
    /// proposal they reshape).
    lines: Vec<kyubi_adapter_contract::adapter_sink::MappedLine>,
    /// Copies of what was sent, for "What arrived".
    sent: Option<kyubi_sink_process::sent::Sent>,
    /// The site's signed name for readable rows (`site`); the box keeps its own field.
    site_name: Option<String>,
}
/// The one body this output posts for `envelope`, under `layout` already reshaped by the signed
/// lines (`kyubi_sql_sink::mapped::apply`): delivery and its agreement test use it alike.
///
/// # Errors
/// The record is not one a readable row is made from, or the layout refuses it.
pub fn body(
    layout: &kyubi_sql_sink::layout::Layout,
    log: &LogId,
    site_name: Option<&str>,
    envelope: &Envelope,
) -> Result<serde_json::Value, Error> {
    let row = kyubi_sql_sink::Row::from_envelope(log, envelope)
        .map_err(|e| Error::Detail(e.to_string()))?
        .named(site_name);
    layout.object(&row, &log.to_string(), true)
}
#[async_trait]
impl Backend for Native {
    fn speaks(&self) -> Vec<kyubi_adapter_contract::adapter_versions::PeerVersion> {
        kyubi_sink_context::speaks()
    }
    fn peer_versions(&self) -> Vec<kyubi_adapter_contract::adapter_versions::PeerVersion> {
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
        self.sent = kyubi_sink_process::sent::Sent::from_env()?;
        credential(&credentials, "token")?;
        self.url = Some(endpoint(&s.values["endpoint"])?);
        self.client = Some(client(&DOCUMENTS.delivery().map_err(failure)?)?);
        self.log = Some(log);
        self.site_name = kyubi_sql_sink::site_name();
        self.credentials = credentials;
        Ok(())
    }
    async fn deliver(&mut self, envelopes: Vec<Envelope>) -> Result<SeqId, Error> {
        let through = envelopes.last().ok_or(Error::Protocol)?.id();
        let log = self.log.as_ref().ok_or(Error::Protocol)?;
        let layout = kyubi_sql_sink::mapped::apply(
            self.layout.as_ref().ok_or(Error::Protocol)?,
            &self.lines,
        )?;
        let mut sent = Vec::new();
        for envelope in envelopes {
            let key = format!("{}:{}", log.genesis(), envelope.id().get());
            let body = body(&layout, log, self.site_name.as_deref(), &envelope)?;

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
            sent.push(kyubi_adapter_contract::adapter_sink::ArrivedItem {
                place: self
                    .url
                    .as_ref()
                    .map(|u| u.path().to_owned())
                    .unwrap_or_default(),
                text: body.to_string(),
            });
        }
        if let Some(copies) = &self.sent {
            copies.record(sent)?;
        }
        Ok(through)
    }
    fn lines(&mut self, lines: Vec<kyubi_adapter_contract::adapter_sink::MappedLine>) {
        self.lines = lines;
    }
    async fn preview(
        &mut self,
        envelopes: Vec<Envelope>,
        lines: Vec<kyubi_adapter_contract::adapter_sink::MappedLine>,
        limit: std::num::NonZeroUsize,
    ) -> Result<(Vec<kyubi_adapter_contract::adapter_sink::PreviewItem>, u64), Error> {
        // The layout and body the delivery builds, without sending them.
        let log = self.log.as_ref().ok_or(Error::Protocol)?;
        let layout =
            kyubi_sql_sink::mapped::apply(self.layout.as_ref().ok_or(Error::Protocol)?, &lines)?;
        let url = self.url.as_ref().ok_or(Error::Protocol)?;
        kyubi_sql_sink::mapped::preview::each(
            log,
            self.site_name.as_deref(),
            &envelopes,
            limit,
            |row| {
                let body = layout.object(row, &log.to_string(), true)?;
                Ok(kyubi_sink_process::preview::item(
                    format!("POST {url}"),
                    kyubi_sink_process::preview::json(&body, &lines),
                ))
            },
        )
    }
    async fn arrived(
        &mut self,
        limit: std::num::NonZeroUsize,
        after: Option<String>,
    ) -> Result<
        (
            Vec<kyubi_adapter_contract::adapter_sink::ArrivedItem>,
            Option<String>,
        ),
        Error,
    > {
        self.sent
            .as_ref()
            .ok_or_else(|| Error::Detail("this output keeps no copy of what it sent".into()))?
            .read(limit, after)
    }
    async fn close(&mut self) -> Result<(), Error> {
        self.client = None;
        self.credentials.clear();
        self.log = None;
        Ok(())
    }
}
