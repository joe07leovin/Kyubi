//! Serial HTTP POST destination; receivers must durably deduplicate Idempotency-Key.
/// SQL-over-HTTP row format available to data profiles.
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
    describes: true,
    writes_lines: false,
};
/// Exact native inventory.
pub fn manifest(
    path: String,
    hash: String,
    bytes: u64,
) -> Result<kyubi_adapter_contract::adapter::AdapterManifest, String> {
    let mut manifest = DOCUMENTS.manifest(path, hash, bytes)?;
    // Every record is posted as the message its write profile writes (the CLR output layer);
    // the signed lines say which of its fields the contract maps, they never reshape it. It
    // keeps copies of what it sent.
    kyubi_sink_process::package::enable_arrived(&mut manifest)?;
    kyubi_sink_process::package::enable_preview(&mut manifest)?;
    // It answers "describe yourself": from the receiver's own schema when the setup names
    // one, else as its own body (unchecked).
    kyubi_sink_process::package::enable_describe(&mut manifest)?;
    kyubi_sink_context::enable(&mut manifest)?;
    Ok(manifest)
}
/// Shared HTTP family mechanics, also used by other HTTP destinations.
pub use kyubi_http_sink::{client, confirmed, endpoint};

/// How this output reads its receiver's schema (`connectors/native-webhook/describe.toml`).
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct DescribeLimits {
    max_bytes: std::num::NonZeroUsize,
    max_ref_depth: usize,
    max_nesting: usize,
    max_fields: usize,
}

fn describe_limits() -> Result<DescribeLimits, Error> {
    toml::from_str(include_str!(
        "../../../connectors/native-webhook/describe.toml"
    ))
    .map_err(failure)
}

/// How "Will send" shows a body (`connectors/native-webhook/preview.toml`).
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct PreviewLimits {
    shown_bytes: std::num::NonZeroUsize,
}

fn preview_limits() -> Result<PreviewLimits, Error> {
    toml::from_str(include_str!(
        "../../../connectors/native-webhook/preview.toml"
    ))
    .map_err(failure)
}

/// One body as "Will send" shows it: a JSON object laid out with each line's key marked, any
/// other body by its size and its first `shown_bytes` in hex (the rest is counted).
fn shown_body(
    body: &[u8],
    lines: &[kyubi_adapter_contract::adapter_sink::MappedLine],
    limits: &PreviewLimits,
) -> Vec<kyubi_adapter_contract::adapter_sink::PreviewPiece> {
    kyubi_sink_process::preview::body(body, lines, limits.shown_bytes.get())
}

/// The receiver's schema the setup names: the document's address (on the endpoint's own host
/// and scheme, never another: a schema address cannot send the token elsewhere) and the JSON
/// pointer to the body's schema inside it.
fn schema_address(
    setting: &str,
    endpoint: &reqwest::Url,
) -> Result<Option<(reqwest::Url, String)>, Error> {
    let setting = setting.trim();
    if setting.is_empty() {
        return Ok(None);
    }
    let (document, pointer) = setting.split_once('#').ok_or_else(|| {
        Error::Detail("the receiver's schema names no body schema after #".into())
    })?;
    let document = reqwest::Url::parse(document)
        .map_err(|_| Error::Detail("the receiver's schema is not an address".into()))?;
    if document.scheme() != endpoint.scheme()
        || document.host_str() != endpoint.host_str()
        || document.port_or_known_default() != endpoint.port_or_known_default()
    {
        return Err(Error::Detail(
            "the receiver's schema must be on the endpoint's own host".into(),
        ));
    }
    if !pointer.starts_with('/') {
        return Err(Error::Detail(
            "the receiver's schema names its body schema as a JSON pointer (#/...)".into(),
        ));
    }
    Ok(Some((document, pointer.to_owned())))
}

/// `schema` with its `$ref`s followed inside `document`, at most `depth` steps; a `$ref` to
/// another document is refused, never fetched.
fn resolved<'a>(
    document: &'a serde_json::Value,
    mut schema: &'a serde_json::Value,
    depth: usize,
) -> Result<&'a serde_json::Value, Error> {
    let mut steps = 0;
    while let Some(target) = schema.get("$ref").and_then(serde_json::Value::as_str) {
        steps += 1;
        if steps > depth {
            return Err(Error::Detail(
                "the receiver's schema refers on too deeply (or in a loop)".into(),
            ));
        }
        let local = target.strip_prefix('#').ok_or_else(|| {
            Error::Detail("the receiver's schema refers to another document; not fetched".into())
        })?;
        schema = document.pointer(local).ok_or_else(|| {
            Error::Detail(format!("the receiver's schema has nothing at #{local}"))
        })?;
    }
    Ok(schema)
}

/// Every property of the body, nested ones by their full path (`readable.value`, as the edge
/// schema names the field the body holds there), with its JSON type: read from an OpenAPI
/// document at `pointer`. `$ref`s are followed inside the document only, at most
/// `max_ref_depth` steps each ([`resolved`]); nesting is read at most `max_nesting` levels
/// deep; and at most `max_fields` properties are read in all, so a schema that holds itself many
/// times over is refused, never walked without end. A property without a plain type is reported
/// by what it is (`object`).
fn body_properties(
    document: &serde_json::Value,
    pointer: &str,
    limits: &DescribeLimits,
) -> Result<std::collections::BTreeMap<String, String>, Error> {
    fn walk(
        document: &serde_json::Value,
        schema: &serde_json::Value,
        prefix: &str,
        level: usize,
        limits: &DescribeLimits,
        out: &mut std::collections::BTreeMap<String, String>,
    ) -> Result<(), Error> {
        let Some(properties) = schema
            .get("properties")
            .and_then(serde_json::Value::as_object)
        else {
            return Ok(());
        };
        for (name, property) in properties {
            if out.len() >= limits.max_fields {
                return Err(Error::Detail(format!(
                    "the receiver's schema has more than {} properties",
                    limits.max_fields
                )));
            }
            let property = resolved(document, property, limits.max_ref_depth)?;
            let path = format!("{prefix}{name}");
            let kind = property
                .get("type")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("object");
            out.insert(path.clone(), kind.to_owned());
            if level < limits.max_nesting {
                walk(
                    document,
                    property,
                    &format!("{path}."),
                    level + 1,
                    limits,
                    out,
                )?;
            }
        }
        Ok(())
    }
    let body = document
        .pointer(pointer)
        .ok_or_else(|| Error::Detail(format!("the receiver's schema has nothing at #{pointer}")))?;
    let body = resolved(document, body, limits.max_ref_depth)?;
    if body.get("properties").is_none() {
        return Err(Error::Detail(
            "the receiver's body schema lists no properties".into(),
        ));
    }
    let mut out = std::collections::BTreeMap::new();
    walk(document, body, "", 0, limits, &mut out)?;
    Ok(out)
}

/// The output's writer: the write profile its `format` setting names among the ones this
/// package takes (`formats.toml`, data), addressed by its `addressing.toml` (the receiver is the
/// endpoint itself; a record is told apart by its audit headers).
///
/// # Errors
/// The format is not one this package serves, or does not load.
pub fn writer(settings: &SetupDraft) -> Result<kyubi_clr::writer::Writer, Error> {
    kyubi_clr::writer::Writer::selected(
        settings
            .values
            .get(kyubi_adapter_contract::adapter_versions::FORMAT)
            .map(String::as_str),
        &kyubi_sink_process::data::text(
            "formats.toml",
            include_str!("../../../connectors/native-webhook/formats.toml"),
        )
        .map_err(Error::Detail)?,
        &DOCUMENTS.compatibility().map_err(Error::Detail)?.formats(),
    )
    .map_err(Error::Detail)?
    .addressed(
        &kyubi_sink_process::data::text(
            "addressing.toml",
            include_str!("../../../connectors/native-webhook/addressing.toml"),
        )
        .map_err(Error::Detail)?,
        |name| settings.values.get(name).cloned(),
    )
    .map_err(Error::Detail)
}

/// Owned HTTP destination session.
#[derive(Default)]
pub struct Native {
    client: Option<reqwest::Client>,
    url: Option<reqwest::Url>,
    log: Option<LogId>,
    credentials: CredentialValues,
    /// The output's writer: the write profile its `format` setting names, the only place a
    /// body is built.
    writer: Option<kyubi_clr::writer::Writer>,
    /// The signed contract's lines (the host sends them with every batch), for describe.
    lines: Vec<kyubi_adapter_contract::adapter_sink::MappedLine>,
    /// Copies of what was sent, for "What arrived".
    sent: Option<kyubi_sink_process::sent::Sent>,
    /// The receiver's own schema, when the setup names one: document address and pointer.
    schema: Option<(reqwest::Url, String)>,
    /// The last schema read and its ETag, kept until the receiver says it changed.
    schema_cache: Option<(String, std::collections::BTreeMap<String, String>)>,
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
        let url = endpoint(&s.values["endpoint"])?;
        schema_address(s.values.get("schema").map_or("", String::as_str), &url)?;
        writer(&s)?;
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
        let mut writer = writer(&s)?;
        writer.open(log.clone());
        self.writer = Some(writer);
        self.sent = kyubi_sink_process::sent::Sent::from_env()?;
        credential(&credentials, "token")?;
        let url = endpoint(&s.values["endpoint"])?;
        self.schema = schema_address(s.values.get("schema").map_or("", String::as_str), &url)?;
        self.schema_cache = None;
        self.url = Some(url);
        self.client = Some(client(&DOCUMENTS.delivery().map_err(failure)?)?);
        self.log = Some(log);
        self.credentials = credentials;
        Ok(())
    }
    async fn deliver(&mut self, envelopes: Vec<Envelope>) -> Result<SeqId, Error> {
        let through = envelopes.last().ok_or(Error::Protocol)?.id();
        let batch = self
            .writer
            .as_ref()
            .ok_or(Error::Protocol)?
            .messages(&envelopes)
            .map_err(failure)?;
        let mut sent = Vec::new();
        let mut outcome = Ok(());
        for (_, message) in &batch.items {
            let audit = message.audit().headers();
            // The receiver deduplicates by the sealed record: its log's genesis and position.
            let key = format!(
                "{}:{}",
                message.audit().log_genesis(),
                message.audit().position()
            );
            let mut request = self
                .client
                .as_ref()
                .ok_or(Error::Io)?
                .post(self.url.clone().ok_or(Error::Io)?)
                .bearer_auth(credential(&self.credentials, "token")?)
                .header("Idempotency-Key", key)
                .header(reqwest::header::CONTENT_TYPE, message.content_type());
            for (name, value) in &audit {
                request = request.header(*name, value.as_str());
            }
            if let Err(e) = confirmed(request.body(message.bytes().to_vec())).await {
                outcome = Err(e);
                break;
            }
            sent.push(kyubi_adapter_contract::adapter_sink::ArrivedItem {
                place: self
                    .url
                    .as_ref()
                    .map(|u| u.path().to_owned())
                    .unwrap_or_default(),
                text: String::from_utf8_lossy(message.bytes()).into_owned(),
            });
        }
        if let Some(copies) = &self.sent {
            copies.record(sent)?;
        }
        outcome?;
        let refused = batch.refused.clone();
        if let Some(writer) = self.writer.as_mut() {
            writer.commit(&batch);
        }
        match refused {
            Some((at, reason)) => Err(Error::Refused { at, reason }),
            None => Ok(through),
        }
    }
    fn lines(&mut self, lines: Vec<kyubi_adapter_contract::adapter_sink::MappedLine>) {
        self.lines = lines;
    }
    fn contract(&mut self, contract: Option<String>) {
        if let Some(writer) = self.writer.as_mut() {
            writer.contract(contract.as_deref());
        }
    }
    fn resume(&mut self, in_force: Envelope) {
        if let Some(writer) = self.writer.as_mut() {
            writer.resume(&in_force);
        }
    }
    /// Only the mapped fields the body really holds: the fields its write profile writes
    /// (`kyubi_clr::writer::Writer::answered`, the one answer for every output). With the
    /// receiver's own schema named, each of them as the schema types it (a field the schema
    /// lacks is not answered, so the check says it is gone). With none: each of them as this
    /// output's own body, unchecked.
    async fn describe(
        &mut self,
        only: Vec<String>,
    ) -> Result<Vec<kyubi_adapter_contract::adapter_sink::DescribedField>, Error> {
        use kyubi_adapter_contract::adapter_sink::{DescribedField, asked};
        let held = self
            .writer
            .as_ref()
            .ok_or(Error::Protocol)?
            .answered(asked(&self.lines, &only));
        let Some((document, pointer)) = self.schema.clone() else {
            return Ok(held
                .into_iter()
                .map(|l| DescribedField::self_made(l.field.clone()))
                .collect());
        };
        let limits = describe_limits()?;
        let mut request = self
            .client
            .as_ref()
            .ok_or(Error::Io)?
            .get(document)
            .bearer_auth(credential(&self.credentials, "token")?)
            .header("Accept", "application/json");
        if let Some((etag, _)) = &self.schema_cache {
            request = request.header("If-None-Match", etag);
        }
        let response = request.send().await.map_err(|e| {
            Error::Detail(format!(
                "the receiver's schema did not answer: {}",
                e.without_url()
            ))
        })?;
        let properties = if response.status() == reqwest::StatusCode::NOT_MODIFIED
            && let Some((_, properties)) = &self.schema_cache
        {
            properties.clone()
        } else {
            if !response.status().is_success() {
                return Err(Error::Detail(format!(
                    "the receiver's schema answered {}",
                    response.status()
                )));
            }
            let etag = response
                .headers()
                .get(reqwest::header::ETAG)
                .and_then(|v| v.to_str().ok())
                .map(str::to_owned);
            if response
                .content_length()
                .is_some_and(|n| n > limits.max_bytes.get() as u64)
            {
                return Err(Error::Detail(
                    "the receiver's schema is larger than this output reads".into(),
                ));
            }
            let mut response = response;
            let mut body = Vec::new();
            while let Some(chunk) = response
                .chunk()
                .await
                .map_err(|e| Error::Detail(e.without_url().to_string()))?
            {
                if chunk.len() > limits.max_bytes.get().saturating_sub(body.len()) {
                    return Err(Error::Detail(
                        "the receiver's schema is larger than this output reads".into(),
                    ));
                }
                body.extend_from_slice(&chunk);
            }
            let document: serde_json::Value = serde_json::from_slice(&body)
                .map_err(|_| Error::Detail("the receiver's schema is not JSON".into()))?;
            let properties = body_properties(&document, &pointer, &limits)?;
            self.schema_cache = etag.map(|etag| (etag, properties.clone()));
            properties
        };
        Ok(held
            .into_iter()
            .filter_map(|l| {
                // The field is named by where the body holds it (`readable.value`): looked
                // up by that full path in the receiver's body.
                properties
                    .get(&l.field)
                    .map(|kind| DescribedField::target(l.field.clone(), kind.clone()))
            })
            .collect())
    }
    async fn preview(
        &mut self,
        envelopes: Vec<Envelope>,
        lines: Vec<kyubi_adapter_contract::adapter_sink::MappedLine>,
        limit: std::num::NonZeroUsize,
    ) -> Result<(Vec<kyubi_adapter_contract::adapter_sink::PreviewItem>, u64), Error> {
        // The bodies the delivery builds, by its own writer, without sending them; the writer's
        // reader is left as it was.
        let url = self.url.as_ref().ok_or(Error::Protocol)?;
        let shown = preview_limits()?;
        let batch = self
            .writer
            .as_ref()
            .ok_or(Error::Protocol)?
            .messages(&envelopes)
            .map_err(failure)?;
        let more = (batch.items.len() + batch.not_sent.len()).saturating_sub(limit.get());
        // A record the format declares not sent is shown as such, with why: never hidden.
        let declared = batch.not_sent.iter().map(|n| {
            (
                n.at,
                kyubi_sink_process::preview::declared(n.at.get(), &n.kind, &n.why),
            )
        });
        let mut items: Vec<_> = declared
            .chain(batch.items.iter().map(|(at, m)| {
                let mut pieces = shown_body(m.bytes(), &lines, &shown);
                for loss in m.losses() {
                    kyubi_sink_process::preview::push(
                        &mut pieces,
                        format!("\nno value for {}: {}", loss.field, loss.reason),
                    );
                }
                (
                    *at,
                    kyubi_sink_process::preview::item(format!("POST {url}"), pieces),
                )
            }))
            .collect();
        // Newest first, in log order.
        items.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
        let items = items
            .into_iter()
            .take(limit.get())
            .map(|(_, i)| i)
            .collect();
        Ok((items, u64::try_from(more).unwrap_or(u64::MAX)))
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
    /// What the batches this writer committed were written without, taken once per delivery.
    fn lost(&mut self) -> Option<kyubi_adapter_contract::adapter_sink::Lost> {
        self.writer
            .as_mut()
            .and_then(kyubi_clr::writer::Writer::lost)
    }
    async fn close(&mut self) -> Result<(), Error> {
        self.client = None;
        self.credentials.clear();
        self.log = None;
        Ok(())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod describe_tests;
