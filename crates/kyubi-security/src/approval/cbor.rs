//! A bounded CBOR reader (RFC 8949) for the part WebAuthn registration needs: unsigned and
//! negative integers, byte and text strings, arrays, maps and the simple values false, true and
//! null. Definite lengths only: no tags, floats, indefinite items or reserved values. Every
//! length is checked against the bytes left and the caller's limits before anything is kept,
//! and a map naming the same key twice is refused (two readers could take different values).

/// How much one reading may take; from the caller's settings.
#[derive(Debug, Clone, Copy)]
pub struct CborLimits {
    /// Largest input, bytes.
    pub max_bytes: usize,
    /// Deepest nesting of arrays and maps.
    pub max_depth: usize,
    /// Most items (every value, map keys included) in one input.
    pub max_items: usize,
}

/// One value of the subset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    /// An unsigned or negative integer.
    Int(i128),
    /// A byte string.
    Bytes(Vec<u8>),
    /// A text string.
    Text(String),
    /// An array.
    Array(Vec<Value>),
    /// A map, in the order written.
    Map(Vec<(Value, Value)>),
    /// `false` or `true`.
    Bool(bool),
    /// `null`.
    Null,
}

impl Value {
    /// The value under `key` in a map.
    pub fn get(&self, key: &Value) -> Option<&Value> {
        match self {
            Value::Map(pairs) => pairs.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }
    /// The value under an integer key.
    pub fn int_key(&self, key: i128) -> Option<&Value> {
        self.get(&Value::Int(key))
    }
    /// The value under a text key.
    pub fn text_key(&self, key: &str) -> Option<&Value> {
        self.get(&Value::Text(key.to_owned()))
    }
    /// The integer, when this is one.
    pub fn as_int(&self) -> Option<i128> {
        match self {
            Value::Int(n) => Some(*n),
            _ => None,
        }
    }
    /// The bytes, when this is a byte string.
    pub fn as_bytes(&self) -> Option<&[u8]> {
        match self {
            Value::Bytes(b) => Some(b),
            _ => None,
        }
    }
    /// The text, when this is a text string.
    pub fn as_text(&self) -> Option<&str> {
        match self {
            Value::Text(t) => Some(t),
            _ => None,
        }
    }
}

/// Why an input was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CborError {
    /// Longer than the limit.
    #[error("the input is larger than allowed")]
    Oversized,
    /// Nested deeper than the limit.
    #[error("the input is nested deeper than allowed")]
    TooDeep,
    /// More items than the limit.
    #[error("the input holds more items than allowed")]
    TooMany,
    /// It ends inside a value.
    #[error("the input ends inside a value")]
    Truncated,
    /// A kind of value outside the subset.
    #[error("the input holds {0}, which is not read")]
    Unsupported(&'static str),
    /// Bytes after the value.
    #[error("the input has bytes after its value")]
    Trailing,
    /// The same key twice in one map.
    #[error("a map names the same key twice")]
    DuplicateKey,
    /// A text string that is not UTF-8.
    #[error("a text string is not UTF-8")]
    InvalidText,
}

/// Read exactly one value filling `bytes`.
///
/// # Errors
/// The input is oversized, truncated, outside the subset, nested or counted beyond the limits,
/// or followed by more bytes.
pub fn decode(bytes: &[u8], limits: CborLimits) -> Result<Value, CborError> {
    let (value, used) = decode_prefix(bytes, limits)?;
    if used != bytes.len() {
        return Err(CborError::Trailing);
    }
    Ok(value)
}

/// Read one value at the start of `bytes`; returns it and the bytes it took.
///
/// # Errors
/// As [`decode`], except that bytes after the value are left to the caller.
pub fn decode_prefix(bytes: &[u8], limits: CborLimits) -> Result<(Value, usize), CborError> {
    if bytes.len() > limits.max_bytes {
        return Err(CborError::Oversized);
    }
    let mut reader = Reader {
        bytes,
        at: 0,
        items: 0,
        limits,
    };
    let value = reader.value(0)?;
    Ok((value, reader.at))
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
    items: usize,
    limits: CborLimits,
}

impl Reader<'_> {
    fn left(&self) -> usize {
        self.bytes.len() - self.at
    }
    fn take(&mut self, n: usize) -> Result<&[u8], CborError> {
        if n > self.left() {
            return Err(CborError::Truncated);
        }
        let out = &self.bytes[self.at..self.at + n];
        self.at += n;
        Ok(out)
    }
    fn argument(&mut self, info: u8) -> Result<u64, CborError> {
        let width = match info {
            0..=23 => return Ok(u64::from(info)),
            24 => 1,
            25 => 2,
            26 => 4,
            27 => 8,
            31 => return Err(CborError::Unsupported("an indefinite length")),
            _ => return Err(CborError::Unsupported("a reserved value")),
        };
        Ok(self
            .take(width)?
            .iter()
            .fold(0_u64, |n, b| (n << 8) | u64::from(*b)))
    }
    /// A length that must fit in what is left, at `per` bytes or more per element.
    fn length(&mut self, info: u8, per: usize) -> Result<usize, CborError> {
        let n = usize::try_from(self.argument(info)?).map_err(|_| CborError::Truncated)?;
        if n.checked_mul(per).is_none_or(|need| need > self.left()) {
            return Err(CborError::Truncated);
        }
        Ok(n)
    }
    fn count(&mut self, n: usize) -> Result<(), CborError> {
        self.items = self.items.checked_add(n).ok_or(CborError::TooMany)?;
        if self.items > self.limits.max_items {
            return Err(CborError::TooMany);
        }
        Ok(())
    }
    fn value(&mut self, depth: usize) -> Result<Value, CborError> {
        self.count(1)?;
        let head = *self.take(1)?.first().ok_or(CborError::Truncated)?;
        let (major, info) = (head >> 5, head & 0x1f);
        Ok(match major {
            0 => Value::Int(i128::from(self.argument(info)?)),
            1 => Value::Int(-1 - i128::from(self.argument(info)?)),
            2 => {
                let n = self.length(info, 1)?;
                Value::Bytes(self.take(n)?.to_vec())
            }
            3 => {
                let n = self.length(info, 1)?;
                Value::Text(
                    std::str::from_utf8(self.take(n)?)
                        .map_err(|_| CborError::InvalidText)?
                        .to_owned(),
                )
            }
            4 | 5 => {
                if depth >= self.limits.max_depth {
                    return Err(CborError::TooDeep);
                }
                let per = if major == 4 { 1 } else { 2 };
                let n = self.length(info, per)?;
                // Checked before anything is kept: a header claiming many items stops here.
                if self.items.saturating_add(n.saturating_mul(per)) > self.limits.max_items {
                    return Err(CborError::TooMany);
                }
                if major == 4 {
                    let mut items = Vec::with_capacity(n);
                    for _ in 0..n {
                        items.push(self.value(depth + 1)?);
                    }
                    Value::Array(items)
                } else {
                    let mut pairs: Vec<(Value, Value)> = Vec::with_capacity(n);
                    for _ in 0..n {
                        let key = self.value(depth + 1)?;
                        if pairs.iter().any(|(k, _)| *k == key) {
                            return Err(CborError::DuplicateKey);
                        }
                        let value = self.value(depth + 1)?;
                        pairs.push((key, value));
                    }
                    Value::Map(pairs)
                }
            }
            6 => return Err(CborError::Unsupported("a tag")),
            _ => match info {
                20 => Value::Bool(false),
                21 => Value::Bool(true),
                22 => Value::Null,
                25..=27 => return Err(CborError::Unsupported("a float")),
                _ => return Err(CborError::Unsupported("a simple value")),
            },
        })
    }
}
