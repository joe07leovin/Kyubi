//! Influx line protocol codec. Listener/admission/handoff are shared with HTTP JSON ingress.
use kyubi_core::{adapter_source::*, connection_setup::SetupDraft};
use kyubi_push_source::{Address, Batch, Codec, Documents, Issue, Observation, Policy, config};
use std::collections::{BTreeMap, BTreeSet};
/// Immutable package descriptors.
pub static DOCUMENTS: Documents = Documents {
    setup: include_str!("../../../connectors/native-telegraf-in/setup.toml"),
    policy: include_str!("../../../connectors/native-telegraf-in/policy.toml"),
    versions: include_str!("../../../connectors/native-telegraf-in/versions.toml"),
    rating: include_str!("../../../connectors/native-telegraf-in/rating.toml"),
};
/// Emit the standard credential-aware installed-source manifest.
pub fn manifest(
    path: String,
    hash: String,
    bytes: u64,
) -> Result<kyubi_core::adapter::AdapterManifest, String> {
    DOCUMENTS.manifest(path, hash, bytes)
}
/// Decode the explicit package policy.
pub fn policy() -> Result<Policy, String> {
    DOCUMENTS.policy()
}
/// Run the package on the standard bounded native source exchange.
pub async fn run(args: &[String]) -> Result<(), String> {
    kyubi_push_source::serve::<LineProtocol>(args).await
}
/// Concrete source backend on the shared bounded listener.
pub type Native = kyubi_push_source::Native<LineProtocol>;
#[derive(serde::Deserialize)]
struct Point {
    measurement: String,
    tags: BTreeMap<String, String>,
    field: String,
}
/// An unambiguous name contains the entire measurement, sorted tag set, and field.
pub fn point_name(
    measurement: &str,
    tags: &BTreeMap<String, String>,
    field: &str,
) -> Result<String, SourceFailure> {
    serde_json::to_string(&(measurement, tags, field)).map_err(config)
}
/// Influx line-protocol decoder.
pub struct LineProtocol;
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
impl Codec for LineProtocol {
    /// Supply immutable package metadata.
    fn documents() -> &'static Documents {
        &DOCUMENTS
    }
    /// Validate setup and list the exact selectable points.
    fn points(s: &SetupDraft) -> Result<Vec<WireChannel>, SourceFailure> {
        let points: Vec<Point> =
            serde_json::from_str(s.values.get("points").ok_or(SourceFailure::Configuration)?)
                .map_err(config)?;
        if points.is_empty() {
            return Err(SourceFailure::Configuration);
        }
        let mut seen = BTreeSet::new();
        points
            .iter()
            .map(|p| {
                if p.measurement.is_empty()
                    || p.field.is_empty()
                    || p.tags.iter().any(|(k, v)| k.is_empty() || v.is_empty())
                {
                    return Err(SourceFailure::Configuration);
                }
                let name = point_name(&p.measurement, &p.tags, &p.field)?;
                if !seen.insert(name.clone()) {
                    return Err(SourceFailure::Configuration);
                }
                DOCUMENTS.channel(&name)
            })
            .collect()
    }
    /// Decode input records without admission or acknowledgement side effects.
    fn parse(_: &SetupDraft, body: &[u8], address: &Address, p: &Policy) -> Result<Batch, Issue> {
        let mut query_fields = BTreeMap::new();
        for (key, value) in &address.parameters {
            if !matches!(
                key.as_ref(),
                "db" | "rp" | "org" | "bucket" | "precision" | "consistency"
            ) || query_fields.insert(key.clone(), value.clone()).is_some()
            {
                return Err(Issue::new(0, "unknown_or_duplicate_query_parameter"));
            }
        }
        let precision = query_fields
            .get("precision")
            .map(String::as_str)
            .unwrap_or("ns");
        let multiplier: i64 = match precision {
            "ns" | "n" => 1,
            "us" | "u" => 1000,
            "ms" => 1_000_000,
            "s" => 1_000_000_000,
            "m" => 60_000_000_000,
            "h" => 3_600_000_000_000,
            _ => return Err(Issue::new(0, "unsupported_precision")),
        };
        let mut batch = Batch::default();
        let mut payload_bytes = 0usize;
        for (index, bytes) in body.split(|b| *b == b'\n').enumerate() {
            let at = index + 1;
            let bytes = bytes.strip_suffix(b"\r").unwrap_or(bytes);
            let line = match std::str::from_utf8(bytes) {
                Ok(s) => s,
                Err(_) => {
                    batch.errors.push(Issue::new(at, "utf8_required"));
                    continue;
                }
            };
            if line.trim().is_empty() || line.trim_start().starts_with('#') {
                continue;
            }
            if batch.readings.len() >= p.samples.get() || batch.errors.len() >= p.samples.get() {
                return Err(Issue::new(at, "request_item_budget"));
            }
            let parsed = match influxdb_line_protocol::parse_lines(line).next() {
                Some(Ok(v)) => v,
                Some(Err(e)) => {
                    batch.errors.push(Issue::new(at, cause(&e)));
                    continue;
                }
                None => {
                    batch.errors.push(Issue::new(at, "line_syntax"));
                    continue;
                }
            };
            let mut names = BTreeSet::new();
            if parsed
                .field_set
                .iter()
                .any(|(key, _)| !names.insert(key.as_str()))
            {
                batch.errors.push(Issue::new(at, "duplicate_field"));
                continue;
            }
            let timestamp = match parsed.timestamp {
                None => None,
                Some(value) => match value.checked_mul(multiplier) {
                    Some(ns) => Some(ns),
                    None => {
                        batch
                            .errors
                            .push(Issue::new(at, "timestamp_precision_overflow"));
                        continue;
                    }
                },
            };
            let tags: BTreeMap<String, String> = parsed
                .series
                .tag_set
                .unwrap_or_default()
                .iter()
                .map(|(k, v)| (k.as_str().to_owned(), v.as_str().to_owned()))
                .collect();
            let measurement = parsed.series.measurement.as_str();
            for (field, value) in parsed.field_set {
                if batch.readings.len() >= p.samples.get() || batch.errors.len() >= p.samples.get()
                {
                    return Err(Issue::new(at, "request_item_budget"));
                }
                use influxdb_line_protocol::FieldValue;
                let (kind, value) = match value {
                    FieldValue::I64(v) => ("i64", serde_json::json!(v)),
                    FieldValue::U64(v) => ("u64", serde_json::json!(v)),
                    FieldValue::F64(v) if v.is_finite() => ("f64", serde_json::json!(v)),
                    FieldValue::Boolean(v) => ("bool", serde_json::json!(v)),
                    FieldValue::String(v) => ("string", serde_json::json!(v.as_str())),
                    _ => {
                        batch.errors.push(Issue::new(at, "non_finite_float"));
                        continue;
                    }
                };
                let point = point_name(measurement, &tags, field.as_str())
                    .map_err(|_| Issue::new(at, "invalid_point"))?;
                let id = kyubi_push_source::identity(
                    serde_json::to_string(&(&point, line, precision))
                        .map_err(|_| Issue::new(at, "identity_encoding"))?
                        .as_bytes(),
                );
                let payload=kyubi_push_source::payload(&serde_json::json!({"identity":id,"point":point,"measurement":measurement,"tags":tags,"field":field.as_str(),"value_type":kind,"value":value,"timestamp_ns":timestamp.map(|t|t.to_string()),"precision":precision,"wire_line":line,"request":query_fields}),p).map_err(|e|Issue::new(at,e.cause));
                let payload = match payload {
                    Ok(v) => v,
                    Err(e) => {
                        batch.errors.push(e);
                        continue;
                    }
                };
                payload_bytes = payload_bytes.saturating_add(payload.len());
                if payload_bytes > p.pending_bytes.get() {
                    return Err(Issue::new(at, "batch_payload_budget"));
                }
                batch.readings.push(Observation {
                    position: at,
                    point,
                    payload,
                    source_time_ms: timestamp.map(|t| t.div_euclid(1_000_000)),
                    quality: None,
                    status: None,
                });
            }
            if batch.readings.len() > p.samples.get() || batch.errors.len() > p.samples.get() {
                return Err(Issue::new(at, "request_item_budget"));
            }
        }
        Ok(batch)
    }
}
#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    /// A test address with these `name=value&...` parameters.
    fn at(parameters: &str) -> Address {
        Address {
            path: String::new(),
            parameters: parameters
                .split('&')
                .filter(|pair| !pair.is_empty())
                .map(|pair| {
                    let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
                    (name.to_owned(), value.to_owned())
                })
                .collect(),
        }
    }
    fn settings() -> SetupDraft {
        DOCUMENTS.declaration().unwrap().initial_draft().unwrap()
    }
    #[test]
    fn escaping_types_full_timestamp_and_tags_survive() {
        let raw=br#"machine\ room,site=west\,wing temp\ field=12.5,ok=true,signed=-9i,unsigned=18446744073709551615u,text="a\"b\\c" -1"#;
        let batch =
            LineProtocol::parse(&settings(), raw, &at("precision=ns"), &policy().unwrap()).unwrap();
        assert!(batch.errors.is_empty());
        assert_eq!(batch.readings.len(), 5);
        for row in &batch.readings {
            let v: serde_json::Value = serde_json::from_slice(&row.payload).unwrap();
            assert_eq!(v["measurement"], "machine room");
            assert_eq!(v["tags"]["site"], "west,wing");
            assert_eq!(v["timestamp_ns"], "-1");
            assert_eq!(row.source_time_ms, Some(-1));
            assert_eq!(v["wire_line"], std::str::from_utf8(raw).unwrap());
        }
        let values: Vec<serde_json::Value> = batch
            .readings
            .iter()
            .map(|r| serde_json::from_slice(&r.payload).unwrap())
            .collect();
        assert!(values.iter().any(|v| v["value"].as_u64() == Some(u64::MAX)));
        assert!(values.iter().any(|v| v["value"] == "a\"b\\c"));
    }
    #[test]
    fn invalid_utf8_and_invalid_lines_do_not_remove_valid_siblings() {
        let mut body = b"cpu x=1i 1000000\n".to_vec();
        body.extend([0xff, b'\n']);
        body.extend(b"broken input\ncpu x=2i 2000000\n");
        let b = LineProtocol::parse(&settings(), &body, &at(""), &policy().unwrap()).unwrap();
        assert_eq!(b.readings.len(), 2);
        assert_eq!(b.errors.len(), 2);
        assert_eq!(b.errors[0].position, 2);
        assert_eq!(b.errors[0].cause, "utf8_required");
    }
    #[test]
    fn precision_is_exact_and_overflow_is_explicit() {
        let b = LineProtocol::parse(
            &settings(),
            b"cpu x=1i 1700000000000",
            &at("db=fixture&rp=autogen&consistency=any&precision=ms"),
            &policy().unwrap(),
        )
        .unwrap();
        assert_eq!(b.readings[0].source_time_ms, Some(1700000000000));
        let b = LineProtocol::parse(
            &settings(),
            b"cpu x=1i 9223372036854775807",
            &at("precision=s"),
            &policy().unwrap(),
        )
        .unwrap();
        assert!(b.readings.is_empty());
        assert_eq!(b.errors[0].cause, "timestamp_precision_overflow");
        assert!(
            LineProtocol::parse(
                &settings(),
                b"cpu x=1i",
                &at("precision=s&precision=ms"),
                &policy().unwrap()
            )
            .is_err()
        );
    }
    #[test]
    fn ambiguous_fields_and_one_overlarge_line_are_refused_without_skipping_good_lines() {
        let b = LineProtocol::parse(
            &settings(),
            b"cpu x=1i,x=2i\ncpu x=3i",
            &at(""),
            &policy().unwrap(),
        )
        .unwrap();
        assert_eq!(b.readings.len(), 1);
        assert_eq!(b.errors[0].cause, "duplicate_field");
        let mut p = policy().unwrap();
        p.sample_bytes = 600.try_into().unwrap();
        let body = format!("cpu x=\"{}\"\ncpu x=1i", "a".repeat(p.sample_bytes.get()));
        let b = LineProtocol::parse(&settings(), body.as_bytes(), &at(""), &p).unwrap();
        assert_eq!(b.readings.len(), 1);
        assert_eq!(b.errors[0].cause, "sample_byte_budget");
    }
}
