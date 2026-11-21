//! Bounded declarative JSON projection, without transport or WAL mutation.
use crate::json::UniqueValue;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::{
    collections::BTreeSet,
    io::Write,
    num::{NonZeroU8, NonZeroUsize},
};

/// Deployment-selected budgets. All documents also respect the existing
/// business payload ceiling; no execution or network capability is configured.
#[derive(Debug, Clone, Copy, serde::Deserialize)]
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
    #[serde(default)]
    pattern: Option<String>,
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
    pattern: Option<regex::Regex>,
}
/// Per-field evidence. Proposals never change the captured mapping or raw record.
#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct FieldIssue {
    /// Source JSON pointer, with no field value or credential in diagnostics.
    pub path: String,
    /// Why this field was not projected.
    pub cause: FieldCause,
}
/// Stable, vendor-neutral causes; names and formats come only from package data.
#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum FieldCause {
    /// No mapping rule: retained in the raw record, proposed for review.
    Unmapped,
    /// Expected field disappeared: removal/rename requires a reviewed mapping.
    Missing,
    /// Present field has the wrong JSON type.
    Type,
    /// Present value is empty/null, not a usable required value.
    Empty,
    /// Exact source text no longer fits the declared format; never coerced.
    Format,
}
/// A derived view alongside the exact original record, not a replacement envelope.
#[derive(Debug, Serialize)]
pub struct FieldReport {
    /// Exact source bytes, including unknown fields and refused values.
    pub raw: Vec<u8>,
    /// Successfully mapped fields only.
    pub mapped: Value,
    /// Refused fields and layout proposals. No automatic rename or winner selection.
    pub proposals: Vec<FieldIssue>,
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
            .min(kyubi_adapter_contract::submission::MAX_PAYLOAD_BYTES);
        if config.len() > bytes {
            return Err(MappingError::Budget);
        }
        let digest = kyubi_adapter_contract::submission::payload_digest(config)
            .map_err(|_| MappingError::Budget)?;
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
                pattern: rule
                    .pattern
                    .map(|pattern| {
                        if !pattern.starts_with('^') || !pattern.ends_with('$') {
                            return Err(MappingError::Document);
                        }
                        regex::RegexBuilder::new(&pattern)
                            .size_limit(bytes)
                            .build()
                            .map_err(|_| MappingError::Document)
                    })
                    .transpose()?,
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
    /// Inspect each field independently. A rejected field never rejects the raw
    /// record. Unknown leaves retain their original names in `raw` and are listed
    /// explicitly; missing names are proposals, never guessed renames.
    pub fn inspect(&self, input: &[u8]) -> Result<FieldReport, MappingError> {
        if input.len() > self.bytes {
            return Err(MappingError::Budget);
        }
        let input_value: UniqueValue =
            serde_json::from_slice(input).map_err(|_| MappingError::Document)?;
        if !fits_depth(&input_value.0, usize::from(self.depth)) {
            return Err(MappingError::Budget);
        }
        let mut mapped = Map::new();
        let mut proposals = Vec::new();
        let mut remaining = Counter(self.bytes);
        for rule in &self.rules {
            let cause = match input_value.0.pointer(&rule.from) {
                None => Some(FieldCause::Missing),
                Some(value) if !rule.kind.accepts(value) => Some(FieldCause::Type),
                Some(value) if value.is_null() || value.as_str() == Some("") => {
                    Some(FieldCause::Empty)
                }
                Some(value)
                    if rule
                        .pattern
                        .as_ref()
                        .is_some_and(|p| !value.as_str().is_some_and(|s| p.is_match(s))) =>
                {
                    Some(FieldCause::Format)
                }
                Some(value) => {
                    if !fits_depth(value, usize::from(self.depth).saturating_sub(rule.to.len())) {
                        return Err(MappingError::Budget);
                    }
                    serde_json::to_writer(&mut remaining, value)
                        .map_err(|_| MappingError::Budget)?;
                    insert(&mut mapped, &rule.to, value.clone())?;
                    None
                }
            };
            if let Some(cause) = cause {
                proposals.push(FieldIssue {
                    path: rule.from.clone(),
                    cause,
                });
            }
        }
        fn unknown(
            value: &Value,
            path: &str,
            rules: &[CompiledRule],
            issues: &mut Vec<FieldIssue>,
        ) {
            if rules.iter().any(|rule| rule.from == path) {
                return;
            }
            if let Value::Object(fields) = value
                && !fields.is_empty()
            {
                for (key, value) in fields {
                    let child = format!("{path}/{}", key.replace('~', "~0").replace('/', "~1"));
                    unknown(value, &child, rules, issues);
                }
            } else {
                issues.push(FieldIssue {
                    path: path.into(),
                    cause: FieldCause::Unmapped,
                });
            }
        }
        unknown(&input_value.0, "", &self.rules, &mut proposals);
        let report = FieldReport {
            raw: input.to_vec(),
            mapped: Value::Object(mapped),
            proposals,
        };
        crate::json::encode_bounded(&report.mapped, self.bytes)
            .map_err(|_| MappingError::Budget)?;
        Ok(report)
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
            if rule
                .pattern
                .as_ref()
                .is_some_and(|p| !value.as_str().is_some_and(|s| p.is_match(s)))
            {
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
        crate::json::encode_bounded(&output, self.bytes).map_err(|_| MappingError::Budget)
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
pub(crate) fn pointer(value: &str) -> Result<Vec<String>, MappingError> {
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
