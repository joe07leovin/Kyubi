//! Generic business write over HTTP JSON (write-v1): one record created per approved command,
//! nothing retried. A business system is a write profile of data (actions, their fields, the
//! request each makes, where the new record's id is in the answer); nothing here names a vendor.
//!
//! The target's address names the action (`open-work-order`); the command's sealed parameters
//! (a JSON object) fill the action's fields. Outcomes:
//! - fields the action does not take, or a value outside its field: `NotSent(InvalidValue)`;
//! - no connection: `NotSent(NotConnected)`;
//! - an HTTP error status: `Rejected(status)` (a revision guard's 412 among them);
//! - success with the new id where the profile says: `Created(id)`;
//! - no answer in time, or success without an id: `Uncertain` (it may exist; never resent).
use kyubi_adapter_contract::adapter::{AdapterManifest, PackageFile, ResourceKind};
use kyubi_adapter_contract::adapter_write::{Declaration, DriverOpen, WRITE_CONTRACT};
use kyubi_adapter_contract::connection_setup::{SetupAdapter, SetupDraft};
use kyubi_command::{NativeStatus, NativeWrite, NotSentReason, WriteDriver, WriteOutcome};
use kyubi_core::{BoxFuture, PayloadEncoding, SourceChannel};
use serde::Deserialize;
use serde_json::{Map, Value};
use sha2::{Digest as _, Sha256};
use std::collections::BTreeMap;
use std::num::{NonZeroU64, NonZeroUsize};
use std::time::Duration;

const SETUP: &str = include_str!("../../../connectors/native-http-json-write/setup.toml");
const POLICY: &str = include_str!("../../../connectors/native-http-json-write/policy.toml");
/// The settings document table this package reads.
pub const TABLE: &str = "http_json_write";

/// Package-owned bounds.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    /// Adapter id of the business points written.
    pub adapter: String,
    /// Protocols named in the manifest.
    pub protocols: Vec<String>,
    /// Worker threads.
    pub runtime_threads: NonZeroUsize,
    /// Pipe frame bound.
    pub frame_bytes: NonZeroUsize,
    /// Open wait.
    pub open_ms: NonZeroU64,
    /// Largest write profile.
    pub profile_bytes: NonZeroUsize,
    /// Largest answer read.
    pub answer_bytes: NonZeroUsize,
    /// Largest credential value.
    pub secret_bytes: NonZeroUsize,
}

/// The package policy.
///
/// # Errors
/// The shipped policy file is invalid.
pub fn policy() -> Result<Policy, String> {
    toml::from_str(POLICY).map_err(|error| error.to_string())
}

fn setup() -> Result<SetupAdapter, String> {
    let setup: SetupAdapter = toml::from_str(SETUP).map_err(|error| error.to_string())?;
    setup.validate()?;
    Ok(setup)
}

/// The installation manifest for exact artifact bytes.
///
/// # Errors
/// The shipped declarations are invalid.
pub fn manifest(path: String, sha256: String, bytes: u64) -> Result<AdapterManifest, String> {
    let policy = policy()?;
    let mut manifest = AdapterManifest::native(
        setup()?,
        PackageFile {
            path,
            sha256,
            bytes,
        },
        env!("CARGO_PKG_VERSION"),
        WRITE_CONTRACT,
        ResourceKind::Write,
    )
    .map_err(|error| error.to_string())?;
    manifest.protocols = policy.protocols;
    manifest.command = Some(Declaration {
        adapter: Some(policy.adapter),
        frame_bytes: policy.frame_bytes,
        open_ms: policy.open_ms,
    });
    Ok(manifest)
}

/// One fixed header, or one whose value is a credential reference resolved at open.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Header {
    /// Header name.
    pub name: String,
    /// A plain value.
    #[serde(default)]
    pub value: Option<String>,
    /// A credential reference (`env:NAME`), never written anywhere.
    #[serde(default)]
    pub reference: Option<String>,
}

/// A check on the answer: the value at `pointer` must equal `equals`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Accept {
    /// JSON pointer into the answer.
    pub pointer: String,
    /// The value it must hold.
    pub equals: Value,
}

/// The kind and bounds of one field an action takes.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields, tag = "kind", rename_all = "snake_case")]
pub enum FieldKind {
    /// Text without control characters other than line breaks.
    Text {
        /// Longest value, in bytes.
        max_bytes: usize,
        /// Whether the field must be given.
        #[serde(default)]
        required: bool,
    },
    /// A whole number.
    Integer {
        /// Smallest value.
        min: i64,
        /// Largest value.
        max: i64,
        /// Whether the field must be given.
        #[serde(default)]
        required: bool,
    },
    /// True or false.
    Boolean {
        /// Whether the field must be given.
        #[serde(default)]
        required: bool,
    },
}

impl FieldKind {
    fn required(&self) -> bool {
        match self {
            Self::Text { required, .. }
            | Self::Integer { required, .. }
            | Self::Boolean { required } => *required,
        }
    }
    fn admits(&self, value: &Value) -> bool {
        match (self, value) {
            (Self::Text { max_bytes, .. }, Value::String(s)) => {
                s.len() <= *max_bytes
                    && !s
                        .chars()
                        .any(|c| c.is_control() && !matches!(c, '\n' | '\t'))
            }
            (Self::Integer { min, max, .. }, Value::Number(n)) => {
                n.as_i64().is_some_and(|n| (*min..=*max).contains(&n))
            }
            (Self::Boolean { .. }, Value::Bool(_)) => true,
            _ => false,
        }
    }
}

/// An optimistic-concurrency guard: the named field's value goes in this header, and the
/// business system refuses (HTTP 412) when the record changed since it was read.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Revision {
    /// The field holding the revision the person saw.
    pub field: String,
    /// The header it is sent in (`If-Match`).
    pub header: String,
}

/// HTTP method of an action.
#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "UPPERCASE")]
pub enum Method {
    /// Create.
    Post,
    /// Replace.
    Put,
    /// Change.
    Patch,
}

/// One action a business system offers.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Action {
    /// What a person sees.
    pub label: String,
    /// The request's method.
    pub method: Method,
    /// Path segments after the endpoint, literal.
    pub path: Vec<String>,
    /// The fields the action takes.
    pub fields: BTreeMap<String, FieldKind>,
    /// The request body: a string `"{field}"` is replaced by that field's value, and its key
    /// left out when an optional field is not given; everything else is sent as written.
    pub body: Value,
    /// JSON pointer to the new record's id in a successful answer.
    pub created_id: String,
    /// The revision guard, when the action changes an existing record.
    #[serde(default)]
    pub revision: Option<Revision>,
}

/// A business system's write profile.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    /// The profile's name.
    pub profile: String,
    /// The endpoint must end with this (the API directory the profile speaks).
    #[serde(default)]
    pub endpoint_suffix: Option<String>,
    /// Headers of every request.
    #[serde(default)]
    pub headers: Vec<Header>,
    /// A successful answer must also pass this.
    #[serde(default)]
    pub accept: Option<Accept>,
    /// The actions, by the address a business point names.
    pub actions: BTreeMap<String, Action>,
}

fn segment_ok(segment: &str) -> bool {
    !segment.is_empty()
        && !matches!(segment, "." | "..")
        && segment
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_.~".contains(c))
}

impl Profile {
    /// Parse and check a profile document.
    ///
    /// # Errors
    /// Not a profile, or an action that could not be sent as written.
    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        let profile: Self = serde_json::from_slice(bytes)
            .map_err(|e| format!("write profile is not valid: {e}"))?;
        for (name, action) in &profile.actions {
            if !action.path.iter().all(|s| segment_ok(s)) {
                return Err(format!("action {name}: a path segment is not plain"));
            }
            if !action.body.is_object() || !action.created_id.starts_with('/') {
                return Err(format!(
                    "action {name}: the body must be an object and the id a JSON pointer"
                ));
            }
            if let Some(revision) = &action.revision
                && !action.fields.contains_key(&revision.field)
            {
                return Err(format!("action {name}: the revision field is not a field"));
            }
        }
        for header in &profile.headers {
            if header.value.is_some() == header.reference.is_some() {
                return Err(format!("header {}: a value or a reference", header.name));
            }
        }
        Ok(profile)
    }
}

/// Check the parameters against the action's fields: every field known, each value in its
/// kind and bounds, every required field there.
///
/// # Errors
/// What is wrong, naming the field (never its value).
pub fn check(action: &Action, parameters: &[u8]) -> Result<Map<String, Value>, String> {
    let Ok(Value::Object(given)) = serde_json::from_slice::<Value>(parameters) else {
        return Err("the parameters are not a JSON object".into());
    };
    for (name, value) in &given {
        let kind = action
            .fields
            .get(name)
            .ok_or_else(|| format!("{} is not a field of this action", shown(name)))?;
        if !kind.admits(value) {
            return Err(format!("{name} is outside its field"));
        }
    }
    if let Some((name, _)) = action
        .fields
        .iter()
        .find(|(name, kind)| kind.required() && !given.contains_key(*name))
    {
        return Err(format!("{name} is required"));
    }
    Ok(given)
}

/// A name from outside, shortened and without control characters, for a message.
fn shown(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).take(64).collect()
}

/// The request body: the action's body with each `"{field}"` replaced by its value; the key of
/// an optional field not given is left out.
pub fn body(template: &Value, given: &Map<String, Value>) -> Value {
    match template {
        Value::Object(map) => Value::Object(
            map.iter()
                .filter_map(|(k, v)| fill(v, given).map(|v| (k.clone(), v)))
                .collect(),
        ),
        Value::Array(items) => Value::Array(items.iter().filter_map(|v| fill(v, given)).collect()),
        other => other.clone(),
    }
}

fn fill(value: &Value, given: &Map<String, Value>) -> Option<Value> {
    if let Value::String(s) = value
        && let Some(name) = s.strip_prefix('{').and_then(|s| s.strip_suffix('}'))
    {
        return given.get(name).cloned();
    }
    Some(body(value, given))
}

/// The new record's id in an answer: a string or a whole number at the pointer.
pub fn created_id(answer: &Value, pointer: &str) -> Option<String> {
    match answer.pointer(pointer)? {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) if n.is_i64() || n.is_u64() => Some(n.to_string()),
        _ => None,
    }
}

/// One driver for one business point (one action of one system).
#[derive(Debug)]
pub struct HttpJsonWriteDriver {
    client: reqwest::Client,
    url: String,
    action: Action,
    accept: Option<Accept>,
    headers: Vec<(String, String)>,
    answer_bytes: usize,
}

/// Whether an endpoint may be written to: HTTPS, or plain HTTP to a numeric loopback address
/// with explicit consent (a simulator).
fn endpoint_ok(endpoint: &str, consent: bool) -> Result<(), String> {
    let url = reqwest::Url::parse(endpoint).map_err(|_| "endpoint is not a URL")?;
    if !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err("endpoint must hold no credentials, query or fragment".into());
    }
    match url.scheme() {
        "https" => Ok(()),
        "http" if consent && matches!(url.host_str(), Some("127.0.0.1" | "[::1]")) => Ok(()),
        "http" => Err("plain HTTP only to a simulator on this computer, with consent".into()),
        _ => Err("endpoint must be HTTPS".into()),
    }
}

/// Build the driver for `channel` from the open frame; returns it and its canonical settings
/// (the profile's digest bound into them, so a changed profile changes the policy).
///
/// # Errors
/// An endpoint that is not allowed, a profile that cannot be read, an action the profile does
/// not offer, a missing credential, or invalid settings.
pub fn open(
    channel: &SourceChannel,
    open: &DriverOpen,
    resolve: &mut dyn FnMut(&str) -> Result<String, String>,
) -> Result<(HttpJsonWriteDriver, String), String> {
    if channel.encoding != PayloadEncoding::Json {
        return Err("a business point carries JSON parameters".into());
    }
    endpoint_ok(&open.endpoint, open.acknowledge_insecure)?;
    let policy = policy()?;
    let document: toml::Table = toml::from_str(open.document.as_deref().unwrap_or_default())
        .map_err(|_| "settings document is not TOML")?;
    let empty = toml::Table::new();
    let table = document
        .get(TABLE)
        .and_then(toml::Value::as_table)
        .unwrap_or(&empty);
    let setup = setup()?;
    if let Some(unknown) = table
        .keys()
        .find(|k| !setup.fields.iter().any(|f| &f.id == *k))
    {
        return Err(format!("unknown setting {}", shown(unknown)));
    }
    let mut values = BTreeMap::new();
    for field in &setup.fields {
        let value = match table.get(&field.id) {
            Some(toml::Value::String(s)) => s.clone(),
            Some(other) => other.to_string(),
            None => field.default.clone().unwrap_or_default(),
        };
        values.insert(field.id.clone(), value);
    }
    let draft = SetupDraft {
        adapter: setup.id.clone(),
        values,
    };
    setup
        .validate_draft_details(&draft)
        .map_err(|e| e.to_string())?;
    let bytes = kyubi_fs::read_bounded(
        std::path::Path::new(&draft.values["profile"]),
        policy.profile_bytes,
    )
    .map_err(|e| format!("cannot read the write profile: {e}"))?;
    let profile = Profile::parse(&bytes)?;
    if let Some(suffix) = &profile.endpoint_suffix
        && !open.endpoint.ends_with(suffix.as_str())
    {
        return Err(format!("endpoint must end in {suffix} for this profile"));
    }
    let action = profile
        .actions
        .get(channel.address.as_str())
        .ok_or_else(|| {
            format!(
                "{} does not offer {}",
                profile.profile,
                shown(channel.address.as_str())
            )
        })?
        .clone();
    let headers = profile
        .headers
        .iter()
        .map(|h| {
            let value = match (&h.value, &h.reference) {
                (Some(value), None) => value.clone(),
                (None, Some(reference)) => resolve(reference)
                    .map_err(|_| format!("missing credential {reference}; nothing was sent"))?,
                _ => return Err(format!("header {}: a value or a reference", h.name)),
            };
            if value.chars().any(char::is_control) {
                return Err(format!("header {} holds a control character", h.name));
            }
            Ok((h.name.clone(), value))
        })
        .collect::<Result<Vec<_>, String>>()?;
    let timeout = Duration::from_millis(
        draft.values["timeout_ms"]
            .parse::<u64>()
            .map_err(|_| "timeout_ms is not a number")?,
    );
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(timeout)
        .build()
        .map_err(|e| e.to_string())?;
    let mut url = open.endpoint.trim_end_matches('/').to_owned();
    for segment in &action.path {
        url.push('/');
        url.push_str(segment);
    }
    let digest: String = Sha256::digest(&bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let mut canonical = draft.values.clone();
    canonical.insert("profile_sha256".into(), digest);
    let canonical = serde_json::to_string(&canonical).map_err(|e| e.to_string())?;
    Ok((
        HttpJsonWriteDriver {
            client,
            url,
            accept: profile.accept,
            action,
            headers,
            answer_bytes: policy.answer_bytes.get(),
        },
        canonical,
    ))
}

impl HttpJsonWriteDriver {
    async fn send(&self, command: &NativeWrite) -> WriteOutcome {
        let given = match check(&self.action, command.parameters()) {
            Ok(given) => given,
            Err(reason) => {
                eprintln!(
                    "business write {} not sent: {reason}",
                    command.id().as_str()
                );
                return WriteOutcome::NotSent(NotSentReason::InvalidValue);
            }
        };
        let method = match self.action.method {
            Method::Post => reqwest::Method::POST,
            Method::Put => reqwest::Method::PUT,
            Method::Patch => reqwest::Method::PATCH,
        };
        let Ok(payload) = serde_json::to_vec(&body(&self.action.body, &given)) else {
            return WriteOutcome::NotSent(NotSentReason::InvalidValue);
        };
        let mut request = self
            .client
            .request(method, &self.url)
            .timeout(command.timeout().duration())
            .body(payload);
        for (name, value) in &self.headers {
            request = request.header(name, value);
        }
        if let Some(revision) = &self.action.revision {
            let value = match given.get(&revision.field) {
                Some(Value::String(s)) => s.clone(),
                Some(other) => other.to_string(),
                // The guard is the point of the action: without it nothing is sent.
                None => return WriteOutcome::NotSent(NotSentReason::InvalidValue),
            };
            request = request.header(&revision.header, value);
        }
        let mut response = match request.send().await {
            Ok(response) => response,
            Err(e) if e.is_connect() => return WriteOutcome::NotSent(NotSentReason::NotConnected),
            Err(e) if e.is_builder() => return WriteOutcome::NotSent(NotSentReason::InvalidValue),
            Err(_) => return WriteOutcome::Uncertain,
        };
        let status = response.status();
        if !status.is_success() {
            return WriteOutcome::Rejected(NativeStatus::new(u32::from(status.as_u16())));
        }
        let mut answer = Vec::new();
        loop {
            match response.chunk().await {
                Ok(Some(chunk)) if answer.len() + chunk.len() <= self.answer_bytes => {
                    answer.extend_from_slice(&chunk);
                }
                Ok(None) => break,
                // Too long or cut off: it may have been created, its id is not known.
                _ => return WriteOutcome::Uncertain,
            }
        }
        let Ok(answer) = serde_json::from_slice::<Value>(&answer) else {
            return WriteOutcome::Uncertain;
        };
        if let Some(accept) = &self.accept
            && answer.pointer(&accept.pointer) != Some(&accept.equals)
        {
            return WriteOutcome::Uncertain;
        }
        created_id(&answer, &self.action.created_id)
            .map_or(WriteOutcome::Uncertain, WriteOutcome::Created)
    }
}

impl WriteDriver for HttpJsonWriteDriver {
    fn write<'a>(&'a mut self, command: &'a NativeWrite) -> BoxFuture<'a, WriteOutcome> {
        Box::pin(self.send(command))
    }
}

/// Resolve a credential reference from the environment, bounded.
///
/// # Errors
/// The reference is not set or too long.
pub fn environment_secret(reference: &str) -> Result<String, String> {
    use kyubi_credentials::CredentialProvider as _;
    let limit = policy()?.secret_bytes;
    kyubi_security::credentials::Resolver::environment()
        .resolve(reference, limit)
        .map(|s| s.expose().to_owned())
        .map_err(|e| e.to_string())
}
