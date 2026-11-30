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
    describes: true,
    writes_lines: true,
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
    // It asks its bucket what it holds, so its contract is checked before each batch.
    kyubi_sink_process::package::enable_describe(&mut manifest)?;
    kyubi_sink_context::enable(&mut manifest)?;
    Ok(manifest)
}

/// How this output asks its bucket what it holds (`connectors/native-influxdb/describe.toml`).
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Describe {
    dialect: String,
    start: String,
    max_bytes: std::num::NonZeroUsize,
    flux: Flux,
}

/// The Flux dialect's paths and questions.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Flux {
    buckets: String,
    query: String,
    tags: String,
    fields: String,
}

fn describe_data() -> Result<Describe, Error> {
    let d: Describe = toml::from_str(include_str!(
        "../../../connectors/native-influxdb/describe.toml"
    ))
    .map_err(failure)?;
    // Only the dialects the file describes are spoken; another is refused, never guessed.
    if d.dialect != "flux" {
        return Err(Error::Detail(format!(
            "this output does not speak the {} query dialect",
            d.dialect
        )));
    }
    Ok(d)
}

/// A Flux string literal's content: backslashes and quotes escaped, control characters refused.
fn flux_text(value: &str) -> Result<String, Error> {
    if value.chars().any(char::is_control) {
        return Err(Error::Detail(
            "a bucket name holds a control character".into(),
        ));
    }
    Ok(value.replace('\\', "\\\\").replace('"', "\\\""))
}

/// One CSV line's cells; quoted cells (with doubled quotes inside) are read.
fn csv_cells(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cell = String::new();
    let mut quoted = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                cell.push('"');
                chars.next();
            }
            '"' => quoted = !quoted,
            ',' if !quoted => out.push(std::mem::take(&mut cell)),
            _ => cell.push(c),
        }
    }
    out.push(cell);
    out
}

/// The rows of a Flux CSV answer as `(first, second)` of the two named columns. Each table
/// starts with its header row (found by name); blank lines separate tables; `#` lines are
/// annotations.
fn csv_pairs(text: &str, first: &str, second: &str) -> Result<Vec<(String, String)>, Error> {
    let mut out = Vec::new();
    let mut at: Option<(usize, usize)> = None;
    for line in text.lines().map(|l| l.trim_end_matches('\r')) {
        if line.is_empty() {
            at = None;
            continue;
        }
        if line.starts_with('#') {
            continue;
        }
        let row = csv_cells(line);
        match at {
            None => {
                let find = |name: &str| row.iter().position(|c| c == name);
                at = Some(find(first).zip(find(second)).ok_or_else(|| {
                    Error::Detail("the bucket answered in a shape this output does not read".into())
                })?);
            }
            Some((a, b)) => {
                if let (Some(x), Some(y)) = (row.get(a), row.get(b)) {
                    out.push((x.clone(), y.clone()));
                }
            }
        }
    }
    Ok(out)
}

/// `path` under the configured endpoint, joined relatively, as the write path is: an endpoint
/// behind a proxy prefix (`https://proxy/influx/`) keeps its prefix.
fn under(endpoint: &reqwest::Url, path: &str) -> Result<reqwest::Url, Error> {
    endpoint.join(path.trim_start_matches('/')).map_err(failure)
}

/// The type name the bucket holds for a key this output writes as `written`.
fn flux_type(written: kyubi_sql_sink::layout::Type) -> &'static str {
    use kyubi_sql_sink::layout::Type;
    match written {
        Type::Float => "double",
        Type::Unsigned => "unsignedLong",
        Type::Boolean => "boolean",
        Type::Text => "string",
        Type::Signed | Type::Timestamp => "long",
    }
}

/// The bucket as it holds the keys `keys` land under: a key it holds reports the type it
/// holds (any type other than the one written is reported, so the check sees the conflict);
/// a key it does not hold yet is created by the next write. Tags are always strings. A mapped
/// field outside any container (the point's own time) is not something the bucket describes:
/// where the writer really writes it (`held`: [`kyubi_sql_sink::mapped::influx_emitted`] of the
/// layout under the lines) it is this output's own, shown unchecked; a line it does not write
/// gets no answer, so it shows as gone.
fn described(
    lines: &[kyubi_adapter_contract::adapter_sink::MappedLine],
    held: &std::collections::BTreeSet<(String, String)>,
    keys: Vec<kyubi_sql_sink::mapped::InfluxKey>,
    only: &[String],
    tags: &std::collections::BTreeSet<String>,
    fields: &std::collections::BTreeMap<String, std::collections::BTreeSet<String>>,
) -> Vec<kyubi_adapter_contract::adapter_sink::DescribedField> {
    use kyubi_adapter_contract::adapter_sink::DescribedField;
    keys.into_iter()
        .filter(|k| {
            k.field
                .split_once('.')
                .is_some_and(|(container, _)| only.iter().any(|o| o == container))
        })
        .map(|k| {
            if k.tag {
                return if tags.contains(&k.key) {
                    DescribedField::target(k.field, "string")
                } else {
                    DescribedField::created(k.field)
                };
            }
            match fields.get(&k.key) {
                Some(held) => {
                    let ours = flux_type(k.written);
                    let reported = held
                        .iter()
                        .find(|t| t.as_str() != ours)
                        .map_or(ours, String::as_str);
                    DescribedField::target(k.field, reported)
                }
                None => DescribedField::created(k.field),
            }
        })
        .chain(
            // Asked about no container: only the lines outside any.
            kyubi_adapter_contract::adapter_sink::asked(lines, &[])
                .filter(|l| held.contains(&(l.part.clone(), l.field.clone())))
                .map(|l| l.field.clone())
                .map(DescribedField::self_made),
        )
        .collect()
}
/// Owned HTTP write session. Fixed epoch requires an infinite-retention bucket.
#[derive(Default)]
pub struct Native {
    client: Option<reqwest::Client>,
    url: Option<reqwest::Url>,
    /// The configured endpoint every path is joined under (relatively).
    endpoint: Option<reqwest::Url>,
    log: Option<LogId>,
    credentials: CredentialValues,
    org: String,
    bucket: String,
    layout: Option<kyubi_sql_sink::layout::Layout>,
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
        _: Vec<MappingRow>,
        credentials: CredentialValues,
    ) -> Result<(), Error> {
        self.validate(s.clone()).await?;
        self.layout = Some(kyubi_sql_sink::layout::Layout::selected(&s)?);
        self.sent = kyubi_sink_process::sent::Sent::from_env()?;
        credential(&credentials, "token")?;
        let endpoint = kyubi_http_sink::endpoint(&s.values["endpoint"])?;
        self.url = Some(under(&endpoint, "api/v2/write")?);
        self.endpoint = Some(endpoint);
        self.client = Some(kyubi_http_sink::client(
            &DOCUMENTS.delivery().map_err(failure)?,
        )?);
        self.log = Some(log);
        self.site_name = kyubi_sql_sink::site_name();
        self.credentials = credentials;
        self.org = s.values["org"].clone();
        self.bucket = s.values["bucket"].clone();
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
    /// (a) Can it deliver: the bucket is there and this token may see it. (b) The keys the
    /// mapped lines land under, as the bucket holds them ([`described`]).
    async fn describe(
        &mut self,
        only: Vec<String>,
    ) -> Result<Vec<kyubi_adapter_contract::adapter_sink::DescribedField>, Error> {
        let d = describe_data()?;
        let client = self.client.as_ref().ok_or(Error::Io)?;
        let base = self.endpoint.as_ref().ok_or(Error::Io)?;
        let token = format!("Token {}", credential(&self.credentials, "token")?);
        let at = |path: &str| under(base, path);
        let read = |request: reqwest::RequestBuilder| async {
            kyubi_http_sink::confirmed_body(request, d.max_bytes)
                .await
                .map_err(|e| Error::Detail(format!("the bucket did not answer: {e}")))
        };
        let listed = read(
            client
                .get(at(&d.flux.buckets)?)
                .query(&[("org", self.org.as_str()), ("name", self.bucket.as_str())])
                .header("Authorization", &token),
        )
        .await?;
        let listed: serde_json::Value = serde_json::from_slice(&listed).map_err(failure)?;
        if !listed["buckets"]
            .as_array()
            .is_some_and(|b| b.iter().any(|b| b["name"] == self.bucket.as_str()))
        {
            return Err(Error::Detail(format!(
                "bucket {} does not exist in organisation {}, or this token cannot see it",
                self.bucket, self.org
            )));
        }
        let bucket = flux_text(&self.bucket)?;
        // Types are asked of the measurement the readings are written to, not bucket-wide:
        // another measurement may hold the same key with another type, and that is no break.
        let layout = self.layout.as_ref().ok_or(Error::Protocol)?;
        let measurement = flux_text(&layout.influx.measurement)?;
        let ask = |flux: &str| -> Result<reqwest::RequestBuilder, Error> {
            Ok(client
                .post(at(&d.flux.query)?)
                .query(&[("org", self.org.as_str())])
                .header("Authorization", &token)
                .header("Accept", "application/csv")
                .header("Content-Type", "application/vnd.flux")
                .body(
                    flux.replace("{bucket}", &bucket)
                        .replace("{measurement}", &measurement)
                        .replace("{start}", &d.start),
                ))
        };
        let tags = read(ask(&d.flux.tags)?).await?;
        let tags: std::collections::BTreeSet<String> =
            csv_pairs(&String::from_utf8_lossy(&tags), "_value", "_value")?
                .into_iter()
                .map(|(key, _)| key)
                .collect();
        let held = read(ask(&d.flux.fields)?).await?;
        let mut fields: std::collections::BTreeMap<String, std::collections::BTreeSet<String>> =
            std::collections::BTreeMap::new();
        for (key, kind) in csv_pairs(&String::from_utf8_lossy(&held), "_field", "_value")? {
            fields.entry(key).or_default().insert(kind);
        }
        let keys = kyubi_sql_sink::mapped::influx_keys(layout, &self.lines)?;
        let written = kyubi_sql_sink::mapped::influx_emitted(&kyubi_sql_sink::mapped::apply(
            layout,
            &self.lines,
        )?)?;
        Ok(described(
            &self.lines,
            &written,
            keys,
            &only,
            &tags,
            &fields,
        ))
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

        kyubi_sql_sink::mapped::preview::each(
            log,
            self.site_name.as_deref(),
            &envelopes,
            limit,
            |row| {
                let body = layout.influx_lines(row)?;
                Ok(kyubi_sink_process::preview::item(
                    format!("bucket {}", self.bucket),
                    kyubi_sink_process::preview::influx(&body, &lines),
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

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod describe_tests;
