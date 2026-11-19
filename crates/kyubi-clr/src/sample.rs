//! One exact value shape for device samples, so every binary language decodes into, and
//! encodes from, the same value model without rounding or guessing.
//!
//! A sample is its payload encoding plus either a typed JSON value (`value`) or, where JSON
//! cannot hold it exactly (non-finite floats, bytes, a payload of the wrong width, text that
//! is not UTF-8), the exact payload bytes in hex (`hex`). Turning it back gives the same bytes.
use crate::Error;
use kyubi_core::PayloadEncoding;
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Shape<'a> {
    encoding: &'a str,
    #[serde(borrow, default, skip_serializing_if = "Option::is_none")]
    value: Option<&'a RawValue>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    hex: Option<String>,
}

fn typed(encoding: PayloadEncoding, payload: &[u8]) -> Option<String> {
    use PayloadEncoding as E;
    use kyubi_core::ScalarValue as S;
    match encoding {
        E::Utf8 => serde_json::to_string(std::str::from_utf8(payload).ok()?).ok(),
        E::Json => {
            let text = std::str::from_utf8(payload).ok()?;
            let raw: &RawValue = serde_json::from_str(text).ok()?;
            (raw.get() == text).then(|| text.to_owned())
        }
        E::Bytes => None,
        _ => match encoding.decode_scalar(payload)? {
            S::Float32(v) if v.is_finite() => serde_json::to_string(&v).ok(),
            S::Float64(v) if v.is_finite() => serde_json::to_string(&v).ok(),
            S::Float32(_) | S::Float64(_) => None,
            S::Signed(v) => Some(v.to_string()),
            S::Unsigned(v) => Some(v.to_string()),
            S::Boolean(v) => Some(v.to_string()),
        },
    }
}

/// The exact sample value for one payload in its encoding.
/// # Errors
/// Only if JSON rendering itself fails.
pub fn value(encoding: PayloadEncoding, payload: &[u8]) -> Result<Box<RawValue>, Error> {
    let text = typed(encoding, payload);
    let value = text.as_deref().map(serde_json::from_str).transpose()?;
    let shape = Shape {
        encoding: encoding.name(),
        hex: value.is_none().then(|| hex(payload)),
        value,
    };
    Ok(RawValue::from_string(serde_json::to_string(&shape)?)?)
}

/// The payload encoding and exact bytes a sample value stands for.
/// # Errors
/// Unknown encoding, both or neither of value/hex, malformed hex or a value its encoding
/// cannot hold.
pub fn payload(value: &RawValue) -> Result<(PayloadEncoding, Vec<u8>), Error> {
    use PayloadEncoding as E;
    let shape: Shape<'_> = serde_json::from_str(value.get())?;
    let encoding = E::from_name(shape.encoding).ok_or(Error::Wire("unknown sample encoding"))?;
    let bytes = match (shape.value, shape.hex) {
        (None, Some(text)) => unhex(&text)?,
        (Some(raw), None) => {
            let text = raw.get();
            let bad = || Error::Wire("sample value does not fit its encoding");
            match encoding {
                E::Utf8 => serde_json::from_str::<String>(text)?.into_bytes(),
                E::Json => text.as_bytes().to_vec(),
                E::Bytes => return Err(bad()),
                E::Bool => vec![u8::from(serde_json::from_str::<bool>(text)?)],
                // The standard parser rounds correctly; serde_json's default one may not.
                E::F32Be => text
                    .parse::<f32>()
                    .map_err(|_| bad())?
                    .to_be_bytes()
                    .to_vec(),
                E::F64Be => text
                    .parse::<f64>()
                    .map_err(|_| bad())?
                    .to_be_bytes()
                    .to_vec(),
                E::I8 => serde_json::from_str::<i8>(text)?.to_be_bytes().to_vec(),
                E::U8 => serde_json::from_str::<u8>(text)?.to_be_bytes().to_vec(),
                E::I16Be => serde_json::from_str::<i16>(text)?.to_be_bytes().to_vec(),
                E::U16Be => serde_json::from_str::<u16>(text)?.to_be_bytes().to_vec(),
                E::I32Be => serde_json::from_str::<i32>(text)?.to_be_bytes().to_vec(),
                E::U32Be => serde_json::from_str::<u32>(text)?.to_be_bytes().to_vec(),
                E::I64Be => serde_json::from_str::<i64>(text)?.to_be_bytes().to_vec(),
                E::U64Be => serde_json::from_str::<u64>(text)?.to_be_bytes().to_vec(),
            }
        }
        _ => return Err(Error::Wire("sample needs exactly one of value or hex")),
    };
    // One spelling per sample: what `value` would render for these bytes.
    if self::value(encoding, &bytes)?.get() != value.get() {
        return Err(Error::Wire("sample is not in its exact form"));
    }
    Ok((encoding, bytes))
}

fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    bytes
        .iter()
        .flat_map(|b| [DIGITS[usize::from(b >> 4)], DIGITS[usize::from(b & 15)]])
        .map(char::from)
        .collect()
}

/// Exact bytes of lower-case hex text.
/// # Errors
/// Odd length or a character that is not lower-case hex.
pub fn unhex(text: &str) -> Result<Vec<u8>, Error> {
    if !text.len().is_multiple_of(2) {
        return Err(Error::Wire("odd hex length"));
    }
    text.as_bytes()
        .chunks(2)
        .map(|pair| {
            let digit = |c: u8| match c {
                b'0'..=b'9' => Ok(c - b'0'),
                b'a'..=b'f' => Ok(c - b'a' + 10),
                _ => Err(Error::Wire("sample hex is not lower-case hex")),
            };
            Ok(digit(pair[0])? << 4 | digit(pair[1])?)
        })
        .collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use PayloadEncoding as E;

    #[test]
    fn every_payload_comes_back_byte_for_byte() {
        let cases: Vec<(E, Vec<u8>, &str)> = vec![
            (E::Bool, vec![1], r#"{"encoding":"bool","value":true}"#),
            (E::Bool, vec![2], r#"{"encoding":"bool","hex":"02"}"#),
            (
                E::U16Be,
                vec![0x12, 0x34],
                r#"{"encoding":"u16be","value":4660}"#,
            ),
            (
                E::I64Be,
                i64::MIN.to_be_bytes().to_vec(),
                r#"{"encoding":"i64be","value":-9223372036854775808}"#,
            ),
            (
                E::U64Be,
                u64::MAX.to_be_bytes().to_vec(),
                r#"{"encoding":"u64be","value":18446744073709551615}"#,
            ),
            (
                E::F32Be,
                0.1f32.to_be_bytes().to_vec(),
                r#"{"encoding":"f32be","value":0.1}"#,
            ),
            (
                E::F32Be,
                (-0.0f32).to_be_bytes().to_vec(),
                r#"{"encoding":"f32be","value":-0.0}"#,
            ),
            (
                E::F32Be,
                0x7fc0_0001u32.to_be_bytes().to_vec(),
                r#"{"encoding":"f32be","hex":"7fc00001"}"#,
            ),
            (
                E::F64Be,
                f64::from_bits(1).to_be_bytes().to_vec(),
                r#"{"encoding":"f64be","value":5e-324}"#,
            ),
            (
                E::F64Be,
                vec![1, 2, 3],
                r#"{"encoding":"f64be","hex":"010203"}"#,
            ),
            (
                E::Utf8,
                "a\"é".as_bytes().to_vec(),
                r#"{"encoding":"utf8","value":"a\"é"}"#,
            ),
            (E::Utf8, vec![0xff], r#"{"encoding":"utf8","hex":"ff"}"#),
            (E::Bytes, vec![], r#"{"encoding":"bytes","hex":""}"#),
            (
                E::Json,
                br#"{"a":[1,2.50]}"#.to_vec(),
                r#"{"encoding":"json","value":{"a":[1,2.50]}}"#,
            ),
            (
                E::Json,
                b"{ }".to_vec(),
                r#"{"encoding":"json","value":{ }}"#,
            ),
        ];
        for (encoding, bytes, shape) in cases {
            let v = value(encoding, &bytes).unwrap();
            assert_eq!(v.get(), shape);
            assert_eq!(payload(&v).unwrap(), (encoding, bytes));
        }
    }

    #[test]
    fn every_float_bit_pattern_survives() {
        for bits in [
            0u64,
            1,
            0x8000_0000_0000_0000,
            0x7ff0_0000_0000_0000,
            0x3fb9_9999_9999_999a,
            u64::MAX,
        ] {
            let bytes = bits.to_be_bytes();
            let v = value(E::F64Be, &bytes).unwrap();
            assert_eq!(payload(&v).unwrap().1, bytes);
        }
        for bits in [1u32, 0x3dcc_cccd, 0x7f7f_ffff, 0x0080_0000, 0xff80_0000] {
            let bytes = bits.to_be_bytes();
            let v = value(E::F32Be, &bytes).unwrap();
            assert_eq!(payload(&v).unwrap().1, bytes);
        }
    }

    #[test]
    fn hostile_or_inexact_samples_are_refused() {
        for text in [
            r#"{"encoding":"u8","value":256}"#,
            r#"{"encoding":"u8","value":1.0}"#,
            r#"{"encoding":"i8","value":"1; DROP TABLE x"}"#,
            r#"{"encoding":"bool","value":true,"hex":"01"}"#,
            r#"{"encoding":"bool"}"#,
            r#"{"encoding":"bytes","value":"abc"}"#,
            r#"{"encoding":"bytes","hex":"ABC"}"#,
            r#"{"encoding":"bytes","hex":"zz"}"#,
            r#"{"encoding":"u16be","hex":"0001"}"#,
            r#"{"encoding":"f32be","value":1e40}"#,
            r#"{"encoding":"made-up","value":1}"#,
            r#"{"encoding":"u8","value":1,"extra":0}"#,
            r#"[1]"#,
        ] {
            let raw = RawValue::from_string(text.into()).unwrap();
            assert!(payload(&raw).is_err(), "{text}");
        }
    }
}
