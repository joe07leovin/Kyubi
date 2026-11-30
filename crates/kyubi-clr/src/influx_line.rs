//! Line protocol: a wire language whose grammar no layout file can state (escaping, typed
//! field suffixes), so it is one decoder module behind the shared translation port, selected
//! by its name in a source's settings. [`parse`] reads one line into measurement, sorted
//! tags, typed fields and time, for sources that keep a line's own envelope; [`LineProtocol`]
//! is the language itself. A point's key is the unambiguous triple measurement, sorted tag
//! set and field. [`write`] is its write side: one CLR typed row as one line.
use crate::{
    Error, Limits,
    profile::{Capability, Language, Model, Wire},
};
use kyubi_core::Hash32;
use serde_json::value::RawValue;
use std::collections::{BTreeMap, BTreeSet};

/// The module's name, as a source's settings select it.
pub const NAME: &str = "influx-line";

/// One field value, typed as the line wrote it.
#[derive(Clone, Debug, PartialEq)]
pub struct Value {
    /// `i64`, `u64`, `f64`, `bool` or `string`.
    pub kind: &'static str,
    /// The exact value.
    pub value: serde_json::Value,
}

/// One parsed line.
#[derive(Clone, Debug)]
pub struct Line {
    /// Unescaped measurement.
    pub measurement: String,
    /// Unescaped tags, sorted by key.
    pub tags: BTreeMap<String, String>,
    /// Fields in line order, each its value or the fixed cause it is refused for; a field
    /// name seen before in the line is `duplicate_field`.
    pub fields: Vec<(String, Result<Value, &'static str>)>,
    /// Timestamp as written, in the writer's precision.
    pub timestamp: Option<i64>,
}

impl Line {
    /// Whether a field name repeats, which makes the whole line ambiguous.
    pub fn duplicated(&self) -> bool {
        self.fields
            .iter()
            .any(|(_, v)| v.as_ref().err() == Some(&"duplicate_field"))
    }
}

fn cause(error: &line_grammar::Error) -> &'static str {
    use line_grammar::Error::*;
    match error {
        DuplicateTag { .. } => "duplicate_tag",
        MeasurementValueInvalid => "invalid_measurement",
        FieldSetMissing => "fields_missing",
        IntegerValueInvalid { .. } => "invalid_signed_integer",
        UIntegerValueInvalid { .. } => "invalid_unsigned_integer",
        FloatValueInvalid { .. } => "invalid_float",
        TimestampValueInvalid { .. } => "invalid_timestamp",
        EndsWithBackslash => "identifier_ends_with_backslash",
        CannotParseEntireLine { .. } => "trailing_content",
        TagSetMalformed => "malformed_tags",
        _ => "line_syntax",
    }
}

/// Parse one line (a trailing carriage return is ignored). A blank or comment line is
/// `None`.
/// # Errors
/// A fixed cause naming what is wrong with the line, never its text.
pub fn parse(line: &str) -> Result<Option<Line>, &'static str> {
    let line = line.strip_suffix('\r').unwrap_or(line);
    if line.trim().is_empty() || line.trim_start().starts_with('#') {
        return Ok(None);
    }
    let parsed = match line_grammar::parse_lines(line).next() {
        Some(Ok(v)) => v,
        Some(Err(e)) => return Err(cause(&e)),
        None => return Err("line_syntax"),
    };
    let tags = parsed
        .series
        .tag_set
        .unwrap_or_default()
        .iter()
        .map(|(k, v)| (k.as_str().to_owned(), v.as_str().to_owned()))
        .collect();
    let mut seen = BTreeSet::new();
    let fields = parsed
        .field_set
        .into_iter()
        .map(|(name, value)| {
            use line_grammar::FieldValue;
            let value = if !seen.insert(name.as_str().to_owned()) {
                Err("duplicate_field")
            } else {
                match value {
                    FieldValue::I64(v) => Ok(("i64", serde_json::json!(v))),
                    FieldValue::U64(v) => Ok(("u64", serde_json::json!(v))),
                    FieldValue::F64(v) if v.is_finite() => Ok(("f64", serde_json::json!(v))),
                    FieldValue::Boolean(v) => Ok(("bool", serde_json::json!(v))),
                    FieldValue::String(v) => Ok(("string", serde_json::json!(v.as_str()))),
                    FieldValue::F64(_) => Err("non_finite_float"),
                }
            };
            (
                name.as_str().to_owned(),
                value.map(|(kind, value)| Value { kind, value }),
            )
        })
        .collect();
    Ok(Some(Line {
        measurement: parsed.series.measurement.as_str().to_owned(),
        tags,
        fields,
        timestamp: parsed.timestamp,
    }))
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    #[allow(dead_code, reason = "names this module; checked by the loader")]
    decoder: String,
    path: Vec<String>,
}

/// Line-protocol decoder module.
#[derive(Debug)]
pub struct LineProtocol {
    path: String,
    limits: Limits,
    digest: Hash32,
}

impl LineProtocol {
    /// Load the module file: the topic the lines travel on.
    /// # Errors
    /// Malformed file or an invalid topic segment.
    pub fn load(bytes: &[u8], limits: Limits) -> Result<Self, Error> {
        let config: Config = serde_json::from_slice(bytes)?;
        if config.path.is_empty()
            || config.path.len() > limits.depth
            || config.path.iter().any(|s| {
                s.is_empty() || s.len() > limits.text_bytes || s.contains(['/', '+', '#', '{'])
            })
        {
            return Err(Error::Document("invalid wire path segment"));
        }
        Ok(Self {
            path: config.path.join("/"),
            limits,
            digest: crate::digest(bytes),
        })
    }
}

/// The unambiguous point key: measurement, sorted tag set and field.
/// # Errors
/// The parts cannot be serialized.
pub fn point_key(
    measurement: &str,
    tags: &BTreeMap<String, String>,
    field: &str,
) -> Result<String, Error> {
    Ok(serde_json::to_string(&(measurement, tags, field))?)
}

fn escape(text: &str, special: &[char]) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if special.contains(&c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

impl Language for LineProtocol {
    fn digest(&self) -> Hash32 {
        self.digest
    }
    fn capability(&self) -> Capability {
        Capability::Both
    }
    fn fidelity(&self) -> &'static str {
        "semantic round trip of measurement, tags, field, value and millisecond time; times finer than a millisecond are cut, unsigned integers re-encode as signed integers, one line per value"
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
        if wire.bytes.len() > self.limits.message_bytes {
            return Err(Error::Budget("message bytes"));
        }
        if !wire.path.is_empty() && wire.path != self.path {
            return Err(Error::Wire("path does not match profile"));
        }
        let text = std::str::from_utf8(&wire.bytes).map_err(|_| Error::Wire("UTF-8 required"))?;
        let mut out = Vec::new();
        for line in text.split('\n') {
            let Some(parsed) = parse(line).map_err(|_| Error::Wire("line syntax"))? else {
                continue;
            };
            let time_ms = parsed.timestamp.map(|ns| ns.div_euclid(1_000_000));
            for (field, value) in &parsed.fields {
                let value = value.as_ref().map_err(|cause| {
                    Error::Wire(if *cause == "duplicate_field" {
                        "duplicate field"
                    } else {
                        "non-finite float"
                    })
                })?;
                let key = point_key(&parsed.measurement, &parsed.tags, field)?;
                if key.len() > self.limits.text_bytes {
                    return Err(Error::Budget("key bytes"));
                }
                out.push(Model {
                    key,
                    value: RawValue::from_string(serde_json::to_string(&value.value)?)?,
                    time_ms,
                    quality: None,
                    unit: None,
                    status: None,
                });
                if out.len() > self.limits.channels {
                    return Err(Error::Budget("records per message"));
                }
            }
        }
        if out.is_empty() {
            return Err(Error::Wire("no line"));
        }
        Ok(out)
    }
    fn encode_all(&self, models: &[Model]) -> Result<Wire, Error> {
        if models.is_empty() || models.len() > self.limits.channels {
            return Err(Error::Budget("records per message"));
        }
        let mut lines = Vec::with_capacity(models.len());
        for model in models {
            let (measurement, tags, field): (String, BTreeMap<String, String>, String) =
                serde_json::from_str(&model.key).map_err(|_| Error::Wire("key is not a point"))?;
            let text = model.value.get();
            let value = match serde_json::from_str::<serde_json::Value>(text)? {
                serde_json::Value::String(s) => format!("\"{}\"", escape(&s, &['"', '\\'])),
                serde_json::Value::Bool(b) => b.to_string(),
                serde_json::Value::Number(n) if n.is_f64() => text.to_owned(),
                serde_json::Value::Number(_) => format!("{text}i"),
                _ => return Err(Error::Wire("line protocol holds scalars only")),
            };
            let mut line = escape(&measurement, &[',', ' ']);
            for (k, v) in &tags {
                line.push(',');
                line.push_str(&escape(k, &[',', '=', ' ']));
                line.push('=');
                line.push_str(&escape(v, &[',', '=', ' ']));
            }
            line.push(' ');
            line.push_str(&escape(&field, &[',', '=', ' ']));
            line.push('=');
            line.push_str(&value);
            if let Some(ms) = model.time_ms {
                line.push(' ');
                line.push_str(
                    &ms.checked_mul(1_000_000)
                        .ok_or(Error::Wire("time overflow"))?
                        .to_string(),
                );
            }
            lines.push(line);
        }
        let bytes = lines.join("\n").into_bytes();
        if bytes.len() > self.limits.message_bytes {
            return Err(Error::Budget("encoded bytes"));
        }
        Ok(Wire {
            path: self.path.clone(),
            bytes,
        })
    }
}

/// The audit entries a line carries as tags: they identify the sealed record, so a replayed
/// record is the same point (written again with the same values) and two records are never one.
pub const AUDIT_TAGS: [&str; 2] = ["kyubi-log-genesis", "kyubi-position"];

/// One CLR typed row ([`crate::output::TypedRow`], the only form a row target sends) as one
/// line of line protocol, newline-terminated: the row's table is the measurement; its tag cells
/// are tags and its other cells fields, each as its declared type is written on this wire
/// (integers `i`, unsigned `u`, floats, booleans, quoted text); its one time cell is the
/// line's timestamp in milliseconds. The audit set travels on every line: the record's log
/// genesis and position as tags, the rest as text fields. A null cell is not written (line
/// protocol has no null), nor is an empty tag (an empty tag is no tag to the target).
///
/// # Errors
/// What this wire cannot carry is refused, never rewritten: a line break or a trailing
/// backslash in a name or tag, bytes, a non-finite float, a row with no time, or a cell named
/// like an audit entry.
pub fn write(row: &crate::output::TypedRow) -> Result<String, crate::output::Refused> {
    use crate::output::{Cell, Refused, Role};
    let name = |text: &str, special: &[char]| -> Result<String, Refused> {
        if text.contains(['\n', '\r']) || text.ends_with('\\') {
            return Err(Refused::Wire(
                "a line break or a trailing backslash in a name or tag",
            ));
        }
        Ok(escape(text, special))
    };
    const KEY: &[char] = &[',', '=', ' '];
    let audit = row.audit().headers();
    let mut line = name(row.table(), &[',', ' '])?;
    let mut fields = Vec::new();
    let mut time = None;
    for cell in row.cells() {
        if audit.iter().any(|(entry, _)| *entry == cell.name()) {
            return Err(Refused::Wire("a cell named like an audit entry"));
        }
        let value = cell.cell();
        if matches!(value, Cell::Null(_)) {
            if cell.role() == Role::Time {
                return Err(Refused::Wire("a row without its time"));
            }
            continue;
        }
        match cell.role() {
            Role::Time => {
                let Cell::TimeMs(ms) = value else {
                    return Err(Refused::Wire("a time that is not milliseconds"));
                };
                time = Some(*ms);
            }
            Role::Tag => {
                let text = value.text().unwrap_or_default();
                if !text.is_empty() {
                    line.push(',');
                    line.push_str(&name(cell.name(), KEY)?);
                    line.push('=');
                    line.push_str(&name(&text, KEY)?);
                }
            }
            _ => fields.push((name(cell.name(), KEY)?, field(value)?)),
        }
    }
    for (entry, value) in &audit {
        if AUDIT_TAGS.contains(entry) {
            line.push(',');
            line.push_str(&name(entry, KEY)?);
            line.push('=');
            line.push_str(&name(value, KEY)?);
        } else {
            fields.push(((*entry).to_owned(), field(&Cell::Text(value.clone()))?));
        }
    }
    let time = time.ok_or(Refused::Wire("a row without its time"))?;
    line.push(' ');
    line.push_str(
        &fields
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join(","),
    );
    line.push(' ');
    line.push_str(&time.to_string());
    line.push('\n');
    Ok(line)
}

/// One field value as line protocol writes its type.
fn field(value: &crate::output::Cell) -> Result<String, crate::output::Refused> {
    use crate::output::{Cell, Refused};
    let float = |x: f64| {
        if x.is_finite() {
            Ok(format!("{x:?}"))
        } else {
            Err(Refused::Wire("a non-finite number"))
        }
    };
    Ok(match value {
        Cell::Bool(b) => b.to_string(),
        Cell::I8(x) => format!("{x}i"),
        Cell::I16(x) => format!("{x}i"),
        Cell::I32(x) => format!("{x}i"),
        Cell::I64(x) | Cell::TimeMs(x) => format!("{x}i"),
        Cell::U8(x) => format!("{x}u"),
        Cell::U16(x) => format!("{x}u"),
        Cell::U32(x) => format!("{x}u"),
        Cell::U64(x) => format!("{x}u"),
        Cell::F32(x) => float(f64::from(*x))?,
        Cell::F64(x) => float(*x)?,
        Cell::Text(s) => format!("\"{}\"", escape(s, &['"', '\\'])),
        Cell::Bytes(_) => return Err(Refused::Wire("bytes")),
        Cell::Null(_) => return Err(Refused::Wire("no value")),
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod parse_tests {
    use super::*;

    #[test]
    fn escaping_types_and_refusals() {
        let line = parse(r#"m\ x,b=2,a=1\,z f=1.5,i=-2i,u=3u,t=true,s="q\"" 7"#)
            .unwrap()
            .unwrap();
        assert_eq!(line.measurement, "m x");
        assert_eq!(line.tags["a"], "1,z");
        let kinds: Vec<_> = line
            .fields
            .iter()
            .map(|(_, v)| v.as_ref().unwrap().kind)
            .collect();
        assert_eq!(kinds, ["f64", "i64", "u64", "bool", "string"]);
        assert_eq!(line.timestamp, Some(7));
        assert!(parse("# c").unwrap().is_none());
        assert!(parse("  \r").unwrap().is_none());
        let twice = parse("m x=1i,y=2i,x=3i").unwrap().unwrap();
        assert!(twice.duplicated());
        assert_eq!(twice.fields[2].1, Err("duplicate_field"));
        for (text, why) in [
            ("m", "line_syntax"),
            ("m x=", "fields_missing"),
            ("m x=99999999999999999999i", "invalid_signed_integer"),
            ("m x=1i junk", "trailing_content"),
            ("end\\", "identifier_ends_with_backslash"),
        ] {
            assert_eq!(parse(text).unwrap_err(), why, "{text}");
        }
        assert_eq!(
            point_key("m", &BTreeMap::new(), "x").unwrap(),
            r#"["m",{},"x"]"#
        );
    }
}
