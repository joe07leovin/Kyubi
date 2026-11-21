//! Influx line protocol codec. Listener/admission/handoff are shared with HTTP JSON ingress.
use kyubi_adapter_contract::{adapter_source::*, connection_setup::SetupDraft};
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
) -> Result<kyubi_adapter_contract::adapter::AdapterManifest, String> {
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
/// Line-protocol writes on the shared translation port.
pub mod language;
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
    kyubi_clr::influx_line::point_key(measurement, tags, field).map_err(config)
}
/// Influx line-protocol decoder.
pub struct LineProtocol;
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
    fn parse(s: &SetupDraft, body: &[u8], address: &Address, p: &Policy) -> Result<Batch, Issue> {
        // The settings select the decoder module by name; a connection saved before the
        // field existed has its declared default.
        if s.values
            .get("decoder")
            .is_some_and(|d| d != kyubi_clr::influx_line::NAME)
        {
            return Err(Issue::new(0, "unknown_decoder"));
        }
        let language =
            language::LineLanguage::load(p.clone()).map_err(|_| Issue::new(0, "configuration"))?;
        let query = language.query(address)?;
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
            let parsed = kyubi_clr::influx_line::parse(line);
            if matches!(parsed, Ok(None)) {
                continue;
            }
            if batch.readings.len() >= p.samples.get() || batch.errors.len() >= p.samples.get() {
                return Err(Issue::new(at, "request_item_budget"));
            }
            let parsed = match parsed {
                Ok(Some(v)) => v,
                Ok(None) => continue,
                Err(cause) => {
                    batch.errors.push(Issue::new(at, cause));
                    continue;
                }
            };
            if parsed.duplicated() {
                batch.errors.push(Issue::new(at, "duplicate_field"));
                continue;
            }
            let timestamp = match parsed.timestamp {
                None => None,
                Some(value) => match value.checked_mul(query.multiplier) {
                    Some(ns) => Some(ns),
                    None => {
                        batch
                            .errors
                            .push(Issue::new(at, "timestamp_precision_overflow"));
                        continue;
                    }
                },
            };
            for (field, value) in &parsed.fields {
                if batch.readings.len() >= p.samples.get() || batch.errors.len() >= p.samples.get()
                {
                    return Err(Issue::new(at, "request_item_budget"));
                }
                let value = match value {
                    Ok(v) => v,
                    Err(cause) => {
                        batch.errors.push(Issue::new(at, cause));
                        continue;
                    }
                };
                // The field's sealed value comes from the shared translation port.
                let model = match language.model(line, &parsed, field, value, timestamp, &query) {
                    Ok(m) => m,
                    Err(cause @ ("invalid_point" | "identity_encoding")) => {
                        return Err(Issue::new(at, cause));
                    }
                    Err(cause) => {
                        batch.errors.push(Issue::new(at, cause));
                        continue;
                    }
                };
                let payload = model.value.get().as_bytes().to_vec();
                payload_bytes = payload_bytes.saturating_add(payload.len());
                if payload_bytes > p.pending_bytes.get() {
                    return Err(Issue::new(at, "batch_payload_budget"));
                }
                batch.readings.push(Observation {
                    position: at,
                    point: model.key,
                    payload,
                    source_time_ms: model.time_ms,
                    quality: model.quality,
                    status: model.status,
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
