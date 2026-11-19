//! InfluxDB line protocol: one line into measurement, sorted tags, typed fields and time.
//! The grammar (escaping, typed field suffixes) is not something a profile file can state,
//! so it is this one codec; what a source does with a refused line stays with the source.
use std::collections::{BTreeMap, BTreeSet};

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
    /// Fields in line order, each its value or the fixed cause it was refused for.
    pub fields: Vec<(String, Result<Value, &'static str>)>,
    /// Timestamp as written, in the request's precision.
    pub timestamp: Option<i64>,
}

/// The unambiguous point key: measurement, sorted tag set and field.
/// # Errors
/// The parts cannot be serialized.
pub fn point_key(
    measurement: &str,
    tags: &BTreeMap<String, String>,
    field: &str,
) -> Result<String, serde_json::Error> {
    serde_json::to_string(&(measurement, tags, field))
}

fn cause(error: &influxdb_line_protocol::Error) -> &'static str {
    use influxdb_line_protocol::Error::*;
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
    let parsed = match influxdb_line_protocol::parse_lines(line).next() {
        Some(Ok(v)) => v,
        Some(Err(e)) => return Err(cause(&e)),
        None => return Err("line_syntax"),
    };
    let mut names = BTreeSet::new();
    if parsed
        .field_set
        .iter()
        .any(|(key, _)| !names.insert(key.as_str()))
    {
        return Err("duplicate_field");
    }
    let tags = parsed
        .series
        .tag_set
        .unwrap_or_default()
        .iter()
        .map(|(k, v)| (k.as_str().to_owned(), v.as_str().to_owned()))
        .collect();
    let fields = parsed
        .field_set
        .into_iter()
        .map(|(name, value)| {
            use influxdb_line_protocol::FieldValue;
            let value = match value {
                FieldValue::I64(v) => Ok(("i64", serde_json::json!(v))),
                FieldValue::U64(v) => Ok(("u64", serde_json::json!(v))),
                FieldValue::F64(v) if v.is_finite() => Ok(("f64", serde_json::json!(v))),
                FieldValue::Boolean(v) => Ok(("bool", serde_json::json!(v))),
                FieldValue::String(v) => Ok(("string", serde_json::json!(v.as_str()))),
                FieldValue::F64(_) => Err("non_finite_float"),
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

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn escaping_types_and_refusals() {
        let line = parse(r#"m\ x,b=2,a=1\,z f=1.5,i=-2i,u=3u,t=true,s="q\"" 7"#)
            .unwrap()
            .unwrap();
        assert_eq!(line.measurement, "m x");
        assert_eq!(
            line.tags.keys().collect::<Vec<_>>(),
            [&"a".to_owned(), &"b".to_owned()]
        );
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
        for (text, why) in [
            ("m x=1i,x=2i", "duplicate_field"),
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
