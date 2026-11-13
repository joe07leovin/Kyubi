//! Generic read-only reader for HTTP JSON APIs that list business records.
//! A vendor is a profile folder of data (settings, mapping, citations,
//! fixtures) read at run time; nothing here names a vendor. Transport,
//! traversal, mapping and delivery are the shared ingest mechanisms; this
//! package plans list requests, logs in when a profile says so, selects
//! records and reads paging data.
pub mod host;
pub mod simulator;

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
use std::{collections::BTreeMap, num::NonZeroUsize};

/// Explicit source and runtime budgets of the generic package.
pub fn policy() -> Result<Limits, String> {
    toml::from_str(include_str!(
        "../../../connectors/native-rest-business/policy.toml"
    ))
    .map_err(|e| e.to_string())
}

/// One fixed query parameter.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Param {
    /// Exact parameter name.
    pub name: String,
    /// Exact parameter value; `{var}` names a profile variable.
    pub value: String,
}

/// HTTP Basic from two references.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Basic {
    /// Reference to the user name.
    pub user: String,
    /// Reference to the password.
    pub password: String,
}

/// One request header. Exactly one of `value` (plain, never a secret),
/// `reference` (a `provider:name` credential reference, optionally after a
/// word such as `Bearer`) or `basic` is given.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Header {
    /// Header name.
    pub name: String,
    /// Plain value from settings (for example a user-agent name).
    #[serde(default)]
    pub value: Option<String>,
    /// Credential reference; the value is resolved by the collecting host only.
    #[serde(default)]
    pub reference: Option<String>,
    /// Word placed before the resolved reference with one space.
    #[serde(default)]
    pub prefix: Option<String>,
    /// HTTP Basic from a user and a password reference.
    #[serde(default)]
    pub basic: Option<Basic>,
}
impl Header {
    fn check(&self) -> Result<(), String> {
        if self.name.is_empty() {
            return Err("Header name is empty".into());
        }
        let reference = |r: &str| {
            kyubi_core::credentials::reference_parts(r)
                .map(|_| ())
                .map_err(|_| format!("Header {} needs a provider:name reference", self.name))
        };
        match (&self.value, &self.reference, &self.basic) {
            (Some(_), None, None) if self.prefix.is_none() => Ok(()),
            (None, Some(r), None) => reference(r),
            (None, None, Some(b)) if self.prefix.is_none() => {
                reference(&b.user)?;
                reference(&b.password)
            }
            _ => Err(format!(
                "Header {} needs exactly one of value, reference or basic",
                self.name
            )),
        }
    }
}

/// Where page fields go.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    /// Query parameters.
    #[default]
    Query,
    /// Top-level fields of the JSON request body (POST queries only).
    Body,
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
    /// Page number and page size.
    Page {
        /// Page-number field name.
        page_param: String,
        /// Page-size field name.
        size_param: String,
        /// Requested size, at most the policy's page entity budget.
        size: NonZeroUsize,
        /// Number of the first page (usually 0 or 1).
        first: u64,
        /// Pointer to the page number the response says it holds; without
        /// it, the number this package asked for.
        #[serde(default)]
        position: Option<String>,
        /// Pointer whose presence says another page exists; without it only
        /// an empty page ends the walk.
        #[serde(default)]
        more: Option<String>,
        /// Send the page number on the first request too (default). False:
        /// the first request carries only the size.
        #[serde(default = "yes")]
        send_first: bool,
        /// Query or body.
        #[serde(default)]
        place: Place,
    },
    /// Offset and limit.
    Offset {
        /// Offset field name.
        offset_param: String,
        /// Limit field name.
        limit_param: String,
        /// Requested limit, at most the policy's page entity budget.
        limit: NonZeroUsize,
        /// Pointer to the offset the response says it starts at; without
        /// it, the offset this package asked for.
        #[serde(default)]
        position: Option<String>,
        /// Pointer to the total record count; when stated, the walk ends at
        /// it and a page past it is refused.
        #[serde(default)]
        total: Option<String>,
        /// Query or body.
        #[serde(default)]
        place: Place,
    },
}
fn yes() -> bool {
    true
}

/// A response field that must hold an exact value, else the page (or login)
/// is refused; `message` points to the far side's explanation.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Accept {
    /// Pointer to the field.
    pub pointer: String,
    /// Exact required value.
    pub equals: Value,
    /// Pointer to a text explanation shown when refused.
    #[serde(default)]
    pub message: Option<String>,
}
impl Accept {
    /// `Ok` when the field holds the value; otherwise the far side's message.
    pub fn check(&self, root: &Value) -> Result<(), String> {
        if root.pointer(&self.pointer) == Some(&self.equals) {
            return Ok(());
        }
        let said = self
            .message
            .as_deref()
            .and_then(|p| root.pointer(p))
            .and_then(Value::as_str)
            .map(shown)
            .unwrap_or_default();
        Err(format!(
            "response field {} is not {}{}",
            self.pointer,
            self.equals,
            if said.is_empty() {
                String::new()
            } else {
                format!(" (far side says: {said})")
            }
        ))
    }
}

/// Far-side text made safe to print: control characters dropped, bounded.
pub fn shown(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).take(200).collect()
}

/// When a documented refusal applies.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    /// Login and data requests.
    #[default]
    Any,
    /// The login request only.
    Login,
    /// Data requests only.
    Read,
}

/// A documented refusal status with the operator-facing explanation.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Refusal {
    /// HTTP status.
    pub status: u16,
    /// Shown when this status answers.
    pub message: String,
    /// Which requests it applies to.
    #[serde(default)]
    pub stage: Stage,
}

/// A login request that returns a token and the server address every later
/// call goes to.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Login {
    /// Path segments below the endpoint.
    pub path: Vec<String>,
    /// Headers sent only with the login (for example user and password
    /// references).
    #[serde(default)]
    pub headers: Vec<Header>,
    /// Field that must hold an exact value in the login answer.
    #[serde(default)]
    pub accept: Option<Accept>,
    /// Pointer to the token, sent afterwards as `Authorization: Bearer`.
    pub token: String,
    /// Pointer to the server address; empty keeps the endpoint.
    #[serde(default)]
    pub server: String,
    /// Path segments added below the returned server address.
    #[serde(default)]
    pub server_path: Vec<String>,
    /// Allowed server origins (`https://host[:port]`); empty allows any
    /// HTTPS origin, printed before use.
    #[serde(default)]
    pub servers: Vec<String>,
}

/// HTTP method of the list request.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Method {
    /// GET with query parameters.
    #[default]
    Get,
    /// POST with a JSON body built from `body`.
    Post,
}

/// Profile settings; see connectors/native-rest-business/README.md.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RestSettings {
    /// Profile name (`folder/part`), part of the profile digest.
    #[serde(default)]
    pub profile: String,
    /// Dataset namespace.
    pub scope: String,
    /// Connection instance.
    pub instance: String,
    /// Entity kind declared by the profile.
    pub entity_kind: String,
    /// Named texts used as `{name}` in paths, values, the body and pointers.
    #[serde(default)]
    pub vars: BTreeMap<String, String>,
    /// GET (default) or POST.
    #[serde(default)]
    pub method: Method,
    /// Path segments of the list resource below the base URL.
    pub list_path: Vec<String>,
    /// Fixed query parameters of the first request.
    #[serde(default)]
    pub query: Vec<Param>,
    /// JSON body template of a POST query; page fields are added by the pager.
    #[serde(default)]
    pub body: Option<Value>,
    /// JSON pointer to the record array (or one object); empty selects the root.
    pub records: String,
    /// JSON pointer inside each record to its id.
    pub identity: String,
    /// JSON pointer inside each record to a native revision; empty uses the
    /// SHA-256 of the record bytes.
    #[serde(default)]
    pub revision: String,
    /// Field every page must hold, else the page is refused.
    #[serde(default)]
    pub accept: Option<Accept>,
    /// Paging style.
    pub paging: Paging,
    /// Headers of every request (plain values or references).
    #[serde(default)]
    pub headers: Vec<Header>,
    /// Optional login step.
    #[serde(default)]
    pub login: Option<Login>,
    /// Documented refusal statuses and what to tell the operator.
    #[serde(default)]
    pub refusals: Vec<Refusal>,
    /// SHA-256 of the mapping bytes, set by the collecting host.
    #[serde(default)]
    pub mapping_sha256: Option<String>,
    /// Loopback ingress address of the collecting host (added by the operator).
    #[serde(default)]
    pub ingress: Option<String>,
}

impl RestSettings {
    /// Parse and check settings against the package policy.
    pub fn parse(value: &Value, limits: &Limits) -> Result<Self, String> {
        let settings: Self =
            serde_json::from_value(value.clone()).map_err(|e| format!("Invalid settings: {e}"))?;
        if settings.list_path.is_empty() {
            return Err("Settings need a list path".into());
        }
        for name in settings.vars.keys() {
            if name.is_empty() || !name.bytes().all(|b| b.is_ascii_lowercase() || b == b'_') {
                return Err("Variable names are lower-case letters and _".into());
            }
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
        let body_paging = matches!(
            settings.paging,
            Paging::Page {
                place: Place::Body,
                ..
            } | Paging::Offset {
                place: Place::Body,
                ..
            }
        );
        match settings.method {
            Method::Get if settings.body.is_some() || body_paging => {
                return Err("A body is only sent with a POST query".into());
            }
            Method::Post if !settings.body.as_ref().is_some_and(Value::is_object) => {
                return Err("A POST query needs a JSON object body".into());
            }
            _ => {}
        }
        for header in settings
            .headers
            .iter()
            .chain(settings.login.iter().flat_map(|l| l.headers.iter()))
        {
            header.check()?;
        }
        if let Some(login) = &settings.login
            && (login.path.is_empty() || login.token.is_empty())
        {
            return Err("A login needs a path and a token pointer".into());
        }
        // Every `{name}` used must be defined.
        settings.list_path()?;
        settings.records_pointer()?;
        settings.fixed_query()?;
        if let Some(body) = &settings.body {
            settings.fill(body)?;
        }
        Ok(settings)
    }
    /// Replace `{name}` with profile variables.
    pub fn text(&self, template: &str) -> Result<String, String> {
        expand(template, &self.vars, |v| v.to_owned())
    }
    /// List path with variables filled.
    pub fn list_path(&self) -> Result<Vec<String>, String> {
        self.list_path.iter().map(|s| self.text(s)).collect()
    }
    /// Records pointer with variables filled as escaped pointer tokens.
    pub fn records_pointer(&self) -> Result<String, String> {
        expand(&self.records, &self.vars, |v| {
            v.replace('~', "~0").replace('/', "~1")
        })
    }
    fn fixed_query(&self) -> Result<Vec<(String, String)>, String> {
        self.query
            .iter()
            .map(|p| Ok((p.name.clone(), self.text(&p.value)?)))
            .collect()
    }
    fn fill(&self, value: &Value) -> Result<Value, String> {
        Ok(match value {
            Value::String(s) => Value::String(self.text(s)?),
            Value::Array(items) => Value::Array(
                items
                    .iter()
                    .map(|v| self.fill(v))
                    .collect::<Result<_, _>>()?,
            ),
            Value::Object(map) => Value::Object(
                map.iter()
                    .map(|(k, v)| Ok((k.clone(), self.fill(v)?)))
                    .collect::<Result<_, String>>()?,
            ),
            other => other.clone(),
        })
    }
    /// Refusal explanation for a status at a stage.
    pub fn refusal(&self, status: u16, stage: Stage) -> Option<&str> {
        self.refusals
            .iter()
            .find(|r| r.status == status && (r.stage == Stage::Any || r.stage == stage))
            .map(|r| r.message.as_str())
    }
}

fn expand(
    template: &str,
    vars: &BTreeMap<String, String>,
    escape: impl Fn(&str) -> String,
) -> Result<String, String> {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let end = after.find('}').ok_or("Unclosed {variable}")?;
        let name = &after[..end];
        let value = vars
            .get(name)
            .ok_or_else(|| format!("Unknown variable {{{name}}}"))?;
        out.push_str(&escape(value));
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

/// The installed package advertises the existing business-v1 capability. One
/// installed package serves every profile: the profile is the settings and
/// mapping handed to `--collect`, covered by the profile digest.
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

/// Settings as the host hands them to the plugin: with the mapping's SHA-256.
pub fn with_mapping(settings: &Value, mapping: &[u8]) -> Result<Value, String> {
    let mut settings = settings.clone();
    let fields = settings
        .as_object_mut()
        .ok_or("Settings are not an object")?;
    let digest = kyubi_core::business::payload_digest(mapping).map_err(|e| e.to_string())?;
    fields.insert("mapping_sha256".into(), json!(digest.to_string()));
    Ok(settings)
}

/// Exact profile hash covers the settings (without the host's delivery
/// address) and the mapping bytes' SHA-256.
pub fn binding(settings: &Value) -> Result<PageBinding, String> {
    let part = |key: &str| {
        IdentityPart::new(settings[key].as_str().ok_or("Missing binding")?)
            .map_err(|e| e.to_string())
    };
    if !settings["mapping_sha256"].is_string() {
        return Err("Settings carry no mapping digest".into());
    }
    let mut source = settings.clone();
    if let Some(fields) = source.as_object_mut() {
        fields.remove("ingress");
    }
    let digest = serde_json::to_vec(&source).map_err(|e| e.to_string())?;
    Ok(PageBinding {
        scope: part("scope")?,
        instance: part("instance")?,
        entity_kind: part("entity_kind")?,
        config_digest: kyubi_core::business::payload_digest(&digest).map_err(|e| e.to_string())?,
    })
}

/// Page fields the pager adds for `cursor`.
fn page_fields(
    settings: &RestSettings,
    cursor: Option<&str>,
) -> Result<Vec<(String, u64)>, String> {
    Ok(match (&settings.paging, cursor) {
        (Paging::None, None) | (Paging::NextLink { .. }, _) => vec![],
        (Paging::None, Some(_)) => return Err("Unpaged list has no continuation".into()),
        (
            Paging::Page {
                page_param,
                size_param,
                size,
                first,
                send_first,
                ..
            },
            cursor,
        ) => {
            let page = cursor.map_or(Ok(*first), number)?;
            let mut fields = vec![];
            if cursor.is_some() || *send_first {
                fields.push((page_param.clone(), page));
            }
            fields.push((size_param.clone(), size.get() as u64));
            fields
        }
        (
            Paging::Offset {
                offset_param,
                limit_param,
                limit,
                ..
            },
            cursor,
        ) => vec![
            (offset_param.clone(), cursor.map_or(Ok(0), number)?),
            (limit_param.clone(), limit.get() as u64),
        ],
    })
}

fn place(paging: &Paging) -> Place {
    match paging {
        Paging::Page { place, .. } | Paging::Offset { place, .. } => *place,
        _ => Place::Query,
    }
}

/// Relative plan for one page; `cursor` is the token this package returned.
/// The plan carries the path and query only; a POST body is [`plan_body`].
pub fn plan(settings: &RestSettings, cursor: Option<&str>) -> Result<Value, String> {
    let query = match (&settings.paging, cursor) {
        // The link's query is the server's complete continuation.
        (Paging::NextLink { .. }, Some(token)) => parse_query(token)?,
        _ => {
            let mut query = settings.fixed_query()?;
            if place(&settings.paging) == Place::Query {
                query.extend(
                    page_fields(settings, cursor)?
                        .into_iter()
                        .map(|(n, v)| (n, v.to_string())),
                );
            }
            query
        }
    };
    Ok(json!({
        "path": settings.list_path()?,
        "query": query.into_iter().map(|(name, value)| json!({"name":name,"value":value})).collect::<Vec<_>>(),
    }))
}

/// JSON body of a POST query for `cursor`: the template with variables
/// filled and the page fields added as JSON numbers.
pub fn plan_body(settings: &RestSettings, cursor: Option<&str>) -> Result<Option<Value>, String> {
    let Some(template) = &settings.body else {
        return Ok(None);
    };
    let mut body = settings.fill(template)?;
    if place(&settings.paging) == Place::Body {
        let fields = body.as_object_mut().ok_or("Body is not an object")?;
        for (name, value) in page_fields(settings, cursor)? {
            if fields.insert(name, json!(value)).is_some() {
                return Err("Body template already holds a page field".into());
            }
        }
    }
    Ok(Some(body))
}

fn number(text: &str) -> Result<u64, String> {
    text.parse::<u64>()
        .ok()
        .filter(|n| n.to_string() == text)
        .ok_or_else(|| "Invalid continuation".into())
}

/// Decode one page: shared record selection, then optional native revision and
/// the next position. `cursor` is the token that produced this page. Exact
/// record bytes are kept; nothing is reserialized.
pub fn decode(
    settings: &RestSettings,
    binding: PageBinding,
    limits: &Limits,
    cursor: Option<&str>,
    body: &[u8],
) -> Result<DecodedPage, String> {
    let root: Value = serde_json::from_slice(body).map_err(|_| "Invalid page")?;
    if let Some(accept) = &settings.accept {
        accept.check(&root)?;
    }
    let snapshot = JsonSnapshot::new(
        SnapshotSettings {
            records: settings.records_pointer()?,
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
    let count = page.submissions.len() as u64;
    let stated = |pointer: &Option<String>, asked: u64| match pointer {
        None => Ok(asked),
        Some(pointer) => root
            .pointer(pointer)
            .and_then(Value::as_u64)
            .filter(|n| *n == asked)
            .ok_or_else(|| "Page does not state the position asked for".to_string()),
    };
    let more = |pointer: &Option<String>| match pointer {
        None => Ok(count > 0),
        Some(pointer) => {
            let says = root.pointer(pointer).is_some_and(|v| !v.is_null());
            if says && count == 0 {
                Err("Empty page says more pages follow".to_string())
            } else {
                Ok(says)
            }
        }
    };
    // Without a `more` pointer only an empty page ends page/offset walks: a
    // server that caps the page size below the request would otherwise be
    // read short without notice.
    page.next_token = match &settings.paging {
        Paging::None => None,
        Paging::NextLink { next, origin } => match root.pointer(next) {
            None | Some(Value::Null) => None,
            Some(Value::String(link)) if link.is_empty() => None,
            Some(Value::String(link)) => {
                Some(link_query(link, &settings.list_path()?, origin.as_deref())?)
            }
            Some(_) => return Err("Next link is not text".into()),
        },
        Paging::Page {
            size,
            first,
            position,
            more: pointer,
            ..
        } => {
            if count > size.get() as u64 {
                return Err("Page holds more records than asked for".into());
            }
            let current = stated(position, cursor.map_or(Ok(*first), number)?)?;
            more(pointer)?
                .then(|| current.checked_add(1).map(|n| n.to_string()))
                .map(|n| n.ok_or("Page overflow"))
                .transpose()?
        }
        Paging::Offset {
            limit,
            position,
            total,
            ..
        } => {
            if count > limit.get() as u64 {
                return Err("Page holds more records than asked for".into());
            }
            let current = stated(position, cursor.map_or(Ok(0), number)?)?;
            let next = current.checked_add(count).ok_or("Offset overflow")?;
            let total = match total {
                None => None,
                Some(pointer) => match root.pointer(pointer) {
                    None | Some(Value::Null) => None,
                    Some(value) => Some(value.as_u64().ok_or("Total is not a count")?),
                },
            };
            match total {
                Some(total) if next > total || (count == 0 && current < total) => {
                    return Err("Page disagrees with the stated total".into());
                }
                Some(total) => (next < total).then(|| next.to_string()),
                None => (count > 0).then(|| next.to_string()),
            }
        }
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

/// One more entity of a profile (settings and mapping), cited like the first.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entity {
    /// Settings file in the profile folder.
    pub settings: String,
    /// Mapping file in the profile folder.
    pub mapping: String,
}

/// A profile folder's `profile.json`: which files are its settings, mapping,
/// fixtures and citations, the simulator's address shape and the shared
/// suite's mutations. Data only.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    /// Always `native-rest-business`.
    pub package: String,
    /// Profile folder name.
    pub name: String,
    /// Demo settings the simulator and smoke case use.
    pub settings: String,
    /// Mapping of those settings.
    pub mapping: String,
    /// Editable record fixture.
    pub record: String,
    /// More fixed records served after it.
    #[serde(default)]
    pub also: Option<String>,
    /// Settings for a real server (references, no fixture values).
    #[serde(default)]
    pub real_settings: Option<String>,
    /// Where each request and mapped field comes from; null only for the
    /// generic package's own loopback demo.
    #[serde(default)]
    pub citations: Option<String>,
    /// Further entities of the same profile.
    #[serde(default)]
    pub entities: Vec<Entity>,
    /// Simulator address shape.
    #[serde(default)]
    pub simulator: simulator::Shape,
    /// Shared business suite mutations (test data).
    #[serde(default)]
    pub suite: Value,
}
impl Profile {
    /// Read `profile.json` from a profile folder.
    pub fn load(dir: &std::path::Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(dir.join("profile.json"))
            .map_err(|e| format!("{}: {e}", dir.display()))?;
        let profile: Self = serde_json::from_str(&text)
            .map_err(|e| format!("{}/profile.json: {e}", dir.display()))?;
        if profile.package != "native-rest-business" {
            return Err("Profile is for another package".into());
        }
        Ok(profile)
    }
}

fn cursor(params: &Value) -> Result<Option<&str>, ProtocolError> {
    match &params["cursor"] {
        Value::Null => Ok(None),
        Value::String(cursor) => Ok(Some(cursor)),
        _ => Err(ProtocolError::Document),
    }
}

/// Plan/selector interpretation on the shared process protocol.
pub fn dispatch(operation: Operation, params: Value) -> Result<Value, ProtocolError> {
    let invalid = |_| ProtocolError::Document;
    match operation {
        Operation::Describe => Ok(
            json!({"plugin_id":"native-rest-business","plugin_version":env!("CARGO_PKG_VERSION"),"capabilities":["plan_read","decode_page"]}),
        ),
        Operation::PlanRead => {
            let limits = policy().map_err(invalid)?;
            let settings = RestSettings::parse(&params["settings"], &limits).map_err(invalid)?;
            plan(&settings, cursor(&params)?).map_err(invalid)
        }
        Operation::DecodePage => {
            let limits = policy().map_err(invalid)?;
            let settings = RestSettings::parse(&params["settings"], &limits).map_err(invalid)?;
            let binding = binding(&params["settings"]).map_err(invalid)?;
            let body = params["body"]
                .as_str()
                .ok_or(ProtocolError::Document)?
                .as_bytes();
            let page =
                decode(&settings, binding, &limits, cursor(&params)?, body).map_err(invalid)?;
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
