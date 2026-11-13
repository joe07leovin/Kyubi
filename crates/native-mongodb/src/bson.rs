//! Bounded BSON subset shared by the client, its simulator and the smoke reader.
//! Types a command reply can carry are decoded; anything else is refused by name.

/// One BSON value of the supported subset.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    /// 0x01 double.
    Double(f64),
    /// 0x02 UTF-8 string.
    String(String),
    /// 0x03 embedded document.
    Document(Document),
    /// 0x04 array.
    Array(Vec<Value>),
    /// 0x05 binary with its subtype.
    Binary(u8, Vec<u8>),
    /// 0x07 ObjectId, kept opaque.
    ObjectId([u8; 12]),
    /// 0x08 boolean.
    Bool(bool),
    /// 0x09 UTC datetime in milliseconds.
    DateTime(i64),
    /// 0x0A null.
    Null,
    /// 0x10 32-bit integer.
    Int32(i32),
    /// 0x11 internal timestamp, kept opaque.
    Timestamp(u64),
    /// 0x12 64-bit integer.
    Int64(i64),
    /// 0x13 decimal128, kept opaque.
    Decimal128([u8; 16]),
}

/// An ordered BSON document.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Document(pub Vec<(String, Value)>);

impl Document {
    /// Empty document.
    pub fn new() -> Self {
        Self::default()
    }
    /// Append a field and return the document (builder style).
    pub fn with(mut self, key: &str, value: impl Into<Value>) -> Self {
        self.0.push((key.to_owned(), value.into()));
        self
    }
    /// First field with this name.
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.0.iter().find(|(name, _)| name == key).map(|(_, v)| v)
    }
    /// String field.
    pub fn str(&self, key: &str) -> Option<&str> {
        match self.get(key)? {
            Value::String(text) => Some(text),
            _ => None,
        }
    }
    /// Embedded document field.
    pub fn doc(&self, key: &str) -> Option<&Document> {
        match self.get(key)? {
            Value::Document(document) => Some(document),
            _ => None,
        }
    }
    /// Array field.
    pub fn array(&self, key: &str) -> Option<&[Value]> {
        match self.get(key)? {
            Value::Array(items) => Some(items),
            _ => None,
        }
    }
    /// Binary field payload (any subtype).
    pub fn binary(&self, key: &str) -> Option<&[u8]> {
        match self.get(key)? {
            Value::Binary(_, bytes) => Some(bytes),
            _ => None,
        }
    }
    /// Boolean field.
    pub fn bool(&self, key: &str) -> Option<bool> {
        match self.get(key)? {
            Value::Bool(flag) => Some(*flag),
            _ => None,
        }
    }
    /// Integral number field, whichever numeric type the server chose.
    pub fn int(&self, key: &str) -> Option<i64> {
        self.get(key)?.as_int()
    }
    /// Name of the first field (a command's name).
    pub fn first_key(&self) -> Option<&str> {
        self.0.first().map(|(name, _)| name.as_str())
    }
    /// Encode this document.
    pub fn to_bytes(&self) -> Result<Vec<u8>, String> {
        let mut out = Vec::new();
        encode_document(self, &mut out)?;
        Ok(out)
    }
}

impl Value {
    /// Integral value of a numeric BSON value (a double only when it is whole).
    pub fn as_int(&self) -> Option<i64> {
        match self {
            Value::Int32(number) => Some(i64::from(*number)),
            Value::Int64(number) => Some(*number),
            #[allow(clippy::cast_possible_truncation)]
            Value::Double(number)
                if number.fract() == 0.0 && number.abs() < 9_007_199_254_740_992.0 =>
            {
                Some(*number as i64)
            }
            _ => None,
        }
    }
}

impl From<&str> for Value {
    fn from(text: &str) -> Self {
        Value::String(text.to_owned())
    }
}
impl From<String> for Value {
    fn from(text: String) -> Self {
        Value::String(text)
    }
}
impl From<i32> for Value {
    fn from(number: i32) -> Self {
        Value::Int32(number)
    }
}
impl From<i64> for Value {
    fn from(number: i64) -> Self {
        Value::Int64(number)
    }
}
impl From<f64> for Value {
    fn from(number: f64) -> Self {
        Value::Double(number)
    }
}
impl From<bool> for Value {
    fn from(flag: bool) -> Self {
        Value::Bool(flag)
    }
}
impl From<Document> for Value {
    fn from(document: Document) -> Self {
        Value::Document(document)
    }
}
impl From<Vec<Value>> for Value {
    fn from(items: Vec<Value>) -> Self {
        Value::Array(items)
    }
}

fn length(bytes: usize) -> Result<[u8; 4], String> {
    i32::try_from(bytes)
        .map(i32::to_le_bytes)
        .map_err(|_| "BSON value exceeds 2 GiB".to_owned())
}
fn cstring(text: &str, out: &mut Vec<u8>) -> Result<(), String> {
    if text.as_bytes().contains(&0) {
        return Err("BSON field name contains a NUL byte".into());
    }
    out.extend_from_slice(text.as_bytes());
    out.push(0);
    Ok(())
}
fn encode_document(document: &Document, out: &mut Vec<u8>) -> Result<(), String> {
    let start = out.len();
    out.extend_from_slice(&[0; 4]);
    for (key, value) in &document.0 {
        encode_element(key, value, out)?;
    }
    out.push(0);
    let total = length(out.len() - start)?;
    out[start..start + 4].copy_from_slice(&total);
    Ok(())
}
fn encode_element(key: &str, value: &Value, out: &mut Vec<u8>) -> Result<(), String> {
    let kind = match value {
        Value::Double(_) => 0x01,
        Value::String(_) => 0x02,
        Value::Document(_) => 0x03,
        Value::Array(_) => 0x04,
        Value::Binary(..) => 0x05,
        Value::ObjectId(_) => 0x07,
        Value::Bool(_) => 0x08,
        Value::DateTime(_) => 0x09,
        Value::Null => 0x0A,
        Value::Int32(_) => 0x10,
        Value::Timestamp(_) => 0x11,
        Value::Int64(_) => 0x12,
        Value::Decimal128(_) => 0x13,
    };
    out.push(kind);
    cstring(key, out)?;
    match value {
        Value::Double(number) => out.extend_from_slice(&number.to_le_bytes()),
        Value::String(text) => {
            out.extend_from_slice(&length(text.len() + 1)?);
            out.extend_from_slice(text.as_bytes());
            out.push(0);
        }
        Value::Document(document) => encode_document(document, out)?,
        Value::Array(items) => {
            let indexed = Document(
                items
                    .iter()
                    .enumerate()
                    .map(|(index, item)| (index.to_string(), item.clone()))
                    .collect(),
            );
            encode_document(&indexed, out)?;
        }
        Value::Binary(subtype, bytes) => {
            out.extend_from_slice(&length(bytes.len())?);
            out.push(*subtype);
            out.extend_from_slice(bytes);
        }
        Value::ObjectId(id) => out.extend_from_slice(id),
        Value::Bool(flag) => out.push(u8::from(*flag)),
        Value::DateTime(millis) | Value::Int64(millis) => {
            out.extend_from_slice(&millis.to_le_bytes());
        }
        Value::Null => {}
        Value::Int32(number) => out.extend_from_slice(&number.to_le_bytes()),
        Value::Timestamp(stamp) => out.extend_from_slice(&stamp.to_le_bytes()),
        Value::Decimal128(bytes) => out.extend_from_slice(bytes),
    }
    Ok(())
}

struct Cursor<'a> {
    bytes: &'a [u8],
    at: usize,
}
impl<'a> Cursor<'a> {
    fn take(&mut self, count: usize) -> Result<&'a [u8], String> {
        let end = self
            .at
            .checked_add(count)
            .filter(|end| *end <= self.bytes.len())
            .ok_or("BSON value runs past its document")?;
        let slice = &self.bytes[self.at..end];
        self.at = end;
        Ok(slice)
    }
    fn array<const N: usize>(&mut self) -> Result<[u8; N], String> {
        let mut out = [0; N];
        out.copy_from_slice(self.take(N)?);
        Ok(out)
    }
    fn i32(&mut self) -> Result<i32, String> {
        Ok(i32::from_le_bytes(self.array()?))
    }
    fn size(&mut self) -> Result<usize, String> {
        usize::try_from(self.i32()?).map_err(|_| "BSON length is negative".to_owned())
    }
    fn cstring(&mut self) -> Result<String, String> {
        let rest = &self.bytes[self.at..];
        let end = rest
            .iter()
            .position(|byte| *byte == 0)
            .ok_or("BSON field name is not terminated")?;
        let text = std::str::from_utf8(&rest[..end])
            .map_err(|_| "BSON field name is not UTF-8")?
            .to_owned();
        self.at += end + 1;
        Ok(text)
    }
}

/// Decode exactly one document occupying all of `bytes`, nested at most `depth` levels.
pub fn decode(bytes: &[u8], depth: usize) -> Result<Document, String> {
    let mut cursor = Cursor { bytes, at: 0 };
    let document = decode_document(&mut cursor, depth)?;
    if cursor.at != bytes.len() {
        return Err("Trailing bytes after a BSON document".into());
    }
    Ok(document)
}

/// Length prefix of the document at the start of `bytes`.
pub fn document_length(bytes: &[u8]) -> Result<usize, String> {
    Cursor { bytes, at: 0 }.size()
}

fn decode_document(cursor: &mut Cursor<'_>, depth: usize) -> Result<Document, String> {
    let depth = depth
        .checked_sub(1)
        .ok_or("BSON document is nested too deeply")?;
    let total = cursor.size()?;
    if total < 5 {
        return Err("BSON document is shorter than its framing".into());
    }
    let body = cursor.take(total - 4)?;
    let (last, elements) = body.split_last().ok_or("Empty BSON document")?;
    if *last != 0 {
        return Err("BSON document is not terminated".into());
    }
    let mut inner = Cursor {
        bytes: elements,
        at: 0,
    };
    let mut fields = Vec::new();
    while inner.at < elements.len() {
        let kind = inner.take(1)?[0];
        let key = inner.cstring()?;
        let value = match kind {
            0x01 => Value::Double(f64::from_le_bytes(inner.array()?)),
            0x02 => {
                let size = inner.size()?;
                let raw = inner.take(size)?;
                let (end, text) = raw.split_last().ok_or("BSON string has no terminator")?;
                if *end != 0 {
                    return Err("BSON string is not terminated".into());
                }
                Value::String(
                    String::from_utf8(text.to_vec()).map_err(|_| "BSON string is not UTF-8")?,
                )
            }
            0x03 => Value::Document(decode_document(&mut inner, depth)?),
            0x04 => Value::Array(
                decode_document(&mut inner, depth)?
                    .0
                    .into_iter()
                    .map(|(_, value)| value)
                    .collect(),
            ),
            0x05 => {
                let size = inner.size()?;
                let subtype = inner.take(1)?[0];
                Value::Binary(subtype, inner.take(size)?.to_vec())
            }
            0x07 => Value::ObjectId(inner.array()?),
            0x08 => match inner.take(1)?[0] {
                0 => Value::Bool(false),
                1 => Value::Bool(true),
                _ => return Err("BSON boolean is neither 0 nor 1".into()),
            },
            0x09 => Value::DateTime(i64::from_le_bytes(inner.array()?)),
            0x0A => Value::Null,
            0x10 => Value::Int32(inner.i32()?),
            0x11 => Value::Timestamp(u64::from_le_bytes(inner.array()?)),
            0x12 => Value::Int64(i64::from_le_bytes(inner.array()?)),
            0x13 => Value::Decimal128(inner.array()?),
            other => {
                return Err(format!(
                    "BSON type 0x{other:02x} in field {key} is not supported"
                ));
            }
        };
        fields.push((key, value));
    }
    Ok(Document(fields))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use super::*;

    #[test]
    fn documents_round_trip_and_bounds_hold() {
        let document = Document::new()
            .with("insert", "evidence")
            .with("n", 3_i32)
            .with("seq", 7_i64)
            .with("ok", 1.0)
            .with("flag", true)
            .with("evidence", Value::Binary(0, vec![1, 2, 3]))
            .with("items", vec![Value::Int32(1), Value::Null])
            .with("at", Value::DateTime(5))
            .with("nested", Document::new().with("a", "b"));
        let bytes = document.to_bytes().unwrap();
        assert_eq!(document_length(&bytes).unwrap(), bytes.len());
        let decoded = decode(&bytes, 4).unwrap();
        assert_eq!(decoded, document);
        assert_eq!(decoded.int("ok"), Some(1));
        assert_eq!(decoded.int("seq"), Some(7));
        assert_eq!(decoded.binary("evidence"), Some(&[1, 2, 3][..]));
        assert!(decode(&bytes, 1).unwrap_err().contains("deeply"));
        assert!(decode(&bytes[..bytes.len() - 1], 4).is_err());
        // A JavaScript value (0x0D) is refused by name, not skipped.
        let mut code = Document::new().with("f", "x").to_bytes().unwrap();
        code[4] = 0x0D;
        assert!(decode(&code, 4).unwrap_err().contains("0x0d"));
        assert!(Document::new().with("a\0b", 1_i32).to_bytes().is_err());
    }
}
