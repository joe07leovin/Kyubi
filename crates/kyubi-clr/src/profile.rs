//! One bounded interpreter for declarative JSON, delimited-text and plain-text shapes.
use crate::{
    Error, Limits, digest,
    validation::{bounded, members},
};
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
    /// The whole payload is the value's text (one value per message); the key is
    /// the wire path's `{key}` or `{key*}` segment.
    Text,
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
/// Supported timestamp representations.
pub enum TimeFormat {
    /// Milliseconds since the Unix epoch.
    UnixMs,
    /// Whole seconds since the Unix epoch.
    UnixSeconds,
    /// RFC 3339 text. Encoded as `YYYY-MM-DDTHH:MM:SS.mmmZ`; digits finer than a
    /// millisecond are cut on decode.
    Rfc3339,
}
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
/// A payload slot a source may leave out of a record.
pub enum Slot {
    /// Source time.
    Time,
    /// Source quality; a missing quality reads as `quality_absent`.
    Quality,
    /// Engineering unit.
    Unit,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
/// Compiled selectors into one payload.
pub struct Fields {
    /// Key selector in the record. Empty when the key is the wire path's `{key}` or
    /// `{key*}` segment, or the member name of a `{}` record step.
    #[serde(default)]
    pub key: Vec<String>,
    /// Exact value representation or selector; empty only for the text format.
    #[serde(default)]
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
    /// Wire path or company template. `{key}` is one key segment; `{key*}`, only as
    /// the last segment, is the rest of the path (the key may then hold `/`).
    pub path: Vec<String>,
    /// Declared payload selectors or confirmed mapping cells.
    pub fields: Fields,
    /// Admitted scalar/value grammar.
    pub value_type: ValueType,
    /// Source timestamp representation.
    pub time_format: TimeFormat,
    /// Reversible quality table, selector or normalized quality code.
    pub quality: BTreeMap<String, u8>,
    /// Steps from the payload root to its records: a member name, `[]` (each array
    /// element) or `{}` (each object member; its name is the key). Empty: one record.
    #[serde(default)]
    pub records: Vec<String>,
    /// Slots a record may leave out; a missing required slot refuses that record.
    #[serde(default)]
    pub optional: BTreeSet<Slot>,
    /// Quality class of a record that carries none (a source that omits "good").
    #[serde(default)]
    pub quality_absent: Option<u8>,
}
/// Values remain exact JSON slices; no floating point conversion is used.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Model {
    /// Declared key spelling or selector.
    pub key: String,
    /// Exact value representation or selector. JSON `null` is an unknown value.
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
    /// Every record one wire message carries, in wire order.
    /// # Errors
    /// As [`Language::decode`]; one malformed record refuses the message.
    fn decode_all(&self, wire: &Wire) -> Result<Vec<Model>, Error> {
        Ok(vec![self.decode(wire)?])
    }
    /// One wire message carrying these records.
    /// # Errors
    /// As [`Language::encode`], or the language carries one record per message.
    fn encode_all(&self, values: &[Model]) -> Result<Wire, Error> {
        match values {
            [one] => self.encode(one),
            _ => Err(Error::Wire("language carries one record per message")),
        }
    }
}
#[derive(Clone, Debug)]
/// Immutable, validated language interpreter.
pub struct Profile {
    document: Document,
    limits: Limits,
    digest: Hash32,
}
const KEY: &str = "{key}";
const KEY_REST: &str = "{key*}";
const EACH: &str = "[]";
const MEMBERS: &str = "{}";
#[derive(Clone, Copy, PartialEq, Eq)]
enum KeyFrom {
    Payload,
    Member,
    Path,
}
type Tree = BTreeMap<String, Box<RawValue>>;
/// A record with the member name a `{}` step gave it.
type Record = (Option<String>, Box<RawValue>);
/// Reads one slot of the current record.
type Select<'a> = dyn Fn(&[String], bool) -> Result<Option<Box<RawValue>>, Error> + 'a;
/// Payload slots of one record, keyed by selector.
type Slots<'a> = Vec<(&'a Vec<String>, Box<RawValue>)>;
impl Profile {
    /// Captured payload family, for adapter capability admission.
    pub fn format(&self) -> &Format {
        &self.document.format
    }
    /// The admitted declaration, for packages that list what a language reads.
    pub fn document(&self) -> &Document {
        &self.document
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
        let text = matches!(d.format, Format::Text);
        let paths = [Some(&d.fields.key), Some(&d.fields.value)]
            .into_iter()
            .flatten()
            .filter(|p| !p.is_empty())
            .chain(d.fields.time.iter())
            .chain(d.fields.quality.iter())
            .chain(d.fields.unit.iter())
            .collect::<Vec<_>>();
        if paths.len() > limits.fields
            || d.path.len() > limits.depth
            || d.path.is_empty()
            || d.records.len() > limits.depth
        {
            return Err(Error::Budget("profile paths"));
        }
        if text
            != (d.fields.value.is_empty()
                && d.fields.key.is_empty()
                && d.fields.time.is_none()
                && d.fields.quality.is_none()
                && d.fields.unit.is_none())
        {
            return Err(Error::Document(
                "the text format carries only the value; every other format selects it",
            ));
        }
        if !text && d.fields.value.is_empty() {
            return Err(Error::Document("value selector missing"));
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
        let keys = d
            .path
            .iter()
            .filter(|s| *s == KEY || *s == KEY_REST)
            .count();
        if keys > 1
            || d.path[..d.path.len() - 1].iter().any(|s| s == KEY_REST)
            || d.path.iter().any(|s| {
                s.is_empty()
                    || s.len() > limits.text_bytes
                    || s.contains(['/', '+', '#'])
                    || s.chars().any(char::is_control)
                    || (s.contains(['{', '}']) && s != KEY && s != KEY_REST)
            })
        {
            return Err(Error::Document("invalid wire path segment"));
        }
        let member_steps = d.records.iter().filter(|s| *s == MEMBERS).count();
        // A payload key may also appear in the path, which must then agree with it.
        let sources = usize::from(!d.fields.key.is_empty()) + member_steps;
        if sources > 1 || (sources == 0 && keys == 0) {
            return Err(Error::Document(
                "the key comes from one place: payload, record member or wire path",
            ));
        }
        if !d.records.is_empty()
            && (!matches!(d.format, Format::Json)
                || keys != 0
                || d.records
                    .iter()
                    .any(|s| s.is_empty() || s.len() > limits.text_bytes))
        {
            return Err(Error::Document(
                "record steps need JSON and a literal wire path",
            ));
        }
        if matches!(d.format, Format::Json)
            && paths
                .iter()
                .map(|p| p.iter())
                .chain(std::iter::once(d.records.iter()))
                .flatten()
                .any(|part| part.bytes().all(|b| b.is_ascii_digit()))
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
        let declared = |slot: &Slot| match slot {
            Slot::Time => d.fields.time.is_some(),
            Slot::Quality => d.fields.quality.is_some(),
            Slot::Unit => d.fields.unit.is_some(),
        };
        if !d.optional.iter().all(declared)
            || d.quality_absent
                .is_some_and(|q| !(1..=3).contains(&q) || !d.optional.contains(&Slot::Quality))
        {
            return Err(Error::Document(
                "optional slots must be declared; an absent quality needs an optional quality",
            ));
        }
        Ok(Self {
            document: d,
            limits,
            digest: digest(bytes),
        })
    }
    fn key_from(&self) -> KeyFrom {
        if !self.document.fields.key.is_empty() {
            KeyFrom::Payload
        } else if self.document.records.iter().any(|s| s == MEMBERS) {
            KeyFrom::Member
        } else {
            KeyFrom::Path
        }
    }
    fn valid_key(&self, key: &str, rest: bool) -> bool {
        !key.is_empty()
            && key.len() <= self.limits.text_bytes
            && !key.chars().any(char::is_control)
            && !key.contains(['+', '#'])
            && if rest {
                key.split('/').all(|s| !s.is_empty())
            } else {
                !key.contains('/')
            }
    }
    fn path(&self, key: &str) -> Result<String, Error> {
        let rest = self.document.path.iter().any(|s| s == KEY_REST);
        if !self.valid_key(key, rest) {
            return Err(Error::Wire("invalid key segment"));
        }
        Ok(self
            .document
            .path
            .iter()
            .map(|s| if s == KEY || s == KEY_REST { key } else { s })
            .collect::<Vec<_>>()
            .join("/"))
    }
    /// The key named by a wire path, for languages whose key is a path segment.
    fn key_in_path(&self, path: &str) -> Result<String, Error> {
        if path.len() > self.limits.text_bytes {
            return Err(Error::Budget("wire path bytes"));
        }
        let parts = path.split('/').collect::<Vec<_>>();
        let template = &self.document.path;
        let mut key = None;
        for (i, segment) in template.iter().enumerate() {
            if segment == KEY_REST {
                if parts.len() <= i {
                    return Err(Error::Wire("path does not match profile"));
                }
                key = Some(parts[i..].join("/"));
                break;
            }
            let Some(part) = parts.get(i) else {
                return Err(Error::Wire("path does not match profile"));
            };
            if segment == KEY {
                key = Some((*part).to_owned());
            } else if segment != part {
                return Err(Error::Wire("path does not match profile"));
            }
            if i + 1 == template.len() && parts.len() != template.len() {
                return Err(Error::Wire("path does not match profile"));
            }
        }
        let key = key.ok_or(Error::Wire("path does not match profile"))?;
        // Rendering back must give the same path: rejects empty or wildcard segments.
        if self.path(&key)? != path {
            return Err(Error::Wire("path does not match profile"));
        }
        Ok(key)
    }
    fn value(&self, raw: &RawValue) -> Result<(), Error> {
        let text = raw.get();
        if text.len() > self.limits.message_bytes {
            return Err(Error::Budget("value bytes"));
        }
        let valid = text == "null"
            || match self.document.value_type {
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
                ValueType::Number => {
                    matches!(text.as_bytes().first(), Some(b'-' | b'0'..=b'9'))
                }
            };
        if !valid {
            return Err(Error::Wire("value type mismatch"));
        }
        bounded(raw, self.limits.depth, self.limits.fields)?;
        Ok(())
    }
    fn optional(&self, slot: Slot) -> bool {
        self.document.optional.contains(&slot)
    }
    /// The records under the payload root, each with its member name when a `{}` step named it.
    fn records(&self, root: Box<RawValue>) -> Result<Vec<Record>, Error> {
        let mut current = vec![(None, root)];
        for step in &self.document.records {
            let mut next = Vec::new();
            for (member, value) in current {
                match step.as_str() {
                    EACH => {
                        if !value.get().starts_with('[') {
                            return Err(Error::Wire("record step expects an array"));
                        }
                        let items: Vec<Box<RawValue>> = serde_json::from_str(value.get())?;
                        next.extend(items.into_iter().map(|v| (member.clone(), v)));
                    }
                    MEMBERS => {
                        if !value.get().starts_with('{') {
                            return Err(Error::Wire("record step expects an object"));
                        }
                        next.extend(
                            members(&value)?
                                .into_iter()
                                .map(|(name, v)| (Some(name), v.to_owned())),
                        );
                    }
                    name => {
                        let child = kyubi_process::json::select(&value, &[name.to_owned()])
                            .ok_or(Error::Wire("records missing"))?;
                        next.push((member, child.to_owned()));
                    }
                }
                if next.len() > self.limits.channels {
                    return Err(Error::Budget("records per message"));
                }
            }
            current = next;
        }
        Ok(current)
    }
    fn time(&self, raw: &RawValue) -> Result<i64, Error> {
        let text = raw.get();
        match self.document.time_format {
            TimeFormat::UnixMs => text
                .parse::<i64>()
                .map_err(|_| Error::Wire("time requires integer")),
            TimeFormat::UnixSeconds => text
                .parse::<i64>()
                .map_err(|_| Error::Wire("time requires integer"))?
                .checked_mul(1000)
                .ok_or(Error::Wire("time overflow")),
            TimeFormat::Rfc3339 => {
                let text: String = serde_json::from_str(text)
                    .map_err(|_| Error::Wire("time requires RFC 3339 text"))?;
                crate::time::parse(&text)
            }
        }
    }
    fn record(
        &self,
        select: &Select<'_>,
        member: Option<String>,
        wire_path: &str,
    ) -> Result<Model, Error> {
        let fields = &self.document.fields;
        let required = |slot: Option<Slot>, path: &[String], string: bool| {
            let found = select(path, string)?.filter(|v| v.get() != "null" || slot.is_none());
            match (found, slot) {
                (Some(v), _) => Ok(Some(v)),
                (None, Some(s)) if self.optional(s) => Ok(None),
                (None, _) => Err(Error::Wire("payload slot missing")),
            }
        };
        let key = match self.key_from() {
            KeyFrom::Payload => {
                let raw = required(None, &fields.key, true)?
                    .ok_or(Error::Wire("payload slot missing"))?;
                serde_json::from_str::<String>(raw.get())?
            }
            KeyFrom::Member => member.ok_or(Error::Wire("record has no member name"))?,
            KeyFrom::Path => self.key_in_path(wire_path)?,
        };
        if !wire_path.is_empty() && self.path(&key)? != wire_path {
            return Err(Error::Wire("path does not match payload key"));
        }
        let value = required(
            None,
            &fields.value,
            matches!(self.document.value_type, ValueType::String),
        )?
        .ok_or(Error::Wire("payload slot missing"))?;
        self.value(&value)?;
        let time_ms = match &fields.time {
            Some(p) => required(
                Some(Slot::Time),
                p,
                matches!(self.document.time_format, TimeFormat::Rfc3339),
            )?
            .map(|v| self.time(&v))
            .transpose()?,
            None => None,
        };
        let quality = match &fields.quality {
            Some(p) => match required(Some(Slot::Quality), p, true)? {
                Some(v) => {
                    let text = v.get();
                    let q = if text.starts_with('"') {
                        serde_json::from_str::<String>(text)?
                    } else {
                        text.to_owned()
                    };
                    Some(
                        self.document
                            .quality
                            .get(&q)
                            .copied()
                            .ok_or(Error::Wire("unknown quality"))?,
                    )
                }
                None => self.document.quality_absent,
            },
            None => None,
        };
        let unit = match &fields.unit {
            Some(p) => required(Some(Slot::Unit), p, true)?
                .map(|v| serde_json::from_str::<String>(v.get()))
                .transpose()?,
            None => None,
        };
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
    /// The payload slots of one record, keyed by selector.
    fn slots(&self, model: &Model) -> Result<Slots<'_>, Error> {
        let fields = &self.document.fields;
        if model
            .unit
            .as_ref()
            .is_some_and(|s| s.len() > self.limits.text_bytes)
        {
            return Err(Error::Budget("unit bytes"));
        }
        self.value(&model.value)?;
        let mut values = Vec::new();
        if !fields.key.is_empty() {
            values.push((&fields.key, raw(serde_json::to_string(&model.key)?)?));
        }
        values.push((&fields.value, model.value.clone()));
        if let Some(p) = &fields.time {
            match model.time_ms {
                None if self.optional(Slot::Time) => {}
                None => return Err(Error::Wire("time missing")),
                Some(n) => values.push((
                    p,
                    match self.document.time_format {
                        TimeFormat::UnixMs => raw(n.to_string())?,
                        TimeFormat::UnixSeconds if n % 1000 == 0 => raw((n / 1000).to_string())?,
                        TimeFormat::UnixSeconds => {
                            return Err(Error::Wire("time not representable in seconds"));
                        }
                        TimeFormat::Rfc3339 => {
                            raw(serde_json::to_string(&crate::time::format(n)?)?)?
                        }
                    },
                )),
            }
        }
        if let Some(p) = &fields.quality {
            let absent = self.optional(Slot::Quality)
                && (model.quality.is_none() || model.quality == self.document.quality_absent);
            if !absent {
                let q = self
                    .document
                    .quality
                    .iter()
                    .find(|(_, v)| Some(**v) == model.quality)
                    .map(|(k, _)| k)
                    .ok_or(Error::Wire("quality missing"))?;
                // A table word that is itself a JSON number or boolean is written as one.
                let literal = serde_json::from_str::<serde_json::Value>(q)
                    .is_ok_and(|v| v.is_number() || v.is_boolean());
                values.push((
                    p,
                    if literal {
                        raw(q.clone())?
                    } else {
                        raw(serde_json::to_string(q)?)?
                    },
                ));
            }
        }
        if let Some(p) = &fields.unit {
            match &model.unit {
                None if self.optional(Slot::Unit) => {}
                None => return Err(Error::Wire("unit missing")),
                Some(u) => values.push((p, raw(serde_json::to_string(u)?)?)),
            }
        }
        Ok(values)
    }
    fn tree(&self, model: &Model) -> Result<Tree, Error> {
        let mut tree = BTreeMap::new();
        for (p, v) in self.slots(model)? {
            put(&mut tree, p, v)?;
        }
        Ok(tree)
    }
    fn nest(&self, steps: &[String], records: &[(&Model, Tree)]) -> Result<Box<RawValue>, Error> {
        let Some((step, rest)) = steps.split_first() else {
            return match records {
                [(_, tree)] => raw(serde_json::to_string(tree)?),
                _ => Err(Error::Wire("records do not fit one value")),
            };
        };
        let iterates = rest.iter().any(|s| s == EACH || s == MEMBERS);
        match step.as_str() {
            EACH if iterates => raw(serde_json::to_string(&[self.nest(rest, records)?])?),
            EACH => raw(serde_json::to_string(
                &records
                    .iter()
                    .map(|r| self.nest(rest, std::slice::from_ref(r)))
                    .collect::<Result<Vec<_>, _>>()?,
            )?),
            MEMBERS => {
                // Members keep record order, so a decode of the encoding lists them alike.
                let mut seen = BTreeSet::new();
                let mut parts = Vec::with_capacity(records.len());
                for r in records {
                    if !seen.insert(r.0.key.as_str()) {
                        return Err(Error::Collision(r.0.key.clone()));
                    }
                    parts.push(format!(
                        "{}:{}",
                        serde_json::to_string(&r.0.key)?,
                        self.nest(rest, std::slice::from_ref(r))?.get()
                    ));
                }
                raw(format!("{{{}}}", parts.join(",")))
            }
            name => raw(serde_json::to_string(&BTreeMap::from([(
                name.to_owned(),
                self.nest(rest, records)?,
            )]))?),
        }
    }
}
fn raw(text: String) -> Result<Box<RawValue>, Error> {
    Ok(RawValue::from_string(text)?)
}
fn put(tree: &mut Tree, path: &[String], value: Box<RawValue>) -> Result<(), Error> {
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
        "semantic round trip of declared fields; JSON whitespace/key order and CSV quoting/newlines normalize; undeclared fields are not encoded; numeric digits are retained; RFC 3339 times normalize to UTC milliseconds"
    }
    fn decode(&self, wire: &Wire) -> Result<Model, Error> {
        let mut all = self.decode_all(wire)?;
        match all.len() {
            1 => all.pop().ok_or(Error::Wire("no record")),
            _ => Err(Error::Wire("expected exactly one record")),
        }
    }
    fn encode(&self, model: &Model) -> Result<Wire, Error> {
        self.encode_all(std::slice::from_ref(model))
    }
    fn decode_all(&self, wire: &Wire) -> Result<Vec<Model>, Error> {
        if self.capability() == Capability::Write {
            return Err(Error::Direction);
        }
        if wire.bytes.len() > self.limits.message_bytes {
            return Err(Error::Budget("message bytes"));
        }
        match &self.document.format {
            Format::Text => {
                let text = std::str::from_utf8(&wire.bytes)
                    .map_err(|_| Error::Wire("text payload must be UTF-8"))?;
                let value = match self.document.value_type {
                    ValueType::String => raw(serde_json::to_string(text)?)?,
                    _ => serde_json::from_str::<Box<RawValue>>(text)
                        .map_err(|_| Error::Wire("value type mismatch"))?,
                };
                self.value(&value)?;
                Ok(vec![Model {
                    key: self.key_in_path(&wire.path)?,
                    value,
                    time_ms: None,
                    quality: None,
                    unit: None,
                    status: None,
                }])
            }
            Format::Json => {
                let root: Box<RawValue> = serde_json::from_slice(&wire.bytes)?;
                let width = if self.document.records.is_empty() {
                    self.limits.fields
                } else {
                    self.limits.channels
                };
                bounded(&root, self.limits.depth, width)?;
                self.records(root)?
                    .into_iter()
                    .map(|(member, record)| {
                        bounded(&record, self.limits.depth, self.limits.fields)?;
                        let select = |path: &[String], _: bool| {
                            Ok(kyubi_process::json::select(&record, path).map(ToOwned::to_owned))
                        };
                        self.record(&select, member, &wire.path)
                    })
                    .collect()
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
                let cells: BTreeMap<String, String> = columns
                    .iter()
                    .cloned()
                    .zip(row.iter().map(String::from))
                    .collect();
                let select = |path: &[String], string: bool| {
                    let Some(text) = cells.get(&path[0]) else {
                        return Ok(None);
                    };
                    Ok(Some(raw(if string {
                        serde_json::to_string(text)?
                    } else {
                        text.clone()
                    })?))
                };
                Ok(vec![self.record(&select, None, &wire.path)?])
            }
        }
    }
    fn encode_all(&self, models: &[Model]) -> Result<Wire, Error> {
        if self.capability() == Capability::Read {
            return Err(Error::Direction);
        }
        let first = models.first().ok_or(Error::Wire("no record to encode"))?;
        if models.len() > self.limits.channels {
            return Err(Error::Budget("records per message"));
        }
        if self.key_from() == KeyFrom::Path && models.len() != 1 {
            return Err(Error::Wire("a path key carries one record per message"));
        }
        if self.key_from() == KeyFrom::Payload
            && self.document.records.is_empty()
            && models.len() != 1
        {
            return Err(Error::Wire("language carries one record per message"));
        }
        let path = self.path(&first.key)?;
        let bytes = match &self.document.format {
            Format::Text => {
                self.value(&first.value)?;
                let text = first.value.get();
                match self.document.value_type {
                    ValueType::String => serde_json::from_str::<String>(text)
                        .map_err(|_| Error::Wire("value type mismatch"))?
                        .into_bytes(),
                    _ => text.as_bytes().to_vec(),
                }
            }
            Format::Json => {
                let records = models
                    .iter()
                    .map(|m| Ok((m, self.tree(m)?)))
                    .collect::<Result<Vec<_>, Error>>()?;
                self.nest(&self.document.records, &records)?
                    .get()
                    .as_bytes()
                    .to_vec()
            }
            Format::Csv { columns, delimiter } => {
                let mut cells = BTreeMap::new();
                for (p, v) in self.slots(first)? {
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
