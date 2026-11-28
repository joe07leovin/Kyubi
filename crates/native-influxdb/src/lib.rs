//! InfluxDB v2 HTTP line protocol: one stable point per log/sequence, exact evidence.
use async_trait::async_trait;
use kyubi_adapter_contract::{adapter_sink::MappingRow, connection_setup::SetupDraft};
use kyubi_core::{Envelope, LogId, SeqId};
use kyubi_credentials::CredentialValues;
use kyubi_sink_process::{Error, server::Backend};
use kyubi_sql_sink::{credential, failure};
/// Reviewed package documents.
pub static DOCUMENTS: kyubi_sql_sink::Documents<'static> = kyubi_sql_sink::Documents {
    sql: None,
    setup: include_str!("../../../connectors/native-influxdb/setup.toml"),
    credentials: include_str!("../../../connectors/native-influxdb/credentials.toml"),
    delivery: include_str!("../../../connectors/native-influxdb/delivery.toml"),
    versions: include_str!("../../../connectors/native-influxdb/versions.toml"),
    rating: include_str!("../../../connectors/native-influxdb/rating.toml"),
    namespace: "influxdb",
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
/// Owned HTTP write session. Fixed epoch requires an infinite-retention bucket.
#[derive(Default)]
pub struct Native {
    client: Option<reqwest::Client>,
    url: Option<reqwest::Url>,
    log: Option<LogId>,
    credentials: CredentialValues,
    org: String,
    bucket: String,
    layout: Option<kyubi_sql_sink::layout::Layout>,
    /// Approved fields by canonical channel, replaced when a session opens.
    mappings: std::collections::BTreeMap<
        kyubi_core::ChannelId,
        std::collections::BTreeMap<String, String>,
    >,
    /// The signed contract's lines the next delivery is written from (the layout is only the
    /// proposal they reshape).
    lines: Vec<kyubi_adapter_contract::adapter_sink::MappedLine>,
    /// Copies of what was sent, for "What arrived".
    sent: Option<kyubi_sink_process::sent::Sent>,
    /// The site's signed name for readable points (`site` tag); the box keeps its own tag.
    site_name: Option<String>,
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
        kyubi_sql_sink::layout::Layout::selected(&s)?.validate_influx()?;
        let url = kyubi_http_sink::endpoint(&s.values["endpoint"])?;
        if url.path() != "/" {
            return Err(Error::Protocol);
        }
        Ok(())
    }
    async fn open(
        &mut self,
        log: LogId,
        s: SetupDraft,
        mappings: Vec<MappingRow>,
        credentials: CredentialValues,
    ) -> Result<(), Error> {
        self.validate(s.clone()).await?;
        let mut by_channel = std::collections::BTreeMap::new();
        for row in mappings {
            let channel = row.channel_id().map_err(failure)?;
            if by_channel.insert(channel, row.fields).is_some() {
                return Err(Error::Detail(format!(
                    "repeated channel in approved mappings: {channel}"
                )));
            }
        }
        self.layout = Some(kyubi_sql_sink::layout::Layout::selected(&s)?);
        self.sent = kyubi_sink_process::sent::Sent::from_env()?;
        credential(&credentials, "token")?;
        self.url = Some(
            kyubi_http_sink::endpoint(&s.values["endpoint"])?
                .join("api/v2/write")
                .map_err(failure)?,
        );
        self.client = Some(kyubi_http_sink::client(
            &DOCUMENTS.delivery().map_err(failure)?,
        )?);
        self.log = Some(log);
        self.site_name = kyubi_sql_sink::site_name();
        self.credentials = credentials;
        self.org = s.values["org"].clone();
        self.bucket = s.values["bucket"].clone();
        self.mappings = by_channel;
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
            let row = kyubi_sql_sink::Row::from_envelope(log, &envelope)
                .map_err(|e| Error::Detail(e.to_string()))?
                .named(self.site_name.as_deref());
            let body = layout.influx_lines(&row)?;

            kyubi_http_sink::confirmed(
                self.client
                    .as_ref()
                    .ok_or(Error::Io)?
                    .post(self.url.clone().ok_or(Error::Io)?)
                    .query(&[
                        ("org", self.org.as_str()),
                        ("bucket", self.bucket.as_str()),
                        ("precision", "ms"),
                    ])
                    .header(
                        "Authorization",
                        format!("Token {}", credential(&self.credentials, "token")?),
                    )
                    .header("Content-Type", "text/plain; charset=utf-8")
                    .body(body.clone()),
            )
            .await?;
            sent.push(kyubi_adapter_contract::adapter_sink::ArrivedItem {
                place: self.bucket.clone(),
                text: body,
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

        kyubi_sql_sink::mapped::preview::all(
            log,
            self.site_name.as_deref(),
            &envelopes,
            limit,
            |row| {
                let body = layout.influx_lines(row)?;
                Ok(vec![kyubi_sink_process::preview::item(
                    format!("bucket {}", self.bucket),
                    kyubi_sink_process::preview::influx(&body, &lines),
                )])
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
        self.mappings.clear();
        self.log = None;
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::num::NonZeroUsize;

    #[tokio::test]
    #[allow(clippy::unwrap_used)]
    async fn open_keeps_approved_fields_by_channel_and_close_discards_them() {
        let settings = DOCUMENTS.declaration().unwrap().initial_draft().unwrap();
        let token = "fixture";
        let credentials = CredentialValues::from([(
            "token".into(),
            kyubi_credentials::SecretValue::new(
                token.into(),
                NonZeroUsize::new(token.len()).unwrap(),
            )
            .unwrap(),
        )]);
        let rows = kyubi_sink_process::conformance::mappings();
        let id = rows[0].channel_id().unwrap();
        let mut sink = Native::default();
        sink.open(
            kyubi_core::testing::sample_log(),
            settings,
            rows.clone(),
            credentials,
        )
        .await
        .unwrap();
        assert_eq!(sink.mappings.get(&id), Some(&rows[0].fields));
        sink.close().await.unwrap();
        assert!(sink.mappings.is_empty());
    }
}
