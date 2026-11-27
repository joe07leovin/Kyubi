//! The write profile (data): actions, their fields and the requests each makes. A profile of
//! the first version (one POST/PUT/PATCH with literal path segments) is still a profile.
use kyubi_http_common::{
    auth::Auth,
    client::Method,
    paging::Paging,
    template::{BodyEscape, Template},
};
use serde::Deserialize;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};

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

/// How a query value is escaped before the client form-encodes it.
#[derive(Debug, Clone, Copy, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Escape {
    /// As it is.
    #[default]
    None,
    /// As the inside of a JSON string (for a query value that holds a JSON filter).
    Json,
}

/// One query parameter: a name and a value template.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Param {
    /// Exact name.
    pub name: String,
    /// Value template (`{field}`, `{step}`, `{id}`).
    pub value: String,
    /// Escaping of the variables inside the value.
    #[serde(default)]
    pub escape: Escape,
}

/// One request header template (plain values only; secrets go in `auth` or `headers`).
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HeaderTemplate {
    /// Header name.
    pub name: String,
    /// Value template.
    pub value: String,
}

/// One request an action makes.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Call {
    /// Any verb.
    pub method: Method,
    /// Path segment templates below the endpoint; each stays one segment.
    pub path: Vec<String>,
    /// Query parameters.
    #[serde(default)]
    pub query: Vec<Param>,
    /// Extra plain headers.
    #[serde(default)]
    pub headers: Vec<HeaderTemplate>,
    /// JSON body: a string `"{name}"` is replaced by that value (typed), its key left out
    /// when an optional field is not given; everything else is sent as written.
    #[serde(default)]
    pub body: Option<Value>,
    /// JSON pointer to the record's id in a successful answer.
    #[serde(default)]
    pub created_id: Option<String>,
}

/// Find a record by key before writing.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lookup {
    /// Path segment templates.
    pub path: Vec<String>,
    /// Query parameters (the key filter among them).
    #[serde(default)]
    pub query: Vec<Param>,
    /// JSON pointer to the array of records found.
    pub records: String,
    /// JSON pointer inside a record to its id.
    pub id: String,
    /// Each found record must hold the key here (a far side that ignores the filter is
    /// caught): JSON pointer inside the record and the value template it must equal.
    pub key: KeyMatch,
    /// More fields each found record must hold (all of them).
    #[serde(default)]
    pub and: Vec<KeyMatch>,
    /// Paging of the answer, when the far side pages it.
    #[serde(default)]
    pub paging: Paging,
    /// JSON pointer to the next cursor (cursor paging).
    #[serde(default)]
    pub cursor: Option<String>,
}

/// Where a found record holds its key, and what it must be.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KeyMatch {
    /// JSON pointer inside a record.
    pub pointer: String,
    /// Value template it must equal (as text).
    pub equals: String,
}

/// Update-or-create by a key the profile names.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Upsert {
    /// How the record is found.
    pub lookup: Lookup,
    /// The request when none is found (its `created_id` is required).
    pub create: Call,
    /// The request when one is found (`{id}` is its id).
    pub update: Call,
}

/// One step of a linked action: a record made or found, named for later steps.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    /// The name later templates use for this step's id.
    pub name: String,
    /// The step's upsert.
    pub upsert: Upsert,
}

/// The link between records the steps returned.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Link {
    /// An existing link is found here first; when found nothing is sent (idempotent).
    #[serde(default)]
    pub exists: Option<Lookup>,
    /// The request that makes the link.
    pub create: Call,
}

/// One action a business system offers. Exactly one shape: a single request (`method`,
/// `path`, ...), an `upsert`, or `steps` with a `link`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Action {
    /// What a person sees.
    pub label: String,
    /// The fields the action takes.
    pub fields: BTreeMap<String, FieldKind>,
    /// Single request: verb.
    #[serde(default)]
    pub method: Option<Method>,
    /// Single request: path segment templates.
    #[serde(default)]
    pub path: Vec<String>,
    /// Single request: query.
    #[serde(default)]
    pub query: Vec<Param>,
    /// Single request: extra headers.
    #[serde(default)]
    pub headers: Vec<HeaderTemplate>,
    /// Single request: body.
    #[serde(default)]
    pub body: Option<Value>,
    /// Single request: where the new id is.
    #[serde(default)]
    pub created_id: Option<String>,
    /// The revision guard, when the action changes an existing record.
    #[serde(default)]
    pub revision: Option<Revision>,
    /// Update-or-create by key.
    #[serde(default)]
    pub upsert: Option<Upsert>,
    /// Records made or found before the link.
    #[serde(default)]
    pub steps: Vec<Step>,
    /// The link between the steps' records.
    #[serde(default)]
    pub link: Option<Link>,
}

/// What an action does, after the profile is checked.
#[derive(Debug, Clone)]
pub enum Shape {
    /// One request.
    Single(Call),
    /// Update-or-create.
    Upsert(Upsert),
    /// Steps, then a link.
    Linked(Vec<Step>, Link),
}
impl Action {
    /// The action's shape.
    ///
    /// # Errors
    /// None or more than one shape.
    pub fn shape(&self) -> Result<Shape, String> {
        let single = self.method.is_some();
        match (single, &self.upsert, self.steps.is_empty(), &self.link) {
            (true, None, true, None) => Ok(Shape::Single(Call {
                method: self.method.unwrap_or(Method::Post),
                path: self.path.clone(),
                query: self.query.clone(),
                headers: self.headers.clone(),
                body: self.body.clone(),
                created_id: self.created_id.clone(),
            })),
            (false, Some(upsert), true, None) if self.path.is_empty() => {
                Ok(Shape::Upsert(upsert.clone()))
            }
            (false, None, false, Some(link)) if self.path.is_empty() => {
                Ok(Shape::Linked(self.steps.clone(), link.clone()))
            }
            _ => Err("an action is one request, an upsert, or steps with a link".into()),
        }
    }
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
    /// How requests authenticate (secrets by reference).
    #[serde(default)]
    pub auth: Auth,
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

fn names_in(template: &str, known: &BTreeSet<String>, what: &str) -> Result<(), String> {
    let parsed = Template::parse(template).map_err(|e| format!("{what}: {e}"))?;
    if let Some(name) = parsed.names().find(|n| !known.contains(*n)) {
        return Err(format!("{what}: {{{name}}} is not a field or a step"));
    }
    Ok(())
}

fn body_names(value: &Value, out: &mut Vec<String>) {
    match value {
        Value::String(s) => {
            if let Some(name) = s.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
                out.push(name.to_owned());
            }
        }
        Value::Array(items) => items.iter().for_each(|v| body_names(v, out)),
        Value::Object(map) => map.values().for_each(|v| body_names(v, out)),
        _ => {}
    }
}

fn check_call(call: &Call, known: &BTreeSet<String>, what: &str) -> Result<(), String> {
    if call.path.is_empty() {
        return Err(format!("{what}: a request needs a path"));
    }
    for segment in &call.path {
        if segment.contains('{') {
            names_in(segment, known, what)?;
        } else if !segment_ok(segment) {
            return Err(format!("{what}: a path segment is not plain"));
        }
    }
    for param in &call.query {
        names_in(&param.value, known, what)?;
    }
    for header in &call.headers {
        names_in(&header.value, known, what)?;
    }
    if let Some(body) = &call.body {
        if !body.is_object() && !body.is_array() {
            return Err(format!("{what}: the body must be an object or an array"));
        }
        let mut used = Vec::new();
        body_names(body, &mut used);
        if let Some(name) = used.iter().find(|n| !known.contains(*n)) {
            return Err(format!("{what}: {{{name}}} is not a field or a step"));
        }
    }
    if call.body.is_some() && matches!(call.method, Method::Get | Method::Head) {
        return Err(format!("{what}: a GET or HEAD carries no body"));
    }
    if call
        .created_id
        .as_ref()
        .is_some_and(|p| !p.starts_with('/'))
    {
        return Err(format!("{what}: the id is a JSON pointer"));
    }
    Ok(())
}

fn check_lookup(lookup: &Lookup, known: &BTreeSet<String>, what: &str) -> Result<(), String> {
    check_call(
        &Call {
            method: Method::Get,
            path: lookup.path.clone(),
            query: lookup.query.clone(),
            headers: vec![],
            body: None,
            created_id: None,
        },
        known,
        what,
    )?;
    for key in std::iter::once(&lookup.key).chain(&lookup.and) {
        names_in(&key.equals, known, what)?;
        if !key.pointer.starts_with('/') {
            return Err(format!("{what}: a key is a JSON pointer"));
        }
    }
    if !lookup.records.starts_with('/') && !lookup.records.is_empty()
        || !lookup.id.starts_with('/')
        || !lookup.key.pointer.starts_with('/')
    {
        return Err(format!("{what}: records, id and key are JSON pointers"));
    }
    Ok(())
}

fn check_upsert(upsert: &Upsert, known: &BTreeSet<String>, what: &str) -> Result<(), String> {
    check_lookup(&upsert.lookup, known, what)?;
    check_call(&upsert.create, known, what)?;
    if upsert.create.created_id.is_none() {
        return Err(format!("{what}: the create request needs created_id"));
    }
    let mut with_id = known.clone();
    with_id.insert("id".into());
    check_call(&upsert.update, &with_id, what)
}

impl Profile {
    /// Parse and check a profile document.
    ///
    /// # Errors
    /// Not a profile, or an action that could not be sent as written.
    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        Self::checked(
            serde_json::from_slice(bytes)
                .map_err(|e| format!("write profile is not valid: {e}"))?,
        )
    }
    /// Parse and check a profile written as TOML (the same fields as the JSON form).
    ///
    /// # Errors
    /// Not a profile, or an action that could not be sent as written.
    pub fn parse_toml(text: &str) -> Result<Self, String> {
        Self::checked(toml::from_str(text).map_err(|e| format!("write profile is not valid: {e}"))?)
    }
    fn checked(profile: Self) -> Result<Self, String> {
        for (name, action) in &profile.actions {
            let what = format!("action {name}");
            let mut known: BTreeSet<String> = action.fields.keys().cloned().collect();
            if let Some(revision) = &action.revision
                && !action.fields.contains_key(&revision.field)
            {
                return Err(format!("{what}: the revision field is not a field"));
            }
            match action.shape().map_err(|e| format!("{what}: {e}"))? {
                Shape::Single(call) => {
                    if !call.body.as_ref().is_none_or(Value::is_object)
                        && matches!(call.method, Method::Post | Method::Put | Method::Patch)
                    {
                        return Err(format!(
                            "{what}: the body must be an object and the id a JSON pointer"
                        ));
                    }
                    check_call(&call, &known, &what)?;
                }
                Shape::Upsert(upsert) => check_upsert(&upsert, &known, &what)?,
                Shape::Linked(steps, link) => {
                    for step in &steps {
                        if known.contains(&step.name) || step.name == "id" {
                            return Err(format!("{what}: step {} shadows a name", step.name));
                        }
                        check_upsert(&step.upsert, &known, &what)?;
                        known.insert(step.name.clone());
                    }
                    if let Some(exists) = &link.exists {
                        check_lookup(exists, &known, &what)?;
                    }
                    check_call(&link.create, &known, &what)?;
                }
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
pub fn shown(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).take(64).collect()
}

/// The request body: the template with each `"{name}"` replaced by its value; the key of an
/// optional field not given is left out.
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

/// The record's id in an answer: a string or a whole number at the pointer.
pub fn created_id(answer: &Value, pointer: &str) -> Option<String> {
    match answer.pointer(pointer)? {
        Value::String(s) if !s.is_empty() => Some(s.clone()),
        Value::Number(n) if n.is_i64() || n.is_u64() => Some(n.to_string()),
        _ => None,
    }
}

/// JSON string escaping of one value (the inside of the quotes).
#[derive(Debug, Clone, Copy, Default)]
pub struct JsonEscape;
impl BodyEscape for JsonEscape {
    fn escape(&self, value: &str) -> Result<String, kyubi_http_common::Error> {
        let quoted = serde_json::to_string(value)
            .map_err(|_| kyubi_http_common::Error::Template("a value is not JSON text"))?;
        Ok(quoted[1..quoted.len() - 1].to_owned())
    }
}
