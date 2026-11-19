//! Exact JSON slice selection shared by protocol adapters.
use serde_json::value::RawValue;
use std::collections::BTreeMap;

/// Select already-decoded RFC 6901 segments, retaining the original number bytes.
pub fn select<'a>(mut value: &'a RawValue, path: &[String]) -> Option<&'a RawValue> {
    for segment in path {
        value = match value.get().as_bytes().first() {
            Some(b'{') => {
                let fields: BTreeMap<String, &RawValue> = serde_json::from_str(value.get()).ok()?;
                *fields.get(segment)?
            }
            Some(b'[') => {
                let index: usize = segment.parse().ok()?;
                if index.to_string() != *segment {
                    return None;
                }
                let values: Vec<&RawValue> = serde_json::from_str(value.get()).ok()?;
                *values.get(index)?
            }
            _ => return None,
        };
    }
    Some(value)
}

/// Scan structural nesting before typed decoding; grammar still needs validation by serde.
pub fn within_depth(bytes: &[u8], maximum: usize) -> bool {
    let (mut depth, mut string, mut escaped) = (0_usize, false, false);
    for &byte in bytes {
        if string {
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                string = false;
            }
        } else {
            match byte {
                b'"' => string = true,
                b'{' | b'[' => {
                    depth += 1;
                    if depth > maximum {
                        return false;
                    }
                }
                b'}' | b']' => {
                    let Some(previous) = depth.checked_sub(1) else {
                        return false;
                    };
                    depth = previous;
                }
                _ => {}
            }
        }
    }
    depth == 0 && !string
}
