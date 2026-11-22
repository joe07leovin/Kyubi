//! Canonical record bytes (the `canonical` payload choice): sorted keys,
//! compact separators, UTF-8 text unescaped and numbers in the form Python's
//! json module writes them. serde_json does all lexing; this only re-emits values.
use serde::de::{Deserializer, MapAccess, Visitor};
use serde_json::value::RawValue;
use std::fmt;

/// Redacted refusal; never echoes source content.
#[derive(Debug, PartialEq, Eq)]
pub struct Invalid;

/// One JSON object as ordered pairs, refusing a repeated name.
pub fn pairs(raw: &RawValue) -> Result<Vec<(String, &RawValue)>, Invalid> {
    struct Pairs;
    impl<'de> Visitor<'de> for Pairs {
        type Value = Vec<(String, &'de RawValue)>;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("an object with distinct names")
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut fields: Vec<(String, &'de RawValue)> = Vec::new();
            while let Some(key) = map.next_key::<String>()? {
                if fields.iter().any(|(name, _)| *name == key) {
                    return Err(serde::de::Error::custom("duplicate field"));
                }
                fields.push((key, map.next_value()?));
            }
            Ok(fields)
        }
    }
    let mut de = serde_json::Deserializer::from_str(raw.get());
    let fields = (&mut de).deserialize_map(Pairs).map_err(|_| Invalid)?;
    de.end().map_err(|_| Invalid)?;
    Ok(fields)
}

/// Array members as exact slices.
pub fn items(raw: &RawValue) -> Result<Vec<&RawValue>, Invalid> {
    serde_json::from_str(raw.get()).map_err(|_| Invalid)
}

/// Parse a whole document and refuse duplicate names at any depth.
pub fn document(body: &str, deepest: usize) -> Result<&RawValue, Invalid> {
    let root: &RawValue = serde_json::from_str(body).map_err(|_| Invalid)?;
    walk(root, None, 0, deepest)?;
    Ok(root)
}

/// Canonical bytes of one value, sorted, compact, Python-compatible.
pub fn encode(raw: &RawValue, deepest: usize) -> Result<String, Invalid> {
    let mut out = String::with_capacity(raw.get().len());
    walk(raw, Some(&mut out), 0, deepest)?;
    Ok(out)
}

/// Exact integer literal (no fraction/exponent), as Python's int.
pub fn integer(raw: &RawValue) -> Option<i128> {
    let text = raw.get();
    if text.contains(['.', 'e', 'E', '"']) {
        return None;
    }
    text.parse().ok()
}

/// Python's `True` only; `1` is not a boolean there either.
pub fn is_true(raw: &RawValue) -> bool {
    raw.get() == "true"
}

/// Literal JSON null.
pub fn is_null(raw: &RawValue) -> bool {
    raw.get() == "null"
}

/// A JSON string's decoded text.
pub fn text(raw: &RawValue) -> Option<String> {
    raw.get()
        .starts_with('"')
        .then(|| serde_json::from_str(raw.get()).ok())
        .flatten()
}

fn walk(
    raw: &RawValue,
    mut out: Option<&mut String>,
    depth: usize,
    deepest: usize,
) -> Result<(), Invalid> {
    if depth > deepest {
        return Err(Invalid);
    }
    let text = raw.get();
    match text.as_bytes().first() {
        Some(b'{') => {
            let mut fields = pairs(raw)?;
            // Code-point order equals UTF-8 byte order.
            fields.sort_by(|a, b| a.0.cmp(&b.0));
            push(&mut out, "{");
            for (index, (key, value)) in fields.iter().enumerate() {
                if index > 0 {
                    push(&mut out, ",");
                }
                if let Some(out) = out.as_deref_mut() {
                    out.push_str(&serde_json::to_string(key).map_err(|_| Invalid)?);
                    out.push(':');
                }
                walk(value, out.as_deref_mut(), depth + 1, deepest)?;
            }
            push(&mut out, "}");
        }
        Some(b'[') => {
            push(&mut out, "[");
            for (index, value) in items(raw)?.into_iter().enumerate() {
                if index > 0 {
                    push(&mut out, ",");
                }
                walk(value, out.as_deref_mut(), depth + 1, deepest)?;
            }
            push(&mut out, "]");
        }
        Some(b'"') => {
            if let Some(out) = out {
                // Same escapes as Python's json.dumps with ensure_ascii off:
                // quote, backslash, \b\f\n\r\t and lowercase \u00XX controls.
                let value: String = serde_json::from_str(text).map_err(|_| Invalid)?;
                out.push_str(&serde_json::to_string(&value).map_err(|_| Invalid)?);
            }
        }
        Some(b't' | b'f' | b'n') => push(&mut out, text),
        Some(_) => {
            if let Some(out) = out {
                out.push_str(&number(text)?);
            }
        }
        None => return Err(Invalid),
    }
    Ok(())
}

fn push(out: &mut Option<&mut String>, text: &str) {
    if let Some(out) = out.as_deref_mut() {
        out.push_str(text);
    }
}

/// Integers keep their exact digits (any size); `-0` becomes `0`. Other
/// numbers become the shortest round-trip float in Python's repr form;
/// an out-of-range float is refused, as Python's json refuses it.
pub fn number(text: &str) -> Result<String, Invalid> {
    if !text.contains(['.', 'e', 'E']) {
        return Ok(if text == "-0" {
            "0".into()
        } else {
            text.into()
        });
    }
    let value: f64 = text.parse().map_err(|_| Invalid)?;
    float(value).ok_or(Invalid)
}

/// Shortest round-trip digits, fixed notation for decimal exponents -5 < e < 16.
pub fn float(value: f64) -> Option<String> {
    if !value.is_finite() {
        return None;
    }
    if value == 0.0 {
        return Some(
            if value.is_sign_negative() {
                "-0.0"
            } else {
                "0.0"
            }
            .into(),
        );
    }
    let scientific = format!("{value:e}");
    let (mantissa, exponent) = scientific.split_once('e')?;
    let exponent: i32 = exponent.parse().ok()?;
    let (sign, mantissa) = match mantissa.strip_prefix('-') {
        Some(rest) => ("-", rest),
        None => ("", mantissa),
    };
    let digits: String = mantissa.chars().filter(|c| *c != '.').collect();
    let point = exponent + 1;
    let count = i32::try_from(digits.len()).ok()?;
    let body = if !(-4 < point && point <= 16) {
        let (first, rest) = digits.split_at(1);
        let fraction = if rest.is_empty() {
            String::new()
        } else {
            format!(".{rest}")
        };
        let mark = if exponent < 0 { '-' } else { '+' };
        format!("{first}{fraction}e{mark}{:02}", exponent.unsigned_abs())
    } else if point <= 0 {
        format!("0.{}{digits}", "0".repeat(point.unsigned_abs() as usize))
    } else if point < count {
        let (whole, fraction) = digits.split_at(point as usize);
        format!("{whole}.{fraction}")
    } else {
        format!("{digits}{}.0", "0".repeat((point - count) as usize))
    };
    Some(format!("{sign}{body}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn floats_match_python_repr() {
        for (value, expected) in [
            (1.0, "1.0"),
            (12.5, "12.5"),
            (0.0001, "0.0001"),
            (0.00001, "1e-05"),
            (1e15, "1000000000000000.0"),
            (1e16, "1e+16"),
            (1.5e300, "1.5e+300"),
            (-2.5e-7, "-2.5e-07"),
            (0.1, "0.1"),
            (123456.789, "123456.789"),
            (-0.0, "-0.0"),
        ] {
            assert_eq!(float(value).as_deref(), Some(expected), "{value}");
        }
        assert_eq!(float(f64::INFINITY), None);
        assert_eq!(number("-0").as_deref(), Ok("0"));
        assert_eq!(
            number("123456789012345678901234567890").as_deref(),
            Ok("123456789012345678901234567890")
        );
        assert_eq!(number("1E2").as_deref(), Ok("100.0"));
        assert_eq!(number("1e400"), Err(Invalid));
    }
    #[test]
    fn objects_sort_and_duplicates_refuse() {
        let raw: &RawValue =
            serde_json::from_str(r#"{"b":1,"a":{"z":"Café\n","y":[1.50,-0]}}"#).unwrap();
        assert_eq!(
            encode(raw, 128).unwrap(),
            "{\"a\":{\"y\":[1.5,0],\"z\":\"Café\\n\"},\"b\":1}"
        );
        assert_eq!(document(r#"{"a":{"b":1,"b":2}}"#, 128).err(), Some(Invalid));
    }
}
