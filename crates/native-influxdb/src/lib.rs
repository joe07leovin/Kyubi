//! InfluxDB v2 HTTP line protocol: every record is written as the CLR writer's typed row under
//! the output's `format` (a write profile of the `row` family), one line per row built by the
//! line protocol's own write side (`kyubi_clr::influx_line::write`). A replayed record is the same
//! point (its log and position are its tags), written again with the same values.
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
    writes_lines: false,
};
/// Exact native inventory.
pub fn manifest(
    path: String,
    hash: String,
    bytes: u64,
) -> Result<kyubi_adapter_contract::adapter::AdapterManifest, String> {
    let mut manifest = DOCUMENTS.manifest(path, hash, bytes)?;
    // Every record is written as the row its write profile writes (the CLR output layer); the
    // signed lines say which of its fields the contract maps, they never reshape it. It keeps
    // copies of what it sent.
    kyubi_sink_process::package::enable_arrived(&mut manifest)?;
    kyubi_sink_process::package::enable_preview(&mut manifest)?;
    // It asks its bucket what it holds, so its contract is checked before each batch.
    kyubi_sink_process::package::enable_describe(&mut manifest)?;
    kyubi_sink_context::enable(&mut manifest)?;
    Ok(manifest)
}

/// The output's writer: the write profile its `format` setting names among the ones this
/// package takes (`formats.toml`, data). Rows need no addressing: a row names its own table.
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
            include_str!("../../../connectors/native-influxdb/formats.toml"),
        )
        .map_err(Error::Detail)?,
        &DOCUMENTS.compatibility().map_err(Error::Detail)?.formats(),
    )
    .map_err(Error::Detail)
}

/// One row as the line its wire writes, or the record refused with why.
fn line(row: &kyubi_clr::output::TypedRow) -> Result<String, String> {
    kyubi_clr::influx_line::write(row).map_err(|e| e.to_string())
}

/// How this output asks its bucket what it holds (`connectors/native-influxdb/describe.toml`).
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Describe {
    dialect: String,
    start: String,
    max_bytes: std::num::NonZeroUsize,
    /// The write profile's name for this target (its `[native.<target>]` table).
    target: String,
    /// The bucket's type name for each type the profile names for this target.
    types: std::collections::BTreeMap<String, String>,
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

/// The bucket as it holds what a reading's row writes for each answered line (`answered`: the
/// mapped lines whose field the write profile writes, `Writer::answered`, the one answer for
/// every output). A tag is a tag key: held, it is a string; not held yet, the next write
/// creates it. A field reports the type the bucket holds (any type other than the one written
/// is reported, so the check sees the conflict), or is created by the next write. The line's
/// timestamp is not a key the bucket describes: this output's own, shown unchecked.
///
/// # Errors
/// The profile names a type for this target that the describe data has no bucket name for.
fn described(
    profile: &kyubi_clr::output::Compiled,
    answered: Vec<&kyubi_adapter_contract::adapter_sink::MappedLine>,
    d: &Describe,
    tags: &std::collections::BTreeSet<String>,
    fields: &std::collections::BTreeMap<String, std::collections::BTreeSet<String>>,
) -> Result<Vec<kyubi_adapter_contract::adapter_sink::DescribedField>, Error> {
    use kyubi_adapter_contract::adapter_sink::DescribedField;
    use kyubi_clr::output::Role;
    let mut out = Vec::new();
    for line in answered {
        let Some(rule) = profile
            .profile()
            .fields
            .iter()
            .find(|f| f.name == line.field)
        else {
            continue;
        };
        out.push(match rule.role {
            Some(Role::Time) => DescribedField::self_made(line.field.clone()),
            Some(Role::Tag) if tags.contains(&rule.name) => {
                DescribedField::target(line.field.clone(), "string")
            }
            Some(Role::Tag) => DescribedField::created(line.field.clone()),
            _ => {
                let ours = rule
                    .column_type
                    .and_then(|t| profile.native(&d.target, t))
                    .and_then(|native| d.types.get(native))
                    .ok_or_else(|| {
                        Error::Detail(format!(
                            "the bucket's type for {} is not known to this output",
                            rule.name
                        ))
                    })?;
                match fields.get(&rule.name) {
                    Some(held) => DescribedField::target(
                        line.field.clone(),
                        held.iter().find(|t| *t != ours).unwrap_or(ours).clone(),
                    ),
                    None => DescribedField::created(line.field.clone()),
                }
            }
        });
    }
    Ok(out)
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
    /// The output's writer: the write profile its `format` setting names, the only place a row
    /// is built.
    writer: Option<kyubi_clr::writer::Writer>,
    /// The signed contract's lines (the host sends them with every batch), for describe.
    lines: Vec<kyubi_adapter_contract::adapter_sink::MappedLine>,
    /// Copies of what was sent, for "What arrived".
    sent: Option<kyubi_sink_process::sent::Sent>,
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
        writer(&s)?;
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
        let mut writer = writer(&s)?;
        writer.open(log.clone());
        self.writer = Some(writer);
        self.sent = kyubi_sink_process::sent::Sent::from_env()?;
        credential(&credentials, "token")?;
        let endpoint = kyubi_http_sink::endpoint(&s.values["endpoint"])?;
        self.url = Some(under(&endpoint, "api/v2/write")?);
        self.endpoint = Some(endpoint);
        self.client = Some(kyubi_http_sink::client(
            &DOCUMENTS.delivery().map_err(failure)?,
        )?);
        self.log = Some(log);
        self.credentials = credentials;
        self.org = s.values["org"].clone();
        self.bucket = s.values["bucket"].clone();
        Ok(())
    }
    /// The batch's rows as lines, in one write: line protocol points are idempotent by their
    /// identity, so a write retried after a lost answer leaves the bucket as one write would. A
    /// record the format declares not sent writes nothing and is confirmed; the first record
    /// refused (by the format or by what the wire can carry) ends the batch: the records before
    /// it are written and it is reported refused, for the host to set aside.
    async fn deliver(&mut self, envelopes: Vec<Envelope>) -> Result<SeqId, Error> {
        let through = envelopes.last().ok_or(Error::Protocol)?.id();
        let writer = self.writer.as_ref().ok_or(Error::Protocol)?;
        let mut batch = writer.rows(&envelopes).map_err(failure)?;
        let mut body = String::new();
        let mut sent = Vec::new();
        let mut refused = batch.refused.clone();
        for (at, row) in &batch.items {
            match line(row) {
                Ok(text) => {
                    body.push_str(&text);
                    sent.push(kyubi_adapter_contract::adapter_sink::ArrivedItem {
                        place: self.bucket.clone(),
                        text,
                    });
                }
                Err(why) => {
                    refused = Some((*at, why));
                    break;
                }
            }
        }
        // Refused by the wire: the reader stops at that record, as a refusal by the format does.
        if let Some((at, _)) = &refused
            && batch.refused.as_ref().is_none_or(|(by, _)| by != at)
        {
            let upto = envelopes
                .iter()
                .position(|e| e.id() == *at)
                .ok_or(Error::Protocol)?;
            batch = writer.rows(&envelopes[..=upto]).map_err(failure)?;
        }
        if !body.is_empty() {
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
        if let Some(copies) = &self.sent {
            copies.record(sent)?;
        }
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
    /// (a) Can it deliver: the bucket is there and this token may see it. (b) The keys the
    /// mapped lines land under in the readings' measurement, as the bucket holds them
    /// ([`described`]).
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
        // Types are asked of the measurement the readings are written to (the profile's
        // readings table), not bucket-wide: another measurement may hold the same key with
        // another type, and that is no break.
        let writer = self.writer.as_ref().ok_or(Error::Protocol)?;
        let profile = writer.profile();
        let readings = profile
            .profile()
            .tables
            .as_ref()
            .map(|t| t.readings.clone())
            .ok_or_else(|| Error::Detail("this output's format names no readings table".into()))?;
        let measurement = flux_text(&readings)?;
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
        described(
            profile,
            writer.answered(kyubi_adapter_contract::adapter_sink::asked(
                &self.lines,
                &only,
            )),
            &d,
            &tags,
            &fields,
        )
    }
    async fn preview(
        &mut self,
        envelopes: Vec<Envelope>,
        lines: Vec<kyubi_adapter_contract::adapter_sink::MappedLine>,
        limit: std::num::NonZeroUsize,
    ) -> Result<(Vec<kyubi_adapter_contract::adapter_sink::PreviewItem>, u64), Error> {
        // The lines the delivery builds, by its own writer, without sending them; the writer's
        // reader is left as it was.
        use kyubi_sink_process::preview;
        let place = format!("bucket {}", self.bucket);
        let batch = self
            .writer
            .as_ref()
            .ok_or(Error::Protocol)?
            .rows(&envelopes)
            .map_err(failure)?;
        // A record the format declares not sent, or refuses, is shown as such, with why: never
        // hidden.
        let declared = batch
            .not_sent
            .iter()
            .map(|n| (n.at, preview::declared(n.at.get(), &n.kind, &n.why)));
        let refused = batch.refused.iter().map(|(at, why)| {
            let mut pieces = Vec::new();
            preview::push(&mut pieces, format!("refused, not sent: {why}"));
            (*at, preview::item(place.clone(), pieces))
        });
        let written = batch.items.iter().map(|(at, row)| {
            let mut pieces = match line(row) {
                Ok(text) => preview::influx(&text, &lines),
                Err(why) => {
                    let mut pieces = Vec::new();
                    preview::push(&mut pieces, format!("refused, not sent: {why}"));
                    pieces
                }
            };
            for loss in row.losses() {
                preview::push(
                    &mut pieces,
                    format!("\nno value for {}: {}", loss.field, loss.reason),
                );
            }
            (*at, preview::item(place.clone(), pieces))
        });
        let mut items: Vec<_> = declared.chain(refused).chain(written).collect();
        let more = items.len().saturating_sub(limit.get());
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
