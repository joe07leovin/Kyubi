//! InfluxDB v2 HTTP line protocol: one stable point per log/sequence, exact evidence.
use async_trait::async_trait;
use kyubi_core::{
    Envelope, LogId, SeqId, adapter_sink::MappingRow, connection_setup::SetupDraft,
    credentials::CredentialValues,
};
use kyubi_sink_process::{Error, server::Backend};
use kyubi_sql_sink::{credential, failure};
/// Reviewed package documents.
pub static DOCUMENTS: kyubi_sql_sink::Documents = kyubi_sql_sink::Documents {
    setup: include_str!("../../../connectors/native-influxdb/setup.toml"),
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
) -> Result<kyubi_core::adapter::AdapterManifest, String> {
    DOCUMENTS.manifest(path, hash, bytes)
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
        _: Vec<MappingRow>,
        credentials: CredentialValues,
    ) -> Result<(), Error> {
        self.validate(s.clone()).await?;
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
        self.credentials = credentials;
        self.org = s.values["org"].clone();
        self.bucket = s.values["bucket"].clone();
        Ok(())
    }
    async fn deliver(&mut self, envelopes: Vec<Envelope>) -> Result<SeqId, Error> {
        let through = envelopes.last().ok_or(Error::Protocol)?.id();
        let log = self.log.as_ref().ok_or(Error::Protocol)?;
        for envelope in envelopes {
            let readable = kyubi_sql_sink::Readable::from_envelope(&envelope);
            let timestamp = readable
                .source_time_ms
                .or(readable.observed_time_ms)
                .unwrap_or(0);
            let body = format!(
                "kyubi_evidence,log={},position={} evidence=\"{}\" {}\nkyubi_readings,log={},position={} {} {}\n",
                log.genesis(),
                envelope.id().get(),
                kyubi_sql_sink::hex(&envelope.to_bytes()),
                timestamp,
                log.genesis(),
                envelope.id().get(),
                line_fields(&readable)?,
                timestamp
            );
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
                    .body(body),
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

/// Encode typed, named fields. The log/position tags identify the immutable evidence.
pub fn line_fields(readable: &kyubi_sql_sink::Readable) -> Result<String, Error> {
    let value = serde_json::to_value(readable).map_err(failure)?;
    let fields = value.as_object().ok_or(Error::Protocol)?;
    let mut out = Vec::new();
    for (name, value) in fields {
        let encoded = match value {
            serde_json::Value::Null => continue,
            serde_json::Value::String(text) => format!(
                "\"{}\"",
                text.replace('\\', "\\\\")
                    .replace('"', "\\\"")
                    .replace('\n', "\\n")
                    .replace('\r', "\\r")
            ),
            serde_json::Value::Bool(v) => v.to_string(),
            serde_json::Value::Number(v) if name == "value_u64" => format!("{v}u"),
            serde_json::Value::Number(v) if name == "value_f64" => {
                format!("{:e}", v.as_f64().ok_or(Error::Protocol)?)
            }
            serde_json::Value::Number(v) => format!("{v}i"),
            _ => return Err(Error::Protocol),
        };
        out.push(format!("{name}={encoded}"));
    }
    Ok(out.join(","))
}
