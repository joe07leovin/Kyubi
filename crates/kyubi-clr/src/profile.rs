//! One bounded interpreter for declarative JSON and delimited-text shapes.
use crate::{Error, Limits, digest, validation::bounded};
use kyubi_core::Hash32;
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Debug,
};

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
/// Supported translation directions.
pub enum Capability {
    /// Decode wire into the value model.
    Read,
    /// Encode the value model to wire.
    Write,
    /// Support both directions.
    Both,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
/// Generic payload family; binary languages implement the port separately.
pub enum Format {
    /// JSON document or exact JSON value.
    Json,
    /// Delimited records with explicit column names.
    Csv {
        /// Ordered column identities.
        columns: Vec<String>,
        /// ASCII field separator.
        delimiter: u8,
    },
}
#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
/// Accepted value grammar without numeric rounding.
pub enum ValueType {
    /// JSON document or exact JSON value.
    Json,
    /// JSON number; every digit is retained.
    Number,
    /// Integer spelling, without fractional conversion.
    Integer,
    /// UTF-8 text value.
    String,
    /// JSON true or false.
    Boolean,
}
#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
/// Supported integer timestamp units.
pub enum TimeFormat {
    /// Milliseconds since the Unix epoch.
    UnixMs,
    /// Whole seconds since the Unix epoch.
    UnixSeconds,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
/// Compiled selectors into one payload.
pub struct Fields {
    /// Declared key spelling or selector.
    pub key: Vec<String>,
    /// Exact value representation or selector.
    pub value: Vec<String>,
    /// Optional source timestamp selector.
    pub time: Option<Vec<String>>,
    /// Reversible quality table, selector or normalized quality code.
    pub quality: Option<Vec<String>>,
    /// Optional source unit text or selector.
    pub unit: Option<Vec<String>>,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
/// Strict declarative language profile.
pub struct Document {
    /// Directions this language supports.
    pub capability: Capability,
    /// Declarative payload family and its layout.
    pub format: Format,
    /// Wire path or company template.
    pub path: Vec<String>,
    /// Declared payload selectors or confirmed mapping cells.
    pub fields: Fields,
    /// Admitted scalar/value grammar.
    pub value_type: ValueType,
    /// Source timestamp representation.
    pub time_format: TimeFormat,
    /// Reversible quality table, selector or normalized quality code.
    pub quality: BTreeMap<String, u8>,
}
/// Values remain exact JSON slices; no floating point conversion is used.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Model {
    /// Declared key spelling or selector.
    pub key: String,
    /// Exact value representation or selector.
    pub value: Box<RawValue>,
    /// Source time in integer Unix milliseconds.
    pub time_ms: Option<i64>,
    /// Reversible quality table, selector or normalized quality code.
    pub quality: Option<u8>,
    /// Optional source unit text or selector.
    pub unit: Option<String>,
    /// The device's own full status word, where its language has one; quality is its class.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<u32>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
/// One path and its exact payload.
pub struct Wire {
    /// Wire path or company template.
    pub path: String,
    /// Exact wire payload bytes.
    pub bytes: Vec<u8>,
}
/// Binary languages implement this same port in their own adapter package.
pub trait Language: Debug + Send + Sync {
    /// Captured content digest.
    fn digest(&self) -> Hash32;
    /// Declared supported directions.
    fn capability(&self) -> Capability;
    /// # Errors
    /// Unsupported direction or malformed/oversized wire data.
    fn decode(&self, wire: &Wire) -> Result<Model, Error>;
    /// # Errors
    /// Unsupported direction or a model the declared language cannot represent.
    fn encode(&self, value: &Model) -> Result<Wire, Error>;
    /// Whether every accepted wire frame must round-trip byte for byte.
    fn lossless(&self) -> bool {
        false
    }
    /// Explicit round-trip guarantee, including any normalization.
    fn fidelity(&self) -> &'static str;
}
#[derive(Clone, Debug)]
/// Immutable, validated language interpreter.
pub struct Profile {
    document: Document,
    limits: Limits,
    digest: Hash32,
}
impl Profile {
    /// Captured payload family, for adapter capability admission.
    pub fn format(&self) -> &Format {
        &self.document.format
    }

    /// Load immutable reviewed bytes using the existing digest-pinned file reader.
    /// # Errors
    /// File pin, budget or profile validation fails.
    pub fn pinned(pin: &kyubi_fs::PinnedText, limits: Limits) -> Result<Self, Error> {
        limits.validate()?;
        if pin.bytes.get() > limits.document_bytes {
            return Err(Error::Budget("profile bytes"));
        }
        let text = pin.read().map_err(Error::Pin)?;
        Self::load(text.as_bytes(), limits)
    }
    /// Compile a profile before accepting any messages.
    /// # Errors
    /// Malformed, oversized, ambiguous or unsupported profile.
    pub fn load(bytes: &[u8], limits: Limits) -> Result<Self, Error> {
        limits.validate()?;
        if bytes.len() > limits.document_bytes {
            return Err(Error::Budget("profile bytes"));
        }
        let raw: &RawValue = serde_json::from_slice(bytes)?;
        bounded(raw, limits.depth, limits.fields)?;
        let d: Document = serde_json::from_slice(bytes)?;
        let paths = std::iter::once(&d.fields.key)
            .chain(std::iter::once(&d.fields.value))
            .chain(d.fields.time.iter())
            .chain(d.fields.quality.iter())
            .chain(d.fields.unit.iter())
            .collect::<Vec<_>>();
        if paths.len() > limits.fields || d.path.len() > limits.depth || d.path.is_empty() {
            return Err(Error::Budget("profile paths"));
        }
        for (i, p) in paths.iter().enumerate() {
            if p.is_empty()
                || p.len() > limits.depth
                || p.iter()
                    .any(|s| s.is_empty() || s.len() > limits.text_bytes)
            {
                return Err(Error::Document("invalid payload path"));
            }
            if paths[..i]
                .iter()
                .any(|q| p.starts_with(q) || q.starts_with(p))
            {
                return Err(Error::Document("overlapping payload paths"));
            }
        }
        if d.path.iter().any(|s| {
            s.is_empty()
                || s.len() > limits.text_bytes
                || s.contains('/')
                || (s.contains(['{', '}']) && s != "{key}")
        }) {
            return Err(Error::Document("invalid wire path segment"));
        }
        if matches!(d.format, Format::Json)
            && paths.iter().any(|path| {
                path.iter()
                    .any(|part| part.bytes().all(|b| b.is_ascii_digit()))
            })
        {
            return Err(Error::Document(
                "JSON selectors require object members, not array indices",
            ));
        }
        if let Format::Csv { columns, delimiter } = &d.format {
            if columns.is_empty()
                || columns.len() > limits.fields
                || columns.iter().collect::<BTreeSet<_>>().len() != columns.len()
                || columns
                    .iter()
                    .any(|s| s.is_empty() || s.len() > limits.text_bytes)
                || matches!(delimiter, b'\r' | b'\n' | b'"' | 0)
                || !delimiter.is_ascii()
            {
                return Err(Error::Document("invalid CSV layout"));
            }
            if paths
                .iter()
                .any(|p| p.len() != 1 || !columns.contains(&p[0]))
            {
                return Err(Error::Document("CSV selector must name a declared column"));
            }
        }
        let mut qualities = BTreeSet::new();
        if d.quality.len() > limits.fields
            || d.quality.iter().any(|(k, v)| {
                k.is_empty()
                    || k.len() > limits.text_bytes
                    || !(1..=3).contains(v)
                    || !qualities.insert(*v)
            })
            || d.fields.quality.is_some() != !d.quality.is_empty()
        {
            return Err(Error::Document(
                "quality table must be reversible and match its selector",
            ));
        }
        Ok(Self {
            document: d,
            limits,
            digest: digest(bytes),
        })
    }
    fn path(&self, key: &str) -> Result<String, Error> {
        if key.is_empty()
            || key.len() > self.limits.text_bytes
            || key.contains('/')
            || key.chars().any(char::is_control)
        {
            return Err(Error::Wire("invalid key segment"));
        }
        Ok(self
            .document
            .path
            .iter()
            .map(|s| if s == "{key}" { key } else { s })
            .collect::<Vec<_>>()
            .join("/"))
    }
    fn value(&self, raw: &RawValue) -> Result<(), Error> {
        let text = raw.get();
        if text.len() > self.limits.message_bytes {
            return Err(Error::Budget("value bytes"));
        }
        let valid = match self.document.value_type {
            ValueType::Json => true,
            ValueType::String => serde_json::from_str::<String>(text).is_ok(),
            ValueType::Boolean => matches!(text, "true" | "false"),
            ValueType::Integer => {
                text.strip_prefix('-')
                    .unwrap_or(text)
                    .bytes()
                    .all(|b| b.is_ascii_digit())
                    && !text.is_empty()
            }
            ValueType::Number => matches!(text.as_bytes().first(), Some(b'-' | b'0'..=b'9')),
        };
        if !valid {
            return Err(Error::Wire("value type mismatch"));
        }
        bounded(raw, self.limits.depth, self.limits.fields)?;
        Ok(())
    }
}
fn raw(text: String) -> Result<Box<RawValue>, Error> {
    Ok(RawValue::from_string(text)?)
}
fn put(
    tree: &mut BTreeMap<String, Box<RawValue>>,
    path: &[String],
    value: Box<RawValue>,
) -> Result<(), Error> {
    let (first, tail) = path
        .split_first()
        .ok_or(Error::Document("empty compiled path"))?;
    if tail.is_empty() {
        tree.insert(first.clone(), value);
    } else {
        let mut child = tree
            .get(first)
            .map(|v| serde_json::from_str(v.get()))
            .transpose()?
            .unwrap_or_default();
        put(&mut child, tail, value)?;
        tree.insert(first.clone(), raw(serde_json::to_string(&child)?)?);
    }
    Ok(())
}
impl Language for Profile {
    /// Captured content digest.
    fn digest(&self) -> Hash32 {
        self.digest
    }
    /// Declared supported directions.
    fn capability(&self) -> Capability {
        self.document.capability
    }
    fn fidelity(&self) -> &'static str {
        "semantic round trip of declared fields; JSON whitespace/key order and CSV quoting/newlines normalize; undeclared fields are not encoded; numeric digits are retained"
    }
    fn decode(&self, wire: &Wire) -> Result<Model, Error> {
        if self.capability() == Capability::Write {
            return Err(Error::Direction);
        }
        if wire.bytes.len() > self.limits.message_bytes {
            return Err(Error::Budget("message bytes"));
        }
        let (root, cells) = match &self.document.format {
            Format::Json => {
                let r: Box<RawValue> = serde_json::from_slice(&wire.bytes)?;
                bounded(&r, self.limits.depth, self.limits.fields)?;
                (Some(r), BTreeMap::new())
            }
            Format::Csv { columns, delimiter } => {
                let mut reader = csv::ReaderBuilder::new()
                    .has_headers(false)
                    .delimiter(*delimiter)
                    .from_reader(wire.bytes.as_slice());
                let mut rows = reader.records();
                let row = rows.next().ok_or(Error::Wire("empty CSV"))??;
                if row.len() != columns.len() || rows.next().is_some() {
                    return Err(Error::Wire("expected one CSV row with declared width"));
                }
                (
                    None,
                    columns
                        .iter()
                        .cloned()
                        .zip(row.iter().map(String::from))
                        .collect(),
                )
            }
        };
        let select = |path: &[String], string: bool| -> Result<Box<RawValue>, Error> {
            if let Some(root) = &root {
                return kyubi_process::json::select(root, path)
                    .map(ToOwned::to_owned)
                    .ok_or(Error::Wire("payload slot missing"));
            }
            let text = cells.get(&path[0]).ok_or(Error::Wire("CSV slot missing"))?;
            raw(if string {
                serde_json::to_string(text)?
            } else {
                text.clone()
            })
        };
        let key: String = serde_json::from_str(select(&self.document.fields.key, true)?.get())?;
        let expected = self.path(&key)?;
        if !wire.path.is_empty() && wire.path != expected {
            return Err(Error::Wire("path does not match payload key"));
        }
        let value = select(
            &self.document.fields.value,
            matches!(self.document.value_type, ValueType::String),
        )?;
        self.value(&value)?;
        let time_ms = self
            .document
            .fields
            .time
            .as_ref()
            .map(|p| -> Result<i64, Error> {
                let n = select(p, false)?
                    .get()
                    .parse::<i64>()
                    .map_err(|_| Error::Wire("time requires integer"))?;
                match self.document.time_format {
                    TimeFormat::UnixMs => Ok(n),
                    TimeFormat::UnixSeconds => {
                        n.checked_mul(1000).ok_or(Error::Wire("time overflow"))
                    }
                }
            })
            .transpose()?;
        let quality = self
            .document
            .fields
            .quality
            .as_ref()
            .map(|p| -> Result<u8, Error> {
                let q: String = serde_json::from_str(select(p, true)?.get())?;
                self.document
                    .quality
                    .get(&q)
                    .copied()
                    .ok_or(Error::Wire("unknown quality"))
            })
            .transpose()?;
        let unit = self
            .document
            .fields
            .unit
            .as_ref()
            .map(|p| -> Result<String, Error> { Ok(serde_json::from_str(select(p, true)?.get())?) })
            .transpose()?;
        if unit
            .as_ref()
            .is_some_and(|s| s.len() > self.limits.text_bytes)
        {
            return Err(Error::Budget("unit bytes"));
        }
        Ok(Model {
            key,
            value,
            time_ms,
            quality,
            unit,
            status: None,
        })
    }
    fn encode(&self, model: &Model) -> Result<Wire, Error> {
        if self.capability() == Capability::Read {
            return Err(Error::Direction);
        }
        if model
            .unit
            .as_ref()
            .is_some_and(|s| s.len() > self.limits.text_bytes)
        {
            return Err(Error::Budget("unit bytes"));
        }
        self.value(&model.value)?;
        let path = self.path(&model.key)?;
        let mut values = vec![
            (
                &self.document.fields.key,
                raw(serde_json::to_string(&model.key)?)?,
            ),
            (&self.document.fields.value, model.value.clone()),
        ];
        if let Some(p) = &self.document.fields.time {
            let n = model.time_ms.ok_or(Error::Wire("time missing"))?;
            let n = match self.document.time_format {
                TimeFormat::UnixMs => n,
                TimeFormat::UnixSeconds if n % 1000 == 0 => n / 1000,
                _ => return Err(Error::Wire("time not representable in seconds")),
            };
            values.push((p, raw(n.to_string())?));
        }
        if let Some(p) = &self.document.fields.quality {
            let q = self
                .document
                .quality
                .iter()
                .find(|(_, v)| Some(**v) == model.quality)
                .map(|(k, _)| k)
                .ok_or(Error::Wire("quality missing"))?;
            values.push((p, raw(serde_json::to_string(q)?)?));
        }
        if let Some(p) = &self.document.fields.unit {
            values.push((
                p,
                raw(serde_json::to_string(
                    model.unit.as_ref().ok_or(Error::Wire("unit missing"))?,
                )?)?,
            ));
        }
        let bytes = match &self.document.format {
            Format::Json => {
                let mut tree = BTreeMap::new();
                for (p, v) in values {
                    put(&mut tree, p, v)?;
                }
                serde_json::to_vec(&tree)?
            }
            Format::Csv { columns, delimiter } => {
                let mut cells = BTreeMap::new();
                for (p, v) in values {
                    let text = if v.get().starts_with('"') {
                        serde_json::from_str(v.get())?
                    } else {
                        v.get().into()
                    };
                    cells.insert(&p[0], text);
                }
                let row = columns
                    .iter()
                    .map(|k| cells.get(k).map(String::as_str).unwrap_or(""))
                    .collect::<Vec<_>>();
                let mut writer = csv::WriterBuilder::new()
                    .delimiter(*delimiter)
                    .from_writer(Vec::new());
                writer.write_record(row)?;
                writer
                    .into_inner()
                    .map_err(|_| Error::Wire("CSV encoder flush"))?
            }
        };
        if bytes.len() > self.limits.message_bytes {
            return Err(Error::Budget("encoded bytes"));
        }
        Ok(Wire { path, bytes })
    }
}
