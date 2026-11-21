//! JSON pointer mapping of posted records. HTTP and source lifecycle remain in one shared crate.
use kyubi_adapter_contract::{adapter_source::*, connection_setup::SetupDraft};
use kyubi_push_source::{Address, Batch, Codec, Documents, Issue, Observation, Policy, config};
use std::collections::BTreeSet;
mod json;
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
) -> Result<kyubi_adapter_contract::adapter::AdapterManifest, String> {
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
fn select<'a>(
    raw: &'a serde_json::value::RawValue,
    pointer: &str,
) -> Option<&'a serde_json::value::RawValue> {
    let segments = if pointer.is_empty() {
        Vec::new()
    } else {
        pointer
            .strip_prefix('/')?
            .split('/')
            .map(|s| s.replace("~1", "/").replace("~0", "~"))
            .collect()
    };
    kyubi_process::json::select(raw, &segments)
}
mod translation;
impl Codec for JsonPush {
    fn prepare(
        s: &SetupDraft,
        p: &Policy,
    ) -> Result<std::sync::Arc<dyn kyubi_push_source::PreparedCodec>, SourceFailure> {
        translation::prepare(s, p)
    }

    /// Supply immutable package metadata.
    fn documents() -> &'static Documents {
        &DOCUMENTS
    }
    /// Validate setup and list the exact selectable points.
    fn points(s: &SetupDraft) -> Result<Vec<WireChannel>, SourceFailure> {
        translation::profile(&DOCUMENTS.policy().map_err(config)?)?;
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
    fn parse(s: &SetupDraft, body: &[u8], address: &Address, p: &Policy) -> Result<Batch, Issue> {
        if !address.parameters.is_empty() {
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
            let one =
                (|| -> Result<Observation, Issue> {
                    if !json::Exact(raw)
                        .within_depth(p.json_depth.get())
                        .map_err(|_| Issue::new(at, "invalid_json_record"))?
                    {
                        return Err(Issue::new(at, "json_depth_budget"));
                    }
                    let name = select(raw, setting(s, "name_pointer"))
                        .and_then(|v| serde_json::from_str::<String>(v.get()).ok())
                        .filter(|n| !n.is_empty())
                        .ok_or_else(|| Issue::new(at, "name_pointer_requires_string"))?;
                    let value = select(raw, setting(s, "value_pointer"))
                        .ok_or_else(|| Issue::new(at, "value_pointer_missing"))?;
                    let time =
                        if setting(s, "time_pointer").is_empty() {
                            None
                        } else {
                            match select(raw, setting(s, "time_pointer")) {
                                None => None,
                                Some(v) if v.get() == "null" => None,
                                Some(v) => Some(v.get().parse::<i64>().ok().ok_or_else(|| {
                                    Issue::new(at, "time_requires_integer_unix_ms")
                                })?),
                            }
                        };
                    let quality = if setting(s, "quality_pointer").is_empty() {
                        None
                    } else {
                        match select(raw, setting(s, "quality_pointer")) {
                            None => None,
                            Some(v) if v.get() == "null" => None,
                            Some(v) => {
                                let q = v
                                    .get()
                                    .parse::<u8>()
                                    .ok()
                                    .filter(|n| kyubi_core::QualityClass::from_code(*n).is_some())
                                    .ok_or_else(|| Issue::new(at, "quality_requires_code_1_2_3"))?;
                                Some(q)
                            }
                        }
                    };
                    // Alphabetical fields retain the previous Value object's exact compact bytes.
                    #[derive(serde::Serialize)]
                    struct Payload<'a> {
                        identity: String,
                        point: &'a str,
                        quality: Option<u8>,
                        record: json::Exact<'a>,
                        source_time_ms: Option<i64>,
                        value: json::Exact<'a>,
                        wire_json: &'a str,
                    }
                    let payload = kyubi_push_source::payload(
                        &Payload {
                            identity: kyubi_push_source::identity(raw.get().as_bytes()),
                            point: &name,
                            quality,
                            record: json::Exact(raw),
                            source_time_ms: time,
                            value: json::Exact(value),
                            wire_json: raw.get(),
                        },
                        p,
                    )
                    .map_err(|e| Issue::new(at, e.cause))?;
                    Ok(Observation {
                        position: at,
                        point: name,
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
    fn pointer_escapes_and_original_record_numbers_survive() {
        let mut s = settings();
        s.values.insert("name_pointer".into(), "/meta/a~1b".into());
        s.values.insert("value_pointer".into(), "/data/x~0y".into());
        JsonPush::points(&s).unwrap();
        let wire=br#"{"meta":{"a/b":"temperature"},"data":{"x~y":123456789012345678901234567890},"time_ms":7,"quality":2,"unmapped":{"text":"original"}}"#;
        let b = JsonPush::parse(&s, wire, &at(""), &policy().unwrap()).unwrap();
        assert!(b.errors.is_empty());
        let exact: &serde_json::value::RawValue =
            serde_json::from_slice(&b.readings[0].payload).unwrap();
        assert_eq!(
            select(exact, "/value").unwrap().get(),
            "123456789012345678901234567890"
        );
        assert_eq!(
            select(exact, "/record/data/x~0y").unwrap().get(),
            "123456789012345678901234567890"
        );
        let v: serde_json::Value = serde_json::from_slice(&b.readings[0].payload).unwrap();
        assert_eq!(v["wire_json"], std::str::from_utf8(wire).unwrap());
        assert_eq!(v["record"]["unmapped"]["text"], "original");
        assert_eq!(b.readings[0].quality, Some(2));
        let expected_record = r#"{"data":{"x~y":123456789012345678901234567890},"meta":{"a/b":"temperature"},"quality":2,"time_ms":7,"unmapped":{"text":"original"}}"#;
        let expected = format!(
            "{{\"identity\":\"{}\",\"point\":\"temperature\",\"quality\":2,\"record\":{},\"source_time_ms\":7,\"value\":123456789012345678901234567890,\"wire_json\":{}}}",
            kyubi_push_source::identity(wire),
            expected_record,
            serde_json::to_string(std::str::from_utf8(wire).unwrap()).unwrap()
        );
        assert_eq!(
            b.readings[0].payload,
            expected.as_bytes(),
            "The existing sealed payload format must stay byte-identical"
        );
    }
    #[test]
    fn invalid_unicode_is_refused_as_json_before_serialization_admission() {
        let result = JsonPush::parse(
            &settings(),
            br#"{"name":"temperature","value":"\ud800"}"#,
            &at(""),
            &policy().unwrap(),
        );
        let issue = match result {
            Err(issue) => issue,
            Ok(batch) => {
                assert!(batch.readings.is_empty());
                batch.errors.into_iter().next().unwrap()
            }
        };
        assert!(issue.cause.starts_with("invalid_json"));
    }
    #[test]
    fn malformed_time_and_quality_do_not_remove_valid_siblings() {
        let wire=br#"[{"name":"temperature","value":1,"time_ms":9},{"name":"temperature","value":2,"time_ms":"later"},{"name":"temperature","value":3,"quality":99}]"#;
        let b = JsonPush::parse(&settings(), wire, &at(""), &policy().unwrap()).unwrap();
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
            &at(""),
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
            &at(""),
            &p,
        )
        .unwrap();
        assert_eq!(b.errors[0].cause, "json_depth_budget");
        assert!(JsonPush::parse(&settings(), b"{}", &at("token=secret"), &p).is_err());
    }
}
