//! JSON pointer mapping of posted records. HTTP and source lifecycle remain in one shared crate.
use kyubi_core::{adapter_source::*, connection_setup::SetupDraft};
use kyubi_push_source::{Batch, Codec, Documents, Issue, Observation, Policy, config};
use std::collections::BTreeSet;
/// Immutable package descriptors.
pub static DOCUMENTS: Documents = Documents {
    setup: include_str!("../../../connectors/native-http-in/setup.toml"),
    policy: include_str!("../../../connectors/native-http-in/policy.toml"),
    versions: include_str!("../../../connectors/native-http-in/versions.toml"),
    rating: include_str!("../../../connectors/native-http-in/rating.toml"),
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
    kyubi_push_source::serve::<JsonPush>(args).await
}
/// Concrete source backend on the shared bounded listener.
pub type Native = kyubi_push_source::Native<JsonPush>;
/// JSON pointer record decoder.
pub struct JsonPush;
fn setting<'a>(s: &'a SetupDraft, key: &str) -> &'a str {
    s.values.get(key).map(String::as_str).unwrap_or("")
}
fn valid_pointer(s: &str) -> bool {
    if s.is_empty() {
        return true;
    }
    if !s.starts_with('/') {
        return false;
    }
    let mut bytes = s.bytes();
    while let Some(b) = bytes.next() {
        if b == b'~' && !matches!(bytes.next(), Some(b'0' | b'1')) {
            return false;
        }
    }
    true
}
fn depth(value: &serde_json::Value) -> usize {
    match value {
        serde_json::Value::Array(v) => 1 + v.iter().map(depth).max().unwrap_or(0),
        serde_json::Value::Object(v) => 1 + v.values().map(depth).max().unwrap_or(0),
        _ => 0,
    }
}
impl Codec for JsonPush {
    /// Supply immutable package metadata.
    fn documents() -> &'static Documents {
        &DOCUMENTS
    }
    /// Validate setup and list the exact selectable points.
    fn points(s: &SetupDraft) -> Result<Vec<WireChannel>, SourceFailure> {
        for key in [
            "name_pointer",
            "value_pointer",
            "time_pointer",
            "quality_pointer",
        ] {
            if !valid_pointer(setting(s, key)) {
                return Err(SourceFailure::Configuration);
            }
        }
        let points: Vec<String> =
            serde_json::from_str(s.values.get("points").ok_or(SourceFailure::Configuration)?)
                .map_err(config)?;
        let mut seen = BTreeSet::new();
        if points.is_empty() {
            return Err(SourceFailure::Configuration);
        }
        points
            .iter()
            .map(|name| {
                if !seen.insert(name) {
                    return Err(SourceFailure::Configuration);
                }
                DOCUMENTS.channel(name)
            })
            .collect()
    }
    /// Decode input records without admission or acknowledgement side effects.
    fn parse(s: &SetupDraft, body: &[u8], query: &str, p: &Policy) -> Result<Batch, Issue> {
        if !query.is_empty() {
            return Err(Issue::new(0, "query_not_supported"));
        }
        let raw: Box<serde_json::value::RawValue> =
            serde_json::from_slice(body).map_err(|_| Issue::new(0, "invalid_json_document"))?;
        let records: Vec<Box<serde_json::value::RawValue>> = if raw.get().starts_with('[') {
            serde_json::from_str(raw.get()).map_err(|_| Issue::new(0, "invalid_json_array"))?
        } else {
            vec![raw]
        };
        if records.len() > p.samples.get() {
            return Err(Issue::new(0, "request_item_budget"));
        }
        let mut batch = Batch::default();
        let mut payload_bytes = 0usize;
        for (index, raw) in records.iter().enumerate() {
            let at = index + 1;
            let record: serde_json::Value = serde_json::from_str(raw.get())
                .map_err(|_| Issue::new(at, "invalid_json_record"))?;
            let one = (|| -> Result<Observation, Issue> {
                if depth(&record) > p.json_depth.get() {
                    return Err(Issue::new(at, "json_depth_budget"));
                }
                let name = record
                    .pointer(setting(s, "name_pointer"))
                    .and_then(serde_json::Value::as_str)
                    .filter(|n| !n.is_empty())
                    .ok_or_else(|| Issue::new(at, "name_pointer_requires_string"))?;
                let value = record
                    .pointer(setting(s, "value_pointer"))
                    .ok_or_else(|| Issue::new(at, "value_pointer_missing"))?;
                let time = if setting(s, "time_pointer").is_empty() {
                    None
                } else {
                    match record.pointer(setting(s, "time_pointer")) {
                        None | Some(serde_json::Value::Null) => None,
                        Some(v) => Some(
                            v.as_i64()
                                .ok_or_else(|| Issue::new(at, "time_requires_integer_unix_ms"))?,
                        ),
                    }
                };
                let quality = if setting(s, "quality_pointer").is_empty() {
                    None
                } else {
                    match record.pointer(setting(s, "quality_pointer")) {
                        None | Some(serde_json::Value::Null) => None,
                        Some(v) => {
                            let q = v
                                .as_u64()
                                .and_then(|n| u8::try_from(n).ok())
                                .filter(|n| kyubi_core::QualityClass::from_code(*n).is_some())
                                .ok_or_else(|| Issue::new(at, "quality_requires_code_1_2_3"))?;
                            Some(q)
                        }
                    }
                };
                let payload=kyubi_push_source::payload(&serde_json::json!({"identity":kyubi_push_source::identity(raw.get().as_bytes()),"point":name,"value":value,"source_time_ms":time,"quality":quality,"record":record,"wire_json":raw.get()}),p).map_err(|e|Issue::new(at,e.cause))?;
                Ok(Observation {
                    position: at,
                    point: name.into(),
                    payload,
                    source_time_ms: time,
                    quality,
                    status: None,
                })
            })();
            match one {
                Ok(row) => {
                    payload_bytes = payload_bytes.saturating_add(row.payload.len());
                    if payload_bytes > p.pending_bytes.get() {
                        return Err(Issue::new(at, "batch_payload_budget"));
                    }
                    batch.readings.push(row);
                }
                Err(e) => batch.errors.push(e),
            }
        }
        Ok(batch)
    }
}
#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    fn settings() -> SetupDraft {
        DOCUMENTS.declaration().unwrap().initial_draft().unwrap()
    }
    #[test]
    fn pointer_escapes_and_original_record_numbers_survive() {
        let mut s = settings();
        s.values.insert("name_pointer".into(), "/meta/a~1b".into());
        s.values.insert("value_pointer".into(), "/data/x~0y".into());
        JsonPush::points(&s).unwrap();
        let wire=br#"{"meta":{"a/b":"temperature"},"data":{"x~y":123456789012345678901234567890},"time_ms":7,"quality":2,"unmapped":{"text":"original"}}"#;
        let b = JsonPush::parse(&s, wire, "", &policy().unwrap()).unwrap();
        assert!(b.errors.is_empty());
        let v: serde_json::Value = serde_json::from_slice(&b.readings[0].payload).unwrap();
        assert_eq!(v["value"].to_string(), "123456789012345678901234567890");
        assert_eq!(v["wire_json"], std::str::from_utf8(wire).unwrap());
        assert_eq!(v["record"]["unmapped"]["text"], "original");
        assert_eq!(b.readings[0].quality, Some(2));
    }
    #[test]
    fn malformed_time_and_quality_do_not_remove_valid_siblings() {
        let wire=br#"[{"name":"temperature","value":1,"time_ms":9},{"name":"temperature","value":2,"time_ms":"later"},{"name":"temperature","value":3,"quality":99}]"#;
        let b = JsonPush::parse(&settings(), wire, "", &policy().unwrap()).unwrap();
        assert_eq!(b.readings.len(), 1);
        assert_eq!(b.errors.len(), 2);
        assert_eq!(b.errors[0].cause, "time_requires_integer_unix_ms");
        assert_eq!(b.errors[1].cause, "quality_requires_code_1_2_3");
    }
    #[test]
    fn absent_native_time_and_quality_stay_absent() {
        let b = JsonPush::parse(
            &settings(),
            br#"{"name":"temperature","value":null}"#,
            "",
            &policy().unwrap(),
        )
        .unwrap();
        assert_eq!(b.readings[0].source_time_ms, None);
        assert_eq!(b.readings[0].quality, None);
        let v: serde_json::Value = serde_json::from_slice(&b.readings[0].payload).unwrap();
        assert!(v["value"].is_null());
    }
    #[test]
    fn invalid_pointers_nesting_and_unknown_queries_are_explicit() {
        let mut s = settings();
        s.values
            .insert("value_pointer".into(), "/bad~2escape".into());
        assert!(JsonPush::points(&s).is_err());
        let mut p = policy().unwrap();
        p.json_depth = 1.try_into().unwrap();
        let b = JsonPush::parse(
            &settings(),
            br#"{"name":"temperature","value":{"x":1}}"#,
            "",
            &p,
        )
        .unwrap();
        assert_eq!(b.errors[0].cause, "json_depth_budget");
        assert!(JsonPush::parse(&settings(), b"{}", "token=secret", &p).is_err());
    }
}
