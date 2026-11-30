//! The typed reading inside a sealed sample document (encoding `json`, written by
//! `kyubi_clr::seal::sample_document`): a source that reads a self-describing wire (Sparkplug B,
//! MQTT JSON) seals the record's key, value, time, quality and unit in one document. Every read
//! side (outputs, trends) takes the value, its type, unit, quality and source time from here, so
//! none of them sees the document as opaque text.
use kyubi_core::ScalarValue;
use serde::Deserialize;

/// The status word a source writes when it read a value before the source described it (no
/// birth seen yet): the value is kept, its quality at most uncertain.
pub const BEFORE_DESCRIPTION: &str = "no_birth_seen";

// The shipped `context/formats/sample-sources.toml`, read by the build (build.rs).
include!(concat!(env!("OUT_DIR"), "/sample_sources.rs"));

/// A sample document's value, typed.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    /// A number or boolean, exactly (integers in full, finite floats).
    Scalar(ScalarValue),
    /// A JSON string value, without its quotes.
    Text(String),
    /// Any other JSON value, as its exact text.
    Json(String),
}

impl Value {
    /// The value's type in plain words: `i64`, `u64`, `f64`, `bool`, `text` or `json`.
    pub fn type_name(&self) -> &'static str {
        match self {
            Self::Scalar(ScalarValue::Signed(_)) => "i64",
            Self::Scalar(ScalarValue::Unsigned(_)) => "u64",
            Self::Scalar(ScalarValue::Float32(_) | ScalarValue::Float64(_)) => "f64",
            Self::Scalar(ScalarValue::Boolean(_)) => "bool",
            Self::Text(_) => "text",
            Self::Json(_) => "json",
        }
    }
}

/// One typed reading from a sample document.
#[derive(Debug, Clone, PartialEq)]
pub struct Reading {
    /// The record's key in its language (the raw address until the point is named).
    pub key: String,
    /// The document's JSON `value`: bool or number as `Scalar`, string as `Text`, anything else as `Json`.
    pub value: Value,
    /// Source time, when the wire carried one.
    pub time_ms: Option<i64>,
    /// Quality class code, when the wire carried one.
    pub quality: Option<u8>,
    /// Engineering unit, when the source described one.
    pub unit: Option<String>,
    /// The source's own status words.
    pub status: Vec<String>,
}

impl Reading {
    /// The source read this value before it described the point (no birth seen yet).
    pub fn before_description(&self) -> bool {
        self.status.iter().any(|s| s == BEFORE_DESCRIPTION)
    }
}

#[derive(Deserialize)]
struct Document<'a> {
    key: String,
    #[serde(borrow)]
    value: &'a serde_json::value::RawValue,
    #[serde(default)]
    time_ms: Option<i64>,
    #[serde(default)]
    quality: Option<u8>,
    #[serde(default)]
    unit: Option<String>,
    #[serde(default)]
    status: Vec<String>,
    #[allow(dead_code, reason = "part of the sealed shape; where it came from")]
    topic: String,
}

/// The typed reading of a sealed sample document; `None` when the payload is not one (any other
/// JSON stays what it is).
pub fn read(payload: &[u8]) -> Option<Reading> {
    let document: Document<'_> = serde_json::from_slice(payload).ok()?;
    let raw = document.value.get();
    let value = match serde_json::from_str::<serde_json::Value>(raw).ok()? {
        serde_json::Value::Bool(b) => Value::Scalar(ScalarValue::Boolean(b)),
        serde_json::Value::Number(n) => {
            if let Some(v) = n.as_i64() {
                Value::Scalar(ScalarValue::Signed(v))
            } else if let Some(v) = n.as_u64() {
                Value::Scalar(ScalarValue::Unsigned(v))
            } else {
                Value::Scalar(ScalarValue::Float64(n.as_f64().filter(|f| f.is_finite())?))
            }
        }
        serde_json::Value::String(s) => Value::Text(s),
        _ => Value::Json(raw.to_owned()),
    };
    Some(Reading {
        key: document.key,
        value,
        time_ms: document.time_ms,
        quality: document.quality,
        unit: document.unit,
        status: document.status,
    })
}

/// The sources that seal sample documents (`context/formats/sample-sources.toml`): the one rule
/// every read side (outputs, the log view, trends) uses to tell a sample from a JSON value.
/// Only a JSON payload of a source named here is read as a sample; any other JSON stays a JSON
/// value, whatever its shape.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Sources {
    adapters: std::collections::BTreeSet<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SourcesDocument {
    adapters: Vec<String>,
}

impl Sources {
    /// The sources a `sample-sources.toml` document names.
    ///
    /// # Errors
    /// The document does not read.
    pub fn from_document(document: &str) -> Result<Self, toml::de::Error> {
        let d: SourcesDocument = toml::from_str(document)?;
        Ok(Self {
            adapters: d.adapters.into_iter().collect(),
        })
    }

    /// The shipped document's sources (`context/formats/sample-sources.toml`, the one data
    /// file). A composition root reads it once and passes the set in (the log view's names and
    /// inspector, the connection preview, every output's reader through
    /// `kyubi_clr::output::ReadContext::new`): every read side holds the same set, none has a
    /// default of its own, and no preview parses it again.
    pub fn shipped() -> Self {
        // Read by the build: a broken shipped document fails the build, never reads as none.
        Self {
            adapters: SHIPPED_SAMPLE_SOURCES
                .iter()
                .map(|a| (*a).to_owned())
                .collect(),
        }
    }

    /// The sample a reading's payload holds, when its source seals samples.
    pub fn read(&self, channel: &kyubi_core::SourceChannel, payload: &[u8]) -> Option<Reading> {
        (channel.encoding == kyubi_core::PayloadEncoding::Json
            && self.adapters.contains(&channel.adapter))
        .then(|| read(payload))
        .flatten()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn only_a_named_sources_json_is_read_as_a_sample() {
        let sources = Sources::from_document(r#"adapters = ["sampler"]"#).unwrap();
        let doc = br#"{"key":"k","value":1,"topic":"t"}"#;
        let channel = |adapter: &str, encoding| kyubi_core::SourceChannel {
            device: kyubi_core::DeviceId::new("d").unwrap(),
            adapter: adapter.into(),
            address: kyubi_core::ChannelAddress::new("a").unwrap(),
            encoding,
        };
        let json = kyubi_core::PayloadEncoding::Json;
        assert!(sources.read(&channel("sampler", json), doc).is_some());
        assert!(sources.read(&channel("other", json), doc).is_none());
        let text = kyubi_core::PayloadEncoding::Utf8;
        assert!(sources.read(&channel("sampler", text), doc).is_none());
        assert!(Sources::from_document("adapters = 1").is_err());
        // The shipped set is the shipped document as this module reads it, and not empty.
        let document = include_str!("../../../context/formats/sample-sources.toml");
        assert_eq!(
            Sources::shipped(),
            Sources::from_document(document).unwrap()
        );
        assert_ne!(Sources::shipped(), Sources::default());
    }

    #[test]
    fn a_sample_document_reads_as_a_typed_value_with_its_stamps() {
        let r = read(
            br#"{"key":"EXAMPLE/Line1/Temp","value":21.5,"time_ms":1700000000000,"quality":0,"unit":"degC","topic":"spBv1.0/EXAMPLE/DDATA/Edge1/Dev1"}"#,
        )
        .unwrap();
        assert_eq!(r.key, "EXAMPLE/Line1/Temp");
        assert_eq!(r.value, Value::Scalar(ScalarValue::Float64(21.5)));
        assert_eq!(r.value.type_name(), "f64");
        assert_eq!(
            (r.time_ms, r.quality, r.unit.as_deref()),
            (Some(1_700_000_000_000), Some(0), Some("degC"))
        );
        assert!(!r.before_description());
    }

    #[test]
    fn integers_booleans_text_and_json_keep_their_types_exactly() {
        let one = |v: &str| {
            read(format!(r#"{{"key":"k","value":{v},"topic":"t"}}"#).as_bytes())
                .unwrap()
                .value
        };
        assert_eq!(one("-3"), Value::Scalar(ScalarValue::Signed(-3)));
        assert_eq!(
            one("18446744073709551615"),
            Value::Scalar(ScalarValue::Unsigned(u64::MAX))
        );
        assert_eq!(one("true"), Value::Scalar(ScalarValue::Boolean(true)));
        assert_eq!(one(r#""open""#), Value::Text("open".into()));
        assert_eq!(one(r#"{"a":1}"#), Value::Json(r#"{"a":1}"#.into()));
    }

    #[test]
    fn a_value_before_the_birth_says_so_and_other_json_is_not_a_reading() {
        let r = read(br#"{"key":"k","value":1,"status":["no_birth_seen"],"topic":"t"}"#).unwrap();
        assert!(r.before_description());
        assert!(read(br#"{"temperature":21}"#).is_none());
        assert!(read(b"21").is_none());
        assert!(read(b"\xff").is_none());
    }
}
