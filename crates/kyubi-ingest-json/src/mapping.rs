//! Bounded declarative JSON projection, without transport or WAL mutation.
use serde::Deserialize;
use serde_json::{Map, Value};
use std::{
    collections::BTreeSet,
    io::Write,
    num::{NonZeroU8, NonZeroUsize},
};

/// Deployment-selected budgets. All documents also respect the existing
/// business payload ceiling; no execution or network capability is configured.
#[derive(Debug, Clone, Copy)]
pub struct MappingLimits {
    /// Maximum configuration, input and output JSON bytes individually.
    pub document_bytes: NonZeroUsize,
    /// Maximum field-selection rules.
    pub rules: NonZeroUsize,
    /// Maximum pointer segments and output container depth, at most 255.
    pub path_depth: NonZeroU8,
}
/// Fixed diagnostics never echo field values, documents or credentials.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum MappingError {
    /// Configuration, input or projected output exceeds its budget.
    #[error("JSON mapping byte or rule budget exceeded")]
    Budget,
    /// Malformed/ambiguous JSON or invalid configuration.
    #[error("invalid JSON mapping document")]
    Document,
    /// Unsupported schema version.
    #[error("unsupported JSON mapping version")]
    Version,
    /// Invalid JSON pointer or conflicting destination paths.
    #[error("invalid or overlapping JSON mapping paths")]
    Path,
    /// Required source field is absent.
    #[error("required JSON mapping field is missing")]
    Missing,
    /// Present source field has the wrong declared JSON type.
    #[error("JSON mapping field has the wrong type")]
    Type,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    version: u8,
    fields: Vec<Rule>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Rule {
    from: String,
    to: String,
    required: bool,
    kind: Kind,
}
#[derive(Deserialize, Clone, Copy)]
#[serde(rename_all = "snake_case")]
enum Kind {
    Any,
    String,
    Number,
    Boolean,
    Object,
    Array,
    Null,
}
impl Kind {
    fn accepts(self, value: &Value) -> bool {
        match self {
            Self::Any => true,
            Self::String => value.is_string(),
            Self::Number => value.is_number(),
            Self::Boolean => value.is_boolean(),
            Self::Object => value.is_object(),
            Self::Array => value.is_array(),
            Self::Null => value.is_null(),
        }
    }
}
struct CompiledRule {
    from: String,
    to: Vec<String>,
    required: bool,
    kind: Kind,
}
/// Immutable compiled projection. It selects exact values without implicit
/// conversions, expression evaluation, defaults or changes to the source bytes.
pub struct JsonMapping {
    rules: Vec<CompiledRule>,
    bytes: usize,
    digest: kyubi_core::Hash32,
    depth: u8,
}
impl JsonMapping {
    /// Compiles strict version-one JSON pointers and rejects overlapping output
    /// paths so rule order never chooses which value wins.
    pub fn compile(config: &[u8], limits: MappingLimits) -> Result<Self, MappingError> {
        let bytes = limits
            .document_bytes
            .get()
            .min(kyubi_core::business::MAX_PAYLOAD_BYTES);
        if config.len() > bytes {
            return Err(MappingError::Budget);
        }
        let digest =
            kyubi_core::business::payload_digest(config).map_err(|_| MappingError::Budget)?;
        let config: Config = serde_json::from_slice(config).map_err(|_| MappingError::Document)?;
        if config.version != 1 {
            return Err(MappingError::Version);
        }
        if config.fields.is_empty() || config.fields.len() > limits.rules.get() {
            return Err(MappingError::Budget);
        }
        let mut rules = Vec::with_capacity(config.fields.len());
        let mut destinations = BTreeSet::<Vec<String>>::new();
        for rule in config.fields {
            let from = pointer(&rule.from)?;
            let to = pointer(&rule.to)?;
            if from.len().max(to.len()) > usize::from(limits.path_depth.get()) {
                return Err(MappingError::Budget);
            }
            if to.is_empty()
                || destinations
                    .range(..=to.clone())
                    .next_back()
                    .is_some_and(|prior| to.starts_with(prior))
                || destinations
                    .range(to.clone()..)
                    .next()
                    .is_some_and(|next| next.starts_with(&to))
            {
                return Err(MappingError::Path);
            }
            destinations.insert(to.clone());
            rules.push(CompiledRule {
                from: rule.from,
                to,
                required: rule.required,
                kind: rule.kind,
            });
        }
        Ok(Self {
            rules,
            bytes,
            digest,
            depth: limits.path_depth.get(),
        })
    }
    /// SHA-256 of exact validated configuration bytes. Flow activation must also
    /// bind deployment limits and connection/plugin revisions separately.
    pub fn digest(&self) -> kyubi_core::Hash32 {
        self.digest
    }
    /// Produces a derived JSON object. Input bytes are borrowed and unchanged.
    /// Missing optional fields are omitted; explicit null is a present value.
    /// Destination segments create objects; source pointers can select arrays.
    pub fn project(&self, input: &[u8]) -> Result<Vec<u8>, MappingError> {
        if input.len() > self.bytes {
            return Err(MappingError::Budget);
        }
        let input: UniqueValue =
            serde_json::from_slice(input).map_err(|_| MappingError::Document)?;
        let mut output = Map::new();
        let mut remaining = Counter(self.bytes);
        for rule in &self.rules {
            let Some(value) = input.0.pointer(&rule.from) else {
                if rule.required {
                    return Err(MappingError::Missing);
                }
                continue;
            };
            if !rule.kind.accepts(value) {
                return Err(MappingError::Type);
            }
            if !fits_depth(value, usize::from(self.depth).saturating_sub(rule.to.len())) {
                return Err(MappingError::Budget);
            }
            // Charge repeated selections before cloning their contents. A small
            // input cannot amplify into an unbounded intermediate output tree.
            serde_json::to_writer(&mut remaining, value).map_err(|_| MappingError::Budget)?;
            insert(&mut output, &rule.to, value.clone())?;
        }
        let mut writer = BoundedOutput {
            bytes: Vec::new(),
            limit: self.bytes,
        };
        serde_json::to_writer(&mut writer, &output).map_err(|_| MappingError::Budget)?;
        Ok(writer.bytes)
    }
}
fn fits_depth(value: &Value, remaining: usize) -> bool {
    match value {
        Value::Array(values) => {
            remaining > 0 && values.iter().all(|value| fits_depth(value, remaining - 1))
        }
        Value::Object(values) => {
            remaining > 0
                && values
                    .values()
                    .all(|value| fits_depth(value, remaining - 1))
        }
        _ => true,
    }
}
fn pointer(value: &str) -> Result<Vec<String>, MappingError> {
    if value.chars().any(char::is_control) {
        return Err(MappingError::Path);
    }
    if value.is_empty() {
        return Ok(Vec::new());
    }
    let value = value.strip_prefix('/').ok_or(MappingError::Path)?;
    value
        .split('/')
        .map(|token| {
            let mut chars = token.chars();
            let mut result = String::new();
            while let Some(c) = chars.next() {
                result.push(if c == '~' {
                    match chars.next() {
                        Some('0') => '~',
                        Some('1') => '/',
                        _ => return Err(MappingError::Path),
                    }
                } else {
                    c
                });
            }
            Ok(result)
        })
        .collect()
}
fn insert(
    output: &mut Map<String, Value>,
    path: &[String],
    value: Value,
) -> Result<(), MappingError> {
    let (last, parents) = path.split_last().ok_or(MappingError::Path)?;
    let mut current = output;
    for parent in parents {
        current = current
            .entry(parent.clone())
            .or_insert_with(|| Value::Object(Map::new()))
            .as_object_mut()
            .ok_or(MappingError::Path)?;
    }
    current.insert(last.clone(), value);
    Ok(())
}
struct Counter(usize);
impl Write for Counter {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0 = self
            .0
            .checked_sub(bytes.len())
            .ok_or_else(|| std::io::Error::other("mapping budget"))?;
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
struct BoundedOutput {
    bytes: Vec<u8>,
    limit: usize,
}
impl Write for BoundedOutput {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if bytes.len() > self.limit.saturating_sub(self.bytes.len()) {
            return Err(std::io::Error::other("mapping budget"));
        }
        self.bytes.extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

// Value's usual decoder accepts duplicate object keys. Reject ambiguity in
// mapping inputs, including nested objects, while retaining exact JSON types.
struct UniqueValue(Value);
impl<'de> Deserialize<'de> for UniqueValue {
    fn deserialize<D: serde::Deserializer<'de>>(de: D) -> Result<Self, D::Error> {
        struct Visitor;
        impl<'de> serde::de::Visitor<'de> for Visitor {
            type Value = UniqueValue;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("unambiguous JSON")
            }
            fn visit_bool<E: serde::de::Error>(self, v: bool) -> Result<Self::Value, E> {
                Ok(UniqueValue(Value::Bool(v)))
            }
            fn visit_i64<E: serde::de::Error>(self, v: i64) -> Result<Self::Value, E> {
                Ok(UniqueValue(v.into()))
            }
            fn visit_u64<E: serde::de::Error>(self, v: u64) -> Result<Self::Value, E> {
                Ok(UniqueValue(v.into()))
            }
            fn visit_f64<E: serde::de::Error>(self, v: f64) -> Result<Self::Value, E> {
                serde_json::Number::from_f64(v)
                    .map(|n| UniqueValue(Value::Number(n)))
                    .ok_or_else(|| E::custom("non-finite number"))
            }
            fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<Self::Value, E> {
                Ok(UniqueValue(Value::String(v.into())))
            }
            fn visit_unit<E: serde::de::Error>(self) -> Result<Self::Value, E> {
                Ok(UniqueValue(Value::Null))
            }
            fn visit_seq<A: serde::de::SeqAccess<'de>>(
                self,
                mut seq: A,
            ) -> Result<Self::Value, A::Error> {
                let mut result = Vec::new();
                while let Some(value) = seq.next_element::<UniqueValue>()? {
                    result.push(value.0);
                }
                Ok(UniqueValue(Value::Array(result)))
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut map: A,
            ) -> Result<Self::Value, A::Error> {
                let mut result = Map::new();
                while let Some(key) = map.next_key::<String>()? {
                    if result.contains_key(&key) {
                        return Err(serde::de::Error::custom("duplicate JSON field"));
                    }
                    result.insert(key, map.next_value::<UniqueValue>()?.0);
                }
                Ok(UniqueValue(Value::Object(result)))
            }
        }
        de.deserialize_any(Visitor)
    }
}
