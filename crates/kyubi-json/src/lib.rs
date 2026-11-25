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

use std::io::{self, Write};

/// Serialize a protocol document under its captured encoded-output byte limit.
/// Shares the existing business wire serializer with the source host; allocator
/// capacity and serializer overhead are not represented as payload bytes.
pub fn encode_bounded<T: serde::Serialize>(
    value: &T,
    limit: usize,
) -> Result<Vec<u8>, serde_json::Error> {
    let mut output = encoded(value, limit, false)?;
    Ok(std::mem::take(&mut *output))
}

fn encoded<T: serde::Serialize>(
    value: &T,
    limit: usize,
    newline: bool,
) -> Result<zeroize::Zeroizing<Vec<u8>>, serde_json::Error> {
    struct BoundedOutput {
        bytes: zeroize::Zeroizing<Vec<u8>>,
        limit: usize,
    }
    impl Write for BoundedOutput {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            if bytes.len() > self.limit.saturating_sub(self.bytes.len()) {
                return Err(io::Error::other("protocol byte budget"));
            }
            let needed = self.bytes.len() + bytes.len();
            if needed > self.bytes.capacity() {
                // Clear the old allocation on growth rather than freeing a secret-bearing realloc.
                let capacity = needed
                    .max(self.bytes.capacity().saturating_mul(2))
                    .min(self.limit);
                let mut grown = zeroize::Zeroizing::new(Vec::with_capacity(capacity));
                grown.extend_from_slice(&self.bytes);
                self.bytes = grown;
            }
            self.bytes.extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let mut writer = BoundedOutput {
        bytes: zeroize::Zeroizing::new(Vec::new()),
        limit: limit.saturating_sub(usize::from(newline)),
    };
    serde_json::to_writer(&mut writer, value)?;
    if newline {
        writer.limit = limit;
        writer.write_all(b"\n").map_err(serde_json::Error::io)?;
    }
    Ok(writer.bytes)
}

/// Private-frame counterpart including LF: clears partial, successful, and cancelled buffers.
pub fn encode_private<T: serde::Serialize>(
    value: &T,
    limit: usize,
) -> Result<zeroize::Zeroizing<Vec<u8>>, serde_json::Error> {
    encoded(value, limit, true)
}
