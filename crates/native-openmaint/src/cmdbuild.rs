//! CMDBuild 4.0 REST v3 card and workflow-instance reads (Webservice Manual
//! 4.0, cards section 4.2.21). Same plan, validation, cursor and entity bytes
//! as the earlier openMAINT connector; no write route exists here.
use crate::canonical::{self, Invalid};
use serde::Deserialize;
use serde_json::{Value, json, value::RawValue};

/// The only API contract implemented. API v4 is a different contract.
pub const CONTRACT: &str = "cmdbuild-4.0-rest-v3";
/// The configured endpoint must name the v3 directory explicitly.
pub const BASE_SUFFIX: &str = "/services/rest/v3/";
/// Session header documented for REST v3.
pub const SESSION_HEADER: &str = "CMDBuild-Authorization";
const MAX_OFFSET: i128 = i64::MAX as i128;

/// Which REST v3 collection one profile reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Resource {
    /// `classes/{class}/cards`.
    Cards,
    /// `processes/{process}/instances`, ordered by `_id`.
    ProcessInstances,
}
impl Resource {
    fn route(self) -> &'static str {
        match self {
            Self::Cards => "classes",
            Self::ProcessInstances => "processes",
        }
    }
    fn collection(self) -> &'static str {
        match self {
            Self::Cards => "cards",
            Self::ProcessInstances => "instances",
        }
    }
    /// Cursor namespace, kept separate per resource kind.
    fn cursor_key(self) -> &'static str {
        match self {
            Self::Cards => "class",
            Self::ProcessInstances => "process",
        }
    }
    /// Entity kind prefix, so cards and instances never share identities.
    pub fn kind_prefix(self) -> &'static str {
        match self {
            Self::Cards => "cmdbuild.card.",
            Self::ProcessInstances => "cmdbuild.process.",
        }
    }
}

/// One concrete class or process per instance/outbox; no credential values.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    /// Dataset namespace; a different server needs a different scope.
    pub scope: String,
    /// Connection instance.
    pub instance: String,
    /// Must equal [`CONTRACT`].
    pub api_contract: String,
    /// Cards or workflow instances.
    pub resource: Resource,
    /// Installation-specific class or process name; never assumed.
    pub class_name: String,
    /// Requested page size, 1..=200.
    pub page_size: u16,
    /// Reference (`env:NAME`) to a session provisioned outside this package.
    pub session: String,
    /// Delivery address added by the host; not source configuration.
    #[serde(default)]
    pub ingress: Option<String>,
}
impl Profile {
    /// Same admission rules as the earlier connector's profile.
    pub fn load(value: &Value) -> Result<Self, String> {
        let profile: Self =
            serde_json::from_value(value.clone()).map_err(|_| "Invalid openMAINT settings")?;
        if profile.api_contract != CONTRACT {
            return Err("Unsupported openMAINT API contract".into());
        }
        let name = profile.class_name.as_bytes();
        if name.is_empty()
            || name.len() > 128
            || !(name[0].is_ascii_alphabetic() || name[0] == b'_')
            || !name.iter().all(|b| b.is_ascii_alphanumeric() || *b == b'_')
        {
            return Err("Select exactly one concrete class or process name".into());
        }
        if !(1..=200).contains(&profile.page_size) {
            return Err("Page size must be 1..200".into());
        }
        kyubi_core::credentials::reference_parts(&profile.session)
            .map_err(|_| "Invalid session reference")?;
        Ok(profile)
    }
    /// Business entity kind for this profile.
    pub fn entity_kind(&self) -> String {
        format!("{}{}", self.resource.kind_prefix(), self.class_name)
    }
    /// Pure vendor GET components; the host owns HTTP and the session.
    pub fn plan_read(&self, cursor: Option<&str>) -> Result<Value, Invalid> {
        let offset = self.offset(cursor)?;
        let mut query = vec![
            json!({"name":"start","value":offset.to_string()}),
            json!({"name":"limit","value":self.page_size.to_string()}),
        ];
        if self.resource == Resource::ProcessInstances {
            // Unordered offset paging repeated an instance on a live demo.
            // Exact value text the earlier connector sent.
            query.push(
                json!({"name":"sort","value":"[{\"property\": \"_id\", \"direction\": \"ASC\"}]"}),
            );
        }
        Ok(json!({
            "path":[self.resource.route(),self.class_name,self.resource.collection()],
            "query":query,
        }))
    }
    fn offset(&self, cursor: Option<&str>) -> Result<i128, Invalid> {
        let Some(cursor) = cursor else {
            return Ok(0);
        };
        let root: &RawValue = serde_json::from_str(cursor).map_err(|_| Invalid)?;
        let fields = canonical::pairs(root)?;
        let get = |name: &str| {
            fields
                .iter()
                .find(|(key, _)| key == name)
                .map(|(_, value)| *value)
        };
        if fields.len() != 3
            || get(self.resource.cursor_key())
                .and_then(canonical::text)
                .as_deref()
                != Some(self.class_name.as_str())
            || get("limit").and_then(canonical::integer) != Some(i128::from(self.page_size))
        {
            return Err(Invalid);
        }
        match get("offset").and_then(canonical::integer) {
            Some(offset) if 0 < offset && offset <= MAX_OFFSET => Ok(offset),
            _ => Err(Invalid),
        }
    }
    /// Validate one response page and return each entity's canonical bytes
    /// with its `_id`, plus the next cursor. Short pages alone never end a
    /// traversal: a valid count or an actually empty page does.
    pub fn decode_page(&self, cursor: Option<&str>, body: &str) -> Result<Page, Invalid> {
        let offset = self.offset(cursor)?;
        let root = canonical::document(body)?;
        let fields = canonical::pairs(root)?;
        let get = |name: &str| {
            fields
                .iter()
                .find(|(key, _)| key == name)
                .map(|(_, value)| *value)
        };
        if !get("success").is_some_and(canonical::is_true) {
            return Err(Invalid);
        }
        let data = get("data").ok_or(Invalid)?;
        if !data.get().starts_with('[') {
            return Err(Invalid);
        }
        let values = canonical::items(data)?;
        if values.len() > usize::from(self.page_size) {
            return Err(Invalid);
        }
        let mut entities = Vec::with_capacity(values.len());
        for value in values {
            let id = self.identity(value)?;
            if entities.iter().any(|(seen, _)| *seen == id) {
                return Err(Invalid);
            }
            entities.push((id, canonical::encode(value)?));
        }
        let total = match get("meta") {
            None => None,
            Some(meta) if meta.get().starts_with('{') => {
                let meta = canonical::pairs(meta)?;
                match meta.iter().find(|(key, _)| key == "total") {
                    None => None,
                    Some((_, value)) if canonical::is_null(value) => None,
                    Some((_, value)) => match canonical::integer(value) {
                        Some(total) if (0..=MAX_OFFSET).contains(&total) => Some(total),
                        _ => return Err(Invalid),
                    },
                }
            }
            Some(_) => return Err(Invalid),
        };
        let next = offset + entities.len() as i128;
        if let Some(total) = total
            && (next > total || (entities.is_empty() && offset < total))
        {
            return Err(Invalid);
        }
        if next > MAX_OFFSET {
            return Err(Invalid);
        }
        let next_token =
            (!entities.is_empty() && total.is_none_or(|total| next < total)).then(|| {
                format!(
                    "{{\"{}\":{},\"limit\":{},\"offset\":{next}}}",
                    self.resource.cursor_key(),
                    serde_json::to_string(&self.class_name).unwrap_or_default(),
                    self.page_size
                )
            });
        Ok(Page {
            entities,
            next_token,
        })
    }
    fn identity(&self, value: &RawValue) -> Result<String, Invalid> {
        if !value.get().starts_with('{') {
            return Err(Invalid);
        }
        let fields = canonical::pairs(value)?;
        let get = |name: &str| {
            fields
                .iter()
                .find(|(key, _)| key == name)
                .map(|(_, value)| *value)
        };
        let id = get("_id").and_then(canonical::integer).ok_or(Invalid)?;
        if !(1..=MAX_OFFSET).contains(&id)
            || get("_type").and_then(canonical::text).as_deref() != Some(self.class_name.as_str())
        {
            return Err(Invalid);
        }
        Ok(id.to_string())
    }
}

/// One validated page: (`_id`, canonical entity JSON) and the next cursor.
pub struct Page {
    /// Entities in server order.
    pub entities: Vec<(String, String)>,
    /// Opaque continuation, None at the end of this traversal.
    pub next_token: Option<String>,
}
