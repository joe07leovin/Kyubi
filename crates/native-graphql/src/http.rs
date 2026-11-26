//! GraphQL variables and page facts over the fixed-origin HTTP client.
use crate::{Capability, Error, Operation, Result, result_data};
use kyubi_http_common::{
    client::{Body, Client, Method, Request},
    paging::{PageFacts, Pager, Paging},
    template::{BodyEscape, Position, Template},
};
use serde::Deserialize;
use serde_json::{Map, Value};
use std::collections::BTreeMap;

struct JsonString;
impl BodyEscape for JsonString {
    fn escape(&self, value: &str) -> std::result::Result<String, kyubi_http_common::Error> {
        // This is a JSON string value. The JSON encoder quotes the finished value once.
        Ok(value.to_owned())
    }
}

fn render(value: &Value, inputs: &Map<String, Value>) -> Result<Value> {
    match value {
        Value::String(text) => {
            let template = Template::parse(text)?;
            if let Some(name) = template.sole_variable() {
                return inputs
                    .get(name)
                    .cloned()
                    .ok_or(Error::Invalid("missing variable input"));
            }
            let mut values = BTreeMap::new();
            for name in template.names() {
                let value = inputs
                    .get(name)
                    .and_then(Value::as_str)
                    .ok_or(Error::Invalid("string template requires a text input"))?;
                values.insert(name.into(), value.to_owned());
            }
            Ok(Value::String(
                template.render(&values, Position::Body(&JsonString))?,
            ))
        }
        Value::Array(items) => Ok(Value::Array(
            items
                .iter()
                .map(|value| render(value, inputs))
                .collect::<Result<_>>()?,
        )),
        Value::Object(items) => Ok(Value::Object(
            items
                .iter()
                .map(|(key, value)| Ok((key.clone(), render(value, inputs)?)))
                .collect::<Result<_>>()?,
        )),
        value => Ok(value.clone()),
    }
}

/// An HTTP operation with JSON variable templates from reviewed data.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HttpOperation {
    /// The fixed GraphQL operation document.
    pub operation: Operation,
    /// Path segments below the configured HTTP endpoint.
    pub path: Vec<String>,
    /// JSON templates, keyed by GraphQL variable name.
    pub variables: Map<String, Value>,
}

impl HttpOperation {
    /// Resolve all variables without inserting any input into GraphQL syntax.
    pub fn variables(&self, inputs: &Map<String, Value>) -> Result<Map<String, Value>> {
        self.variables
            .iter()
            .map(|(key, value)| Ok((key.clone(), render(value, inputs)?)))
            .collect()
    }

    fn body(&self, kind: Capability, variables: Map<String, Value>) -> Result<Body> {
        Ok(Body {
            content_type: "application/json".into(),
            bytes: serde_json::to_vec(&self.operation.payload(kind, variables)?)?,
        })
    }

    /// Submit one approved mutation. Retry and redirect replay are disabled by the core.
    pub async fn mutation(
        &self,
        client: &Client,
        inputs: &Map<String, Value>,
    ) -> Result<(u16, Value)> {
        let mut request = Request::new(Method::Post, self.path.clone());
        request.body = Some(self.body(Capability::Mutation, self.variables(inputs)?)?);
        let reply = client.send_once(&request).await?.success()?;
        Ok((
            reply.status,
            result_data(&serde_json::from_slice(&reply.body)?)?.clone(),
        ))
    }
}

/// Select page information in the GraphQL data object by JSON Pointer.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PageProfile {
    /// Shared paging configuration, with parameter names corresponding to GraphQL variables.
    pub paging: Paging,
    /// Items in one successful page. Optional for a single result.
    pub items: Option<String>,
    /// Cursor for the following page.
    pub cursor: Option<String>,
    /// Boolean indicating whether another cursor must exist.
    pub has_more: Option<String>,
}

impl PageProfile {
    fn facts(&self, data: &Value) -> Result<PageFacts> {
        let items = match &self.items {
            None => 1,
            Some(path) => data
                .pointer(path)
                .and_then(Value::as_array)
                .ok_or(Error::Invalid("page items are missing"))?
                .len(),
        };
        let more = self
            .has_more
            .as_ref()
            .map(|p| {
                data.pointer(p)
                    .and_then(Value::as_bool)
                    .ok_or(Error::Invalid("page continuation flag is missing"))
            })
            .transpose()?;
        let cursor = if more == Some(false) {
            None
        } else {
            self.cursor
                .as_ref()
                .and_then(|p| data.pointer(p))
                .filter(|v| !v.is_null())
                .map(|v| {
                    v.as_str()
                        .map(str::to_owned)
                        .ok_or(Error::Invalid("page cursor must be text"))
                })
                .transpose()?
        };
        if more == Some(true)
            && matches!(self.paging, Paging::Cursor { .. })
            && (items == 0 || cursor.as_ref().is_none_or(String::is_empty))
        {
            return Err(Error::Invalid("incomplete page continuation"));
        }
        Ok(PageFacts { items, cursor })
    }
}

/// Deliver complete query pages in order. A rejected delivery stops the walk immediately.
pub async fn query(
    client: &Client,
    op: &HttpOperation,
    profile: &PageProfile,
    inputs: &Map<String, Value>,
    mut accept: impl FnMut(Value) -> Result<()>,
) -> Result<()> {
    let mut walk = Walk::new(client, op, profile)?;
    while let Some(value) = walk.next(client, op, profile, inputs).await? {
        accept(value)?;
    }
    Ok(())
}
/// One bounded, pull-driven traversal through the shared pager.
pub struct Walk {
    pager: Pager,
    next: Option<Request>,
}
impl Walk {
    /// Open a traversal at the first page.
    pub fn new(client: &Client, op: &HttpOperation, profile: &PageProfile) -> Result<Self> {
        let mut pager = Pager::new(
            profile.paging.clone(),
            Request::new(Method::Post, op.path.clone()),
            client.settings().limits.max_pages,
        );
        let first = pager.first()?;
        Ok(Self {
            pager,
            next: Some(first),
        })
    }
    /// Read one page; a failure ends this traversal.
    pub async fn next(
        &mut self,
        client: &Client,
        op: &HttpOperation,
        profile: &PageProfile,
        inputs: &Map<String, Value>,
    ) -> Result<Option<Value>> {
        let Some(mut request) = self.next.take() else {
            return Ok(None);
        };
        let mut vars = op.variables(inputs)?;
        for (name, position) in std::mem::take(&mut request.query) {
            let value = match profile.paging {
                Paging::Page { .. } | Paging::Offset { .. } => Value::from(
                    position
                        .parse::<u64>()
                        .map_err(|_| Error::Invalid("invalid numeric page position"))?,
                ),
                _ => Value::String(position),
            };
            vars.insert(name, value);
        }
        request.body = Some(op.body(Capability::Query, vars)?);
        let reply = client.send(&request).await?.success()?;
        let envelope = serde_json::from_slice(&reply.body)?;
        let data = result_data(&envelope)?;
        let facts = profile.facts(data)?;
        self.next = self.pager.advance(client.base(), &reply, &facts)?;
        Ok(Some(data.clone()))
    }
}
