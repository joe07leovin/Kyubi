//! Configurable read-only reader for HTTP JSON APIs that list business records.
//! Transport, traversal, mapping and delivery are the shared ingest mechanisms;
//! this package only plans list requests, selects records and reads paging data.
use kyubi_core::{
    adapter::*,
    business::{IdentityPart, Revision},
    connection_setup::SetupAdapter,
};
use kyubi_ingest_json::{
    business_reader::Limits,
    plugin::read::{DecodedPage, PageBinding},
    plugin::{Operation, ProtocolError},
    snapshot::{JsonSnapshot, SnapshotSettings},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{num::NonZeroUsize, path::Path};

/// Operator-owned field table for the example record system, never a host default.
pub const MAPPING: &[u8] = include_bytes!("../../../connectors/native-rest-business/mapping.json");
/// Operator-owned example settings: list path, selectors and paging.
pub const SETTINGS: &str = include_str!("../../../connectors/native-rest-business/settings.json");

/// Explicit source and runtime budgets.
pub fn policy() -> Result<Limits, String> {
    toml::from_str(include_str!(
        "../../../connectors/native-rest-business/policy.toml"
    ))
    .map_err(|e| e.to_string())
}

/// One fixed query parameter sent with the first list request.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Param {
    /// Exact parameter name.
    pub name: String,
    /// Exact parameter value.
    pub value: String,
}

/// How the far side splits the list into pages. Each walk is bounded by the
/// policy's traversal page budget; a repeated position fails visibly.
#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "style", rename_all = "snake_case", deny_unknown_fields)]
pub enum Paging {
    /// One response holds the whole list.
    None,
    /// A JSON pointer to the next link; null, absent or empty ends the walk.
    NextLink {
        /// Pointer into the response to the next link.
        next: String,
        /// Origin (`https://host:port`) allowed in absolute links; relative
        /// links need none. Links to any other origin are refused.
        #[serde(default)]
        origin: Option<String>,
    },
    /// Page number and page size query parameters.
    Page {
        /// Page-number parameter name.
        page_param: String,
        /// Page-size parameter name.
        size_param: String,
        /// Requested size, at most the policy's page entity budget.
        size: NonZeroUsize,
        /// Number of the first page (usually 0 or 1).
        first: u64,
        /// Pointer to the page number the response says it holds.
        position: String,
    },
    /// Offset and limit query parameters.
    Offset {
        /// Offset parameter name.
        offset_param: String,
        /// Limit parameter name.
        limit_param: String,
        /// Requested limit, at most the policy's page entity budget.
        limit: NonZeroUsize,
        /// Pointer to the offset the response says it starts at.
        position: String,
    },
}

/// Header token by reference. The value is resolved by the collecting host only.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Auth {
    /// Header name, for example `Authorization` or `X-Api-Key`.
    pub header: String,
    /// Word placed before the token with one space, for example `Bearer`.
    #[serde(default)]
    pub prefix: Option<String>,
    /// Credential reference `provider:name`, never the token.
    pub token: String,
}

/// Operator settings; see connectors/native-rest-business/settings.json.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RestSettings {
    /// Dataset namespace.
    pub scope: String,
    /// Connection instance.
    pub instance: String,
    /// Entity kind declared by the operator.
    pub entity_kind: String,
    /// Path segments of the list resource below the base URL.
    pub list_path: Vec<String>,
    /// Fixed query parameters of the first request.
    #[serde(default)]
    pub query: Vec<Param>,
    /// JSON pointer to the record array (or one object); empty selects the root.
    pub records: String,
    /// JSON pointer inside each record to its id.
    pub identity: String,
    /// JSON pointer inside each record to a native revision; empty uses the
    /// SHA-256 of the record bytes.
    #[serde(default)]
    pub revision: String,
    /// Paging style.
    pub paging: Paging,
    /// Optional header token by reference.
    #[serde(default)]
    pub auth: Option<Auth>,
    /// Loopback ingress address of the collecting host (added by the operator).
    #[serde(default)]
    pub ingress: Option<String>,
}

impl RestSettings {
    /// Parse and check settings against the package policy.
    pub fn parse(value: &Value, limits: &Limits) -> Result<Self, String> {
        let settings: Self =
            serde_json::from_value(value.clone()).map_err(|_| "Invalid settings")?;
        if settings.list_path.is_empty() {
            return Err("Settings need a list path".into());
        }
        let entities = limits.page.entities.get();
        match &settings.paging {
            Paging::Page { size, .. } if size.get() > entities => {
                return Err("Page size exceeds the policy page budget".into());
            }
            Paging::Offset { limit, .. } if limit.get() > entities => {
                return Err("Page limit exceeds the policy page budget".into());
            }
            _ => {}
        }
        if let Some(auth) = &settings.auth {
            kyubi_core::credentials::reference_parts(&auth.token)
                .map_err(|_| "Token must be a provider:name reference")?;
            if auth.header.is_empty() {
                return Err("Token header name is empty".into());
            }
        }
        Ok(settings)
    }
}

/// The installed package advertises the existing business-v1 capability.
pub fn manifest(path: String, sha256: String, bytes: u64) -> Result<AdapterManifest, String> {
    let setup: SetupAdapter = toml::from_str(include_str!(
        "../../../connectors/native-rest-business/setup.toml"
    ))
    .map_err(|e| e.to_string())?;
    let mut manifest = AdapterManifest::native(
        setup,
        PackageFile {
            path,
            sha256,
            bytes,
        },
        env!("CARGO_PKG_VERSION"),
        "business-v1",
        ResourceKind::Business,
    )?;
    manifest.capabilities = vec![ReadCapability::BusinessPages];
    manifest.protocols = vec!["rest-json-records".into()];
    Ok(manifest)
}

/// Exact profile hash covers settings and mapping bytes.
pub fn binding(settings: &Value) -> Result<PageBinding, String> {
    let part = |key: &str| {
        IdentityPart::new(settings[key].as_str().ok_or("Missing binding")?)
            .map_err(|e| e.to_string())
    };
    let digest = serde_json::to_vec(&json!({"settings":settings,"mapping":std::str::from_utf8(MAPPING).map_err(|_|"Invalid mapping")?})).map_err(|e|e.to_string())?;
    Ok(PageBinding {
        scope: part("scope")?,
        instance: part("instance")?,
        entity_kind: part("entity_kind")?,
        config_digest: kyubi_core::business::payload_digest(&digest).map_err(|e| e.to_string())?,
    })
}

/// Relative GET plan for one page; `cursor` is the token this package returned.
pub fn plan(settings: &RestSettings, cursor: Option<&str>) -> Result<Value, String> {
    let fixed = || {
        settings
            .query
            .iter()
            .map(|p| (p.name.clone(), p.value.clone()))
            .collect::<Vec<_>>()
    };
    let query = match (&settings.paging, cursor) {
        (Paging::None, None) => fixed(),
        (Paging::None, Some(_)) => return Err("Unpaged list has no continuation".into()),
        (Paging::NextLink { .. }, None) => fixed(),
        // The link's query is the server's complete continuation.
        (Paging::NextLink { .. }, Some(token)) => parse_query(token)?,
        (
            Paging::Page {
                page_param,
                size_param,
                size,
                first,
                ..
            },
            cursor,
        ) => {
            let page = cursor.map_or(Ok(*first), number)?;
            let mut query = fixed();
            query.push((page_param.clone(), page.to_string()));
            query.push((size_param.clone(), size.to_string()));
            query
        }
        (
            Paging::Offset {
                offset_param,
                limit_param,
                limit,
                ..
            },
            cursor,
        ) => {
            let offset = cursor.map_or(Ok(0), number)?;
            let mut query = fixed();
            query.push((offset_param.clone(), offset.to_string()));
            query.push((limit_param.clone(), limit.to_string()));
            query
        }
    };
    Ok(json!({
        "path": settings.list_path,
        "query": query.into_iter().map(|(name, value)| json!({"name":name,"value":value})).collect::<Vec<_>>(),
    }))
}

fn number(text: &str) -> Result<u64, String> {
    text.parse::<u64>()
        .ok()
        .filter(|n| n.to_string() == text)
        .ok_or_else(|| "Invalid continuation".into())
}

/// Decode one page: shared record selection, then optional native revision and
/// the next position. Exact record bytes are kept; nothing is reserialized.
pub fn decode(
    settings: &RestSettings,
    binding: PageBinding,
    limits: &Limits,
    body: &[u8],
) -> Result<DecodedPage, String> {
    let snapshot = JsonSnapshot::new(
        SnapshotSettings {
            records: settings.records.clone(),
            identity: settings.identity.clone(),
        },
        binding,
        limits.page,
        limits.mapping.path_depth,
    )
    .map_err(|e| e.to_string())?;
    let mut page = snapshot.decode(body).map_err(|e| e.to_string())?;
    if !settings.revision.is_empty() {
        for entry in &mut page.submissions {
            let record: Value =
                serde_json::from_slice(&entry.payload).map_err(|_| "Invalid record")?;
            let value = match record.pointer(&settings.revision) {
                Some(Value::String(text)) => text.clone(),
                Some(Value::Number(n)) if n.is_i64() || n.is_u64() => n.to_string(),
                _ => return Err("Record has no usable revision field".into()),
            };
            entry.identity.revision =
                Revision::Native(IdentityPart::new(value).map_err(|e| e.to_string())?);
        }
    }
    let count = page.submissions.len();
    let root: Value = serde_json::from_slice(body).map_err(|_| "Invalid page")?;
    let position = |pointer: &str| {
        root.pointer(pointer)
            .and_then(Value::as_u64)
            .ok_or_else(|| "Page does not state its position".to_string())
    };
    // Only an empty page ends page/offset walks: a server that caps the page
    // size below the request would otherwise be read short without notice.
    page.next_token = match &settings.paging {
        Paging::None => None,
        Paging::NextLink { next, origin } => match root.pointer(next) {
            None | Some(Value::Null) => None,
            Some(Value::String(link)) if link.is_empty() => None,
            Some(Value::String(link)) => {
                Some(link_query(link, &settings.list_path, origin.as_deref())?)
            }
            Some(_) => return Err("Next link is not text".into()),
        },
        Paging::Page { position: at, .. } if count > 0 => Some(
            position(at)?
                .checked_add(1)
                .ok_or("Page overflow")?
                .to_string(),
        ),
        Paging::Offset { position: at, .. } if count > 0 => Some(
            position(at)?
                .checked_add(count as u64)
                .ok_or("Offset overflow")?
                .to_string(),
        ),
        Paging::Page { .. } | Paging::Offset { .. } => None,
    };
    if page
        .next_token
        .as_ref()
        .is_some_and(|t| t.len() > limits.page.continuation_bytes.get())
    {
        return Err("Continuation exceeds its budget".into());
    }
    Ok(page)
}

/// Accept a next link only for the same list resource and an allowed origin;
/// keep its encoded query as the continuation token.
pub fn link_query(
    link: &str,
    list_path: &[String],
    origin: Option<&str>,
) -> Result<String, String> {
    if link
        .chars()
        .any(|c| c.is_control() || c == '#' || c == '\\')
    {
        return Err("Next link is malformed".into());
    }
    let rest = if let Some(after) = link
        .strip_prefix("https://")
        .or_else(|| link.strip_prefix("http://"))
    {
        let end = after.find(['/', '?']).unwrap_or(after.len());
        let link_origin = &link[..link.len() - after.len() + end];
        if origin.map(|o| o.trim_end_matches('/')) != Some(link_origin) {
            return Err("Next link leaves the configured origin".into());
        }
        &after[end..]
    } else {
        link
    };
    let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
    let resource = format!("/{}", list_path.join("/"));
    if !path.is_empty() && !path.ends_with(&resource) {
        return Err("Next link names another resource".into());
    }
    if query.is_empty() {
        return Err("Next link has no continuation".into());
    }
    parse_query(query)?;
    Ok(query.into())
}

/// Decode an `application/x-www-form-urlencoded` query into exact pairs.
pub fn parse_query(query: &str) -> Result<Vec<(String, String)>, String> {
    query
        .split('&')
        .filter(|part| !part.is_empty())
        .map(|part| {
            let (name, value) = part.split_once('=').unwrap_or((part, ""));
            let name = unescape(name)?;
            if name.is_empty() {
                return Err("Empty query name".into());
            }
            Ok((name, unescape(value)?))
        })
        .collect()
}

fn unescape(text: &str) -> Result<String, String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => out.push(b' '),
            b'%' => {
                let hex = bytes
                    .get(i + 1..i + 3)
                    .and_then(|h| std::str::from_utf8(h).ok())
                    .and_then(|h| u8::from_str_radix(h, 16).ok())
                    .ok_or("Invalid escape")?;
                out.push(hex);
                i += 2;
            }
            byte => out.push(byte),
        }
        i += 1;
    }
    String::from_utf8(out).map_err(|_| "Invalid UTF-8 in query".into())
}

/// Package-specific plan/selector interpretation on the shared process protocol.
pub fn dispatch(operation: Operation, params: Value) -> Result<Value, ProtocolError> {
    let invalid = |_| ProtocolError::Document;
    match operation {
        Operation::Describe => Ok(
            json!({"plugin_id":"native-rest-business","plugin_version":env!("CARGO_PKG_VERSION"),"capabilities":["plan_read","decode_page"]}),
        ),
        Operation::PlanRead => {
            let limits = policy().map_err(invalid)?;
            let settings = RestSettings::parse(&params["settings"], &limits).map_err(invalid)?;
            plan(&settings, params["cursor"].as_str()).map_err(invalid)
        }
        Operation::DecodePage => {
            let limits = policy().map_err(invalid)?;
            let settings = RestSettings::parse(&params["settings"], &limits).map_err(invalid)?;
            let binding = binding(&params["settings"]).map_err(invalid)?;
            let body = params["body"]
                .as_str()
                .ok_or(ProtocolError::Document)?
                .as_bytes();
            let page = decode(&settings, binding, &limits, body).map_err(invalid)?;
            let submissions = page
                .submissions
                .iter()
                .map(|entry| {
                    let bytes = entry.encode().map_err(|_| ProtocolError::Document)?;
                    serde_json::from_slice::<Value>(&bytes).map_err(|_| ProtocolError::Document)
                })
                .collect::<Result<Vec<_>, _>>()?;
            Ok(json!({"submissions":submissions,"next_token":page.next_token}))
        }
    }
}

/// Paging style served by the loopback simulator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SimPaging {
    /// Whole list in one response.
    None,
    /// `?cursor=N`, two records per page, `links.next` holds the next link.
    NextLink,
    /// `?page=N&size=S` (first page 1), echoes `page` and `size`.
    Page,
    /// `?offset=N&limit=L`, echoes `offset` and `limit`.
    Offset,
}
impl std::str::FromStr for SimPaging {
    type Err = String;
    fn from_str(text: &str) -> Result<Self, String> {
        Ok(match text {
            "none" => Self::None,
            "next_link" => Self::NextLink,
            "page" => Self::Page,
            "offset" => Self::Offset,
            _ => return Err("Paging is none, next_link, page or offset".into()),
        })
    }
}

/// Loopback record system. `record` is the editable file (one object or an
/// array); `also` adds fixed records after it. Only GET is answered.
pub struct Simulator {
    /// Editable record file.
    pub record: std::path::PathBuf,
    /// Optional fixed records appended after `record`.
    pub also: Option<std::path::PathBuf>,
    /// Paging style.
    pub paging: SimPaging,
    /// Required `Authorization: Bearer` value, if any.
    pub token: Option<String>,
}

/// Bind a numeric loopback address and serve until stopped.
pub async fn simulate(address: &str, simulator: Simulator) -> Result<(), String> {
    let address: std::net::SocketAddr = address.parse().map_err(|_| "Invalid simulator address")?;
    if !address.ip().is_loopback() {
        return Err("Simulator requires loopback".into());
    }
    let listener = tokio::net::TcpListener::bind(address)
        .await
        .map_err(|e| e.to_string())?;
    println!(
        "READY http://{}/",
        listener.local_addr().map_err(|e| e.to_string())?
    );
    serve(listener, simulator).await
}

/// Existing-listener variant for race-free disposable tests.
pub async fn serve(listener: tokio::net::TcpListener, simulator: Simulator) -> Result<(), String> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let limits = policy()?;
    loop {
        let (mut stream, _) = listener.accept().await.map_err(|e| e.to_string())?;
        let exchange = async {
            let mut header = Vec::new();
            loop {
                if header.len() >= limits.http.response_header_bytes.get() {
                    return Err("Simulator request budget".to_owned());
                }
                header.push(stream.read_u8().await.map_err(|e| e.to_string())?);
                if header.ends_with(b"\r\n\r\n") {
                    break;
                }
            }
            let (status, body) = match respond(&simulator, &header, &limits) {
                Ok(body) => ("200 OK", body),
                Err(status) => (status, Vec::new()),
            };
            stream
                .write_all(
                    format!(
                        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    )
                    .as_bytes(),
                )
                .await
                .map_err(|e| e.to_string())?;
            stream.write_all(&body).await.map_err(|e| e.to_string())
        };
        let _ = tokio::time::timeout(
            std::time::Duration::from_millis(limits.http.timeout_ms.get()),
            exchange,
        )
        .await;
    }
}

fn respond(sim: &Simulator, header: &[u8], limits: &Limits) -> Result<Vec<u8>, &'static str> {
    const BAD: &str = "400 Bad Request";
    let text = std::str::from_utf8(header).map_err(|_| BAD)?;
    let mut lines = text.split("\r\n");
    let target = lines
        .next()
        .and_then(|line| line.strip_prefix("GET "))
        .and_then(|line| line.strip_suffix(" HTTP/1.1"))
        .ok_or("405 Method Not Allowed")?;
    if let Some(token) = &sim.token {
        let expected = format!("Bearer {token}");
        let given = lines.find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.eq_ignore_ascii_case("authorization")
                .then(|| value.trim())
        });
        if given != Some(expected.as_str()) {
            return Err("401 Unauthorized");
        }
    }
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    if path != "/records" {
        return Err("404 Not Found");
    }
    let query = parse_query(query).map_err(|_| BAD)?;
    let param = |name: &str| {
        query
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.parse::<usize>().map_err(|_| BAD))
            .transpose()
    };
    let mut records = load(&sim.record, limits).map_err(|_| "500 Internal Server Error")?;
    if let Some(also) = &sim.also {
        records.extend(load(also, limits).map_err(|_| "500 Internal Server Error")?);
    }
    let slice = |start: usize, count: usize| {
        records
            .iter()
            .skip(start)
            .take(count)
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join(",")
    };
    let body = match sim.paging {
        SimPaging::None => format!("{{\"items\":[{}]}}", slice(0, records.len())),
        SimPaging::NextLink => {
            let start = param("cursor")?.unwrap_or(0);
            let end = start + 2;
            let next = if end < records.len() {
                format!("\"/records?cursor={end}\"")
            } else {
                "null".into()
            };
            format!(
                "{{\"items\":[{}],\"links\":{{\"next\":{next}}}}}",
                slice(start, 2)
            )
        }
        SimPaging::Page => {
            let page = param("page")?.filter(|p| *p >= 1).ok_or(BAD)?;
            let size = param("size")?.filter(|s| *s >= 1).ok_or(BAD)?;
            format!(
                "{{\"items\":[{}],\"page\":{page},\"size\":{size}}}",
                slice((page - 1).saturating_mul(size), size)
            )
        }
        SimPaging::Offset => {
            let offset = param("offset")?.ok_or(BAD)?;
            let limit = param("limit")?.filter(|l| *l >= 1).ok_or(BAD)?;
            format!(
                "{{\"items\":[{}],\"offset\":{offset},\"limit\":{limit}}}",
                slice(offset, limit)
            )
        }
    };
    if body.len() > limits.http.response_bytes.get() {
        return Err("500 Internal Server Error");
    }
    Ok(body.into_bytes())
}

/// Exact record slices of a file holding one object or an array of objects.
fn load(path: &Path, limits: &Limits) -> Result<Vec<String>, String> {
    use std::io::Read;
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .map_err(|e| e.to_string())?
        .take(limits.http.response_bytes.get() as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() > limits.http.response_bytes.get() {
        return Err("Record file exceeds the budget".into());
    }
    let text = std::str::from_utf8(&bytes)
        .map_err(|e| e.to_string())?
        .trim();
    if text.starts_with('[') {
        let items: Vec<&serde_json::value::RawValue> =
            serde_json::from_str(text).map_err(|e| e.to_string())?;
        Ok(items.into_iter().map(|raw| raw.get().to_owned()).collect())
    } else {
        let raw: &serde_json::value::RawValue =
            serde_json::from_str(text).map_err(|e| e.to_string())?;
        Ok(vec![raw.get().to_owned()])
    }
}
