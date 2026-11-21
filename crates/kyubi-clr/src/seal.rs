//! The one place a wire value becomes the sealed payload. A language types the wire value
//! (`Typed`); `seal` forms the payload and its encoding. Adapters hand the CLR bytes and a
//! language name and never build a payload themselves (architecture test, clr-typed lane).
use kyubi_core::{Payload, PayloadEncoding};

/// A wire value typed by its language, before it is sealed. Each variant seals as exactly one
/// payload encoding, so the same value seals the same way whatever adapter read it.
#[derive(Debug, Clone, PartialEq)]
pub enum Typed {
    /// Boolean, one byte.
    Bool(bool),
    /// Signed 8-bit integer.
    I8(i8),
    /// Unsigned 8-bit integer.
    U8(u8),
    /// Signed 16-bit integer, big-endian.
    I16(i16),
    /// Unsigned 16-bit integer, big-endian.
    U16(u16),
    /// Signed 32-bit integer, big-endian.
    I32(i32),
    /// Unsigned 32-bit integer, big-endian.
    U32(u32),
    /// Signed 64-bit integer, big-endian.
    I64(i64),
    /// Unsigned 64-bit integer, big-endian.
    U64(u64),
    /// Single-precision float, big-endian (non-finite values kept exactly).
    F32(f32),
    /// Double-precision float, big-endian (non-finite values kept exactly).
    F64(f64),
    /// UTF-8 text.
    Utf8(String),
    /// JSON text, exactly as given.
    Json(String),
    /// Opaque bytes.
    Bytes(Vec<u8>),
}

const ENCODED_FALSE: u8 = 0x00;
const ENCODED_TRUE: u8 = 0x01;

/// The sealed form of a typed value: its payload encoding and payload bytes.
pub fn seal(value: &Typed) -> (PayloadEncoding, Payload) {
    use PayloadEncoding as E;
    let (encoding, bytes) = match value {
        Typed::Bool(v) => (E::Bool, vec![if *v { ENCODED_TRUE } else { ENCODED_FALSE }]),
        Typed::I8(v) => (E::I8, v.to_be_bytes().to_vec()),
        Typed::U8(v) => (E::U8, v.to_be_bytes().to_vec()),
        Typed::I16(v) => (E::I16Be, v.to_be_bytes().to_vec()),
        Typed::U16(v) => (E::U16Be, v.to_be_bytes().to_vec()),
        Typed::I32(v) => (E::I32Be, v.to_be_bytes().to_vec()),
        Typed::U32(v) => (E::U32Be, v.to_be_bytes().to_vec()),
        Typed::I64(v) => (E::I64Be, v.to_be_bytes().to_vec()),
        Typed::U64(v) => (E::U64Be, v.to_be_bytes().to_vec()),
        Typed::F32(v) => (E::F32Be, v.to_be_bytes().to_vec()),
        Typed::F64(v) => (E::F64Be, v.to_be_bytes().to_vec()),
        Typed::Utf8(v) => (E::Utf8, v.as_bytes().to_vec()),
        Typed::Json(v) => (E::Json, v.as_bytes().to_vec()),
        Typed::Bytes(v) => (E::Bytes, v.clone()),
    };
    (encoding, Payload::from(bytes))
}

/// The encoding a typed value seals as, without forming the payload (for channel declarations).
pub fn encoding_of(value: &Typed) -> PayloadEncoding {
    seal(value).0
}

/// The sealed payload of a model value (the exact sample shape of [`crate::sample`]).
///
/// # Errors
/// The value is not a sample shape the CLR reads.
pub fn model_payload(
    value: &serde_json::value::RawValue,
) -> Result<(PayloadEncoding, Payload), crate::Error> {
    let (encoding, bytes) = crate::sample::payload(value)?;
    Ok((encoding, Payload::from(bytes)))
}

/// The model's JSON spelling of a typed value (the `value` of a model record): integers in
/// decimal, finite floats as JSON numbers, text as a JSON string, bytes as a JSON string of
/// lowercase hex, JSON as given. `None` for a value JSON cannot hold exactly (a non-finite
/// float): the caller refuses it, never rounds it.
pub fn json_value(value: &Typed) -> Option<String> {
    Some(match value {
        Typed::Bool(v) => v.to_string(),
        Typed::I8(v) => v.to_string(),
        Typed::U8(v) => v.to_string(),
        Typed::I16(v) => v.to_string(),
        Typed::U16(v) => v.to_string(),
        Typed::I32(v) => v.to_string(),
        Typed::U32(v) => v.to_string(),
        Typed::I64(v) => v.to_string(),
        Typed::U64(v) => v.to_string(),
        Typed::F32(v) if v.is_finite() => serde_json::to_string(v).ok()?,
        Typed::F64(v) if v.is_finite() => serde_json::to_string(v).ok()?,
        Typed::F32(_) | Typed::F64(_) => return None,
        Typed::Utf8(v) => serde_json::to_string(v).ok()?,
        Typed::Json(v) => v.clone(),
        Typed::Bytes(v) => serde_json::to_string(&hex(v)).ok()?,
    })
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A model record sealed as one JSON sample document (encoding `json`): the record's key,
/// value, source time, quality and unit, the source's status words and where it came from.
/// Field order and omissions are the sealed form; never reorder them.
#[derive(Debug, serde::Serialize)]
pub struct SampleDocument<'a> {
    /// The record's key in its language.
    pub key: &'a str,
    /// The model value (see [`json_value`]).
    pub value: &'a serde_json::value::RawValue,
    /// Source time, when the wire carries one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub time_ms: Option<i64>,
    /// Quality class code, when the wire carries one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quality: Option<u8>,
    /// Engineering unit, when the wire carries one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unit: Option<&'a str>,
    /// The source's own status words.
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    pub status: Vec<&'static str>,
    /// Where the record came from on the wire (a topic or path).
    pub topic: &'a str,
}

/// The sealed payload of a sample document, within `limit` bytes.
///
/// # Errors
/// The document is over `limit`, or cannot be encoded.
pub fn sample_document(document: &SampleDocument<'_>, limit: usize) -> Result<Vec<u8>, String> {
    kyubi_process::encode_bounded(document, limit).map_err(|e| e.to_string())
}

/// The reading a source sends its host: the channel, the sealed payload and its stamps. The
/// only place a source's reading is formed.
pub fn wire_sample(
    channel: kyubi_adapter_contract::adapter_source::WireChannel,
    payload: Vec<u8>,
    source_time_ms: Option<i64>,
    quality: Option<u8>,
    status: Option<u32>,
) -> kyubi_adapter_contract::adapter_source::WireSample {
    kyubi_adapter_contract::adapter_source::WireSample {
        channel,
        payload,
        source_time_ms,
        quality,
        status,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use kyubi_core::ScalarValue as S;

    #[test]
    fn every_scalar_seals_and_reads_back_exactly() {
        let cases = [
            (Typed::Bool(true), S::Boolean(true)),
            (Typed::Bool(false), S::Boolean(false)),
            (Typed::I8(-3), S::Signed(-3)),
            (Typed::U8(250), S::Unsigned(250)),
            (Typed::I16(-300), S::Signed(-300)),
            (Typed::U16(65_000), S::Unsigned(65_000)),
            (Typed::I32(-70_000), S::Signed(-70_000)),
            (Typed::U32(4_000_000_000), S::Unsigned(4_000_000_000)),
            (Typed::I64(i64::MIN), S::Signed(i64::MIN)),
            (Typed::U64(u64::MAX), S::Unsigned(u64::MAX)),
            (Typed::F32(1.5), S::Float32(1.5)),
            (Typed::F64(-2.25), S::Float64(-2.25)),
        ];
        for (typed, scalar) in cases {
            let (encoding, payload) = seal(&typed);
            assert_eq!(
                encoding.decode_scalar(payload.as_bytes()),
                Some(scalar),
                "{typed:?}"
            );
        }
    }

    #[test]
    fn non_finite_floats_text_json_and_bytes_are_kept_exactly() {
        let (e, p) = seal(&Typed::F64(f64::NAN));
        assert_eq!(
            (e, p.as_bytes()),
            (PayloadEncoding::F64Be, &f64::NAN.to_be_bytes()[..])
        );
        let (e, p) = seal(&Typed::Utf8("tank ä".into()));
        assert_eq!(
            (e, p.as_bytes()),
            (PayloadEncoding::Utf8, "tank ä".as_bytes())
        );
        let (e, p) = seal(&Typed::Json("{\"a\": 1}".into()));
        assert_eq!(
            (e, p.as_bytes()),
            (PayloadEncoding::Json, "{\"a\": 1}".as_bytes())
        );
        assert_eq!(json_value(&Typed::F32(f32::INFINITY)), None);
        assert_eq!(
            json_value(&Typed::Bytes(vec![0, 171])).as_deref(),
            Some("\"00ab\"")
        );
        assert_eq!(
            json_value(&Typed::Utf8("a\"b".into())).as_deref(),
            Some("\"a\\\"b\"")
        );
        let (e, p) = seal(&Typed::Bytes(vec![0, 255]));
        assert_eq!((e, p.as_bytes()), (PayloadEncoding::Bytes, &[0, 255][..]));
    }
}
