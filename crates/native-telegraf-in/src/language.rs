//! Line-protocol writes on the shared translation port. One line, at the request parameters
//! it was written with (`k=v&...`), decodes into one value model per field: the sealed
//! payload, its point key and source time. The line grammar is the translation core's
//! line-protocol module; the request parameters and precisions are the reviewed
//! `request.toml`.
use kyubi_clr::{
    Error,
    profile::{Capability, Language, Model, Wire},
};
use kyubi_core::Hash32;
use kyubi_push_source::{Address, Issue, Policy};
use serde_json::value::RawValue;
use std::collections::BTreeMap;

#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    parameters: Vec<String>,
    default: String,
    precision: BTreeMap<String, i64>,
}

/// One request's admitted parameters and its precision.
pub(crate) struct Query {
    pub fields: BTreeMap<String, String>,
    pub precision: String,
    pub multiplier: i64,
}

/// The reviewed request table under the package policy.
pub struct LineLanguage {
    request: Request,
    policy: Policy,
    digest: Hash32,
}

impl std::fmt::Debug for LineLanguage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LineLanguage")
            .field("request", &self.request)
            .finish_non_exhaustive()
    }
}

impl LineLanguage {
    /// The reviewed request table (`request.toml`, or the compiled default), bounded by
    /// the policy the request is read under.
    /// # Errors
    /// The table is invalid.
    pub fn load(policy: Policy) -> Result<Self, String> {
        Self::new(
            &kyubi_source_process::data::text(
                "request.toml",
                include_str!("../../../connectors/native-telegraf-in/request.toml"),
            )?,
            policy,
        )
    }

    /// Validate a request table before any request is read.
    /// # Errors
    /// Unknown fields, empty or non-identifier names, a default that is no precision, or a
    /// precision that is not a positive number of nanoseconds.
    pub fn new(text: &str, policy: Policy) -> Result<Self, String> {
        let request: Request = toml::from_str(text).map_err(|_| "Invalid request table")?;
        let name = |s: &String| {
            !s.is_empty()
                && s.len() <= policy.sample_bytes.get()
                && s.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
        };
        let mut seen = std::collections::BTreeSet::new();
        if request.parameters.len() > policy.channels.get()
            || request.precision.len() > policy.channels.get()
            || !request.parameters.iter().all(|p| name(p) && seen.insert(p))
            || !request.precision.keys().all(name)
            || request.precision.values().any(|n| *n <= 0)
            || !request.precision.contains_key(&request.default)
        {
            return Err("Invalid request table".into());
        }
        let digest = kyubi_clr::digest(format!("influx-line-request/1 {request:?}").as_bytes());
        Ok(Self {
            request,
            policy,
            digest,
        })
    }

    /// Admit a request's parameters.
    pub(crate) fn query(&self, address: &Address) -> Result<Query, Issue> {
        let mut fields = BTreeMap::new();
        for (key, value) in &address.parameters {
            if !self.request.parameters.contains(key)
                || fields.insert(key.clone(), value.clone()).is_some()
            {
                return Err(Issue::new(0, "unknown_or_duplicate_query_parameter"));
            }
        }
        let precision = fields
            .get("precision")
            .unwrap_or(&self.request.default)
            .clone();
        let multiplier = *self
            .request
            .precision
            .get(&precision)
            .ok_or(Issue::new(0, "unsupported_precision"))?;
        Ok(Query {
            fields,
            precision,
            multiplier,
        })
    }

    /// The value model of one field of one line: its sealed payload, point and time.
    pub(crate) fn model(
        &self,
        line: &str,
        parsed: &kyubi_clr::influx_line::Line,
        field: &str,
        value: &kyubi_clr::influx_line::Value,
        timestamp: Option<i64>,
        query: &Query,
    ) -> Result<Model, &'static str> {
        let point = kyubi_clr::influx_line::point_key(&parsed.measurement, &parsed.tags, field)
            .map_err(|_| "invalid_point")?;
        let id = kyubi_push_source::identity(
            serde_json::to_string(&(&point, line, &query.precision))
                .map_err(|_| "identity_encoding")?
                .as_bytes(),
        );
        let payload = kyubi_push_source::payload(
            &serde_json::json!({"identity":id,"point":point,"measurement":parsed.measurement,"tags":parsed.tags,"field":field,"value_type":value.kind,"value":value.value,"timestamp_ns":timestamp.map(|t|t.to_string()),"precision":query.precision,"wire_line":line,"request":query.fields}),
            &self.policy,
        )
        .map_err(|e| e.cause)?;
        Ok(Model {
            key: point,
            value: RawValue::from_string(String::from_utf8(payload).map_err(|_| "utf8_required")?)
                .map_err(|_| "payload_encoding")?,
            time_ms: timestamp.map(|t| t.div_euclid(1_000_000)),
            quality: None,
            unit: None,
            status: None,
        })
    }
}

/// The canonical request parameters of a wire path.
fn address(path: &str) -> Address {
    Address {
        path: String::new(),
        parameters: path
            .split('&')
            .filter(|pair| !pair.is_empty())
            .map(|pair| {
                let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
                (name.to_owned(), value.to_owned())
            })
            .collect(),
    }
}

fn path(fields: &BTreeMap<String, String>) -> String {
    fields
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("&")
}

impl Language for LineLanguage {
    fn digest(&self) -> Hash32 {
        self.digest
    }
    fn capability(&self) -> Capability {
        Capability::Both
    }
    fn lossless(&self) -> bool {
        true
    }
    fn fidelity(&self) -> &'static str {
        "lossless: every sealed field keeps its exact line and request parameters"
    }
    fn decode(&self, wire: &Wire) -> Result<Model, Error> {
        let mut all = self.decode_all(wire)?;
        match all.len() {
            1 => all.pop().ok_or(Error::Wire("no field")),
            _ => Err(Error::Wire("expected exactly one field")),
        }
    }
    fn encode(&self, model: &Model) -> Result<Wire, Error> {
        self.encode_all(std::slice::from_ref(model))
    }
    fn decode_all(&self, wire: &Wire) -> Result<Vec<Model>, Error> {
        if wire.bytes.len() > self.policy.sample_bytes.get() {
            return Err(Error::Budget("message bytes"));
        }
        let query = self
            .query(&address(&wire.path))
            .map_err(|_| Error::Wire("request parameters"))?;
        if path(&query.fields) != wire.path {
            return Err(Error::Wire("request parameters are not canonical"));
        }
        let line = std::str::from_utf8(&wire.bytes).map_err(|_| Error::Wire("utf8_required"))?;
        if line.contains('\n') || line.ends_with('\r') {
            return Err(Error::Wire("exactly one line"));
        }
        let parsed = kyubi_clr::influx_line::parse(line)
            .map_err(Error::Wire)?
            .ok_or(Error::Wire("no line"))?;
        if parsed.duplicated() {
            return Err(Error::Wire("duplicate_field"));
        }
        let timestamp = parsed
            .timestamp
            .map(|t| t.checked_mul(query.multiplier))
            .map(|t| t.ok_or(Error::Wire("timestamp_precision_overflow")))
            .transpose()?;
        parsed
            .fields
            .iter()
            .map(|(field, value)| {
                let value = value.as_ref().map_err(|cause| Error::Wire(cause))?;
                self.model(line, &parsed, field, value, timestamp, &query)
                    .map_err(Error::Wire)
            })
            .collect()
    }
    fn encode_all(&self, models: &[Model]) -> Result<Wire, Error> {
        #[derive(serde::Deserialize)]
        struct Sealed {
            wire_line: String,
            request: BTreeMap<String, String>,
        }
        let first: Sealed =
            serde_json::from_str(models.first().ok_or(Error::Wire("no field"))?.value.get())?;
        let wire = Wire {
            path: path(&first.request),
            bytes: first.wire_line.into_bytes(),
        };
        // Only what decodes back to exactly these models is encoded.
        if serde_json::to_vec(&self.decode_all(&wire)?)? != serde_json::to_vec(models)? {
            return Err(Error::Wire("models are not one exact line"));
        }
        Ok(wire)
    }
}
