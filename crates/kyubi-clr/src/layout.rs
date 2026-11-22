//! Fixed-layout binary values as profile data: a device's value bytes, their byte order or
//! an exact table of device patterns, and the encoding the value is sealed in. One lossless
//! language for every protocol whose values are fixed-width registers, words or bits.
use crate::{
    Error, Limits, digest,
    profile::{Capability, Language, Model, Wire},
    sample,
};
use kyubi_core::{Hash32, PayloadEncoding};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Byte order of a value on the wire.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Order {
    /// Most significant byte first, as sealed.
    Big,
    /// Least significant byte first; reversed when sealed.
    Little,
}

/// One value layout.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Field {
    /// Device bytes per value.
    pub bytes: usize,
    /// Byte order, for a layout without a value table.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order: Option<Order>,
    /// Payload encoding the value is sealed in.
    pub encoding: String,
    /// Exact device patterns (hex) and the sealed payload (hex) each stands for. When
    /// present it is the whole value set; any other pattern is refused.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub values: BTreeMap<String, String>,
}

/// A reviewed set of named layouts.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Document {
    /// Layouts by name.
    pub layout: BTreeMap<String, Field>,
}

/// One validated layout on the shared language port.
#[derive(Clone, Debug)]
pub struct FieldLanguage {
    encoding: PayloadEncoding,
    order: Option<Order>,
    bytes: usize,
    decode: BTreeMap<Vec<u8>, Vec<u8>>,
    encode: BTreeMap<Vec<u8>, Vec<u8>>,
    text_bytes: usize,
    digest: Hash32,
}

/// Validated layouts by name.
#[derive(Clone, Debug)]
pub struct Layouts(BTreeMap<String, FieldLanguage>);

fn width(encoding: PayloadEncoding) -> Option<usize> {
    use PayloadEncoding as E;
    Some(match encoding {
        E::I8 | E::U8 | E::Bool => 1,
        E::I16Be | E::U16Be => 2,
        E::I32Be | E::U32Be | E::F32Be => 4,
        E::I64Be | E::U64Be | E::F64Be => 8,
        E::Bytes | E::Utf8 | E::Json => return None,
    })
}

impl Layouts {
    /// Validate reviewed layouts before any device value is read.
    /// # Errors
    /// Empty, oversized, ambiguous or irreversible layouts, or an unknown encoding.
    pub fn new(document: Document, limits: &Limits) -> Result<Self, Error> {
        limits.validate()?;
        if document.layout.is_empty() || document.layout.len() > limits.fields {
            return Err(Error::Budget("layout count"));
        }
        let mut out = BTreeMap::new();
        for (name, field) in document.layout {
            if name.is_empty() || name.len() > limits.text_bytes {
                return Err(Error::Document("layout name"));
            }
            let encoding = PayloadEncoding::from_name(&field.encoding)
                .filter(|e| *e != PayloadEncoding::Json)
                .ok_or(Error::Document("layout encoding"))?;
            if field.bytes == 0
                || field.bytes > limits.message_bytes
                || field.values.len() > limits.fields
            {
                return Err(Error::Budget("layout width"));
            }
            let mut decode = BTreeMap::new();
            let mut encode = BTreeMap::new();
            if field.values.is_empty() {
                if field.order.is_none() || width(encoding).is_some_and(|w| w != field.bytes) {
                    return Err(Error::Document(
                        "layout order and width must fit its encoding",
                    ));
                }
            } else {
                if field.order.is_some() {
                    return Err(Error::Document("a value table has no byte order"));
                }
                for (device, sealed) in &field.values {
                    let device = kyubi_fs::hex::decode_lower(device)
                        .ok_or(Error::Document("layout pattern is not lower-case hex"))?;
                    let sealed = kyubi_fs::hex::decode_lower(sealed)
                        .ok_or(Error::Document("layout pattern is not lower-case hex"))?;
                    if device.len() != field.bytes
                        || sample::payload(&sample::value(encoding, &sealed)?).is_err()
                        || width(encoding).is_some_and(|w| w != sealed.len())
                        || encoding.decode_scalar(&sealed).is_none() && width(encoding).is_some()
                    {
                        return Err(Error::Document("layout value does not fit"));
                    }
                    if encode.insert(sealed.clone(), device.clone()).is_some() {
                        return Err(Error::Collision(
                            "layout value table is not reversible".into(),
                        ));
                    }
                    decode.insert(device, sealed);
                }
            }
            let canonical = serde_json::to_vec(&(&name, &field))?;
            out.insert(
                name,
                FieldLanguage {
                    encoding,
                    order: field.order,
                    bytes: field.bytes,
                    decode,
                    encode,
                    text_bytes: limits.text_bytes,
                    digest: digest(&canonical),
                },
            );
        }
        Ok(Self(out))
    }

    /// The layout of this name.
    pub fn get(&self, name: &str) -> Option<&FieldLanguage> {
        self.0.get(name)
    }

    /// Layout names, for admission checks.
    pub fn names(&self) -> BTreeSet<&str> {
        self.0.keys().map(String::as_str).collect()
    }
}

impl FieldLanguage {
    /// The encoding values of this layout are sealed in.
    pub fn encoding(&self) -> PayloadEncoding {
        self.encoding
    }

    /// Device bytes per value, the read extent of this layout.
    pub fn bytes(&self) -> usize {
        self.bytes
    }

    /// Sealed payload bytes for one device value read at `address`.
    /// # Errors
    /// The value does not match the layout.
    pub fn payload(&self, address: &str, device: &[u8]) -> Result<Vec<u8>, Error> {
        let model = self.decode(&Wire {
            path: address.into(),
            bytes: device.to_vec(),
        })?;
        Ok(sample::payload(&model.value)?.1)
    }

    fn reorder(&self, bytes: &[u8]) -> Vec<u8> {
        let mut out = bytes.to_vec();
        if self.order == Some(Order::Little) {
            out.reverse();
        }
        out
    }

    fn key(&self, path: &str) -> Result<String, Error> {
        if path.is_empty() || path.len() > self.text_bytes || path.chars().any(char::is_control) {
            return Err(Error::Wire("invalid address"));
        }
        Ok(path.to_owned())
    }
}

impl Language for FieldLanguage {
    fn digest(&self) -> Hash32 {
        self.digest
    }
    fn capability(&self) -> Capability {
        Capability::Both
    }
    fn lossless(&self) -> bool {
        true
    }
    fn fidelity(&self) -> &'static str {
        "lossless: every admitted device value encodes back to the same bytes"
    }
    fn decode(&self, wire: &Wire) -> Result<Model, Error> {
        if wire.bytes.len() != self.bytes {
            return Err(Error::Wire("value width does not match its layout"));
        }
        let payload = if self.decode.is_empty() {
            self.reorder(&wire.bytes)
        } else {
            self.decode
                .get(&wire.bytes)
                .cloned()
                .ok_or(Error::Wire("value is not in its layout's table"))?
        };
        Ok(Model {
            key: self.key(&wire.path)?,
            value: sample::value(self.encoding, &payload)?,
            time_ms: None,
            quality: None,
            unit: None,
            status: None,
        })
    }
    fn encode(&self, model: &Model) -> Result<Wire, Error> {
        let (encoding, payload) = sample::payload(&model.value)?;
        if encoding != self.encoding {
            return Err(Error::Wire("value encoding does not match its layout"));
        }
        let bytes = if self.encode.is_empty() {
            if payload.len() != self.bytes {
                return Err(Error::Wire("value width does not match its layout"));
            }
            self.reorder(&payload)
        } else {
            self.encode
                .get(&payload)
                .cloned()
                .ok_or(Error::Wire("value is not in its layout's table"))?
        };
        Ok(Wire {
            path: self.key(&model.key)?,
            bytes,
        })
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn limits() -> Limits {
        serde_json::from_str(include_str!("../../../config/translation/limits.json")).unwrap()
    }

    fn layouts(text: &str) -> Result<Layouts, Error> {
        Layouts::new(serde_json::from_str(text)?, &limits())
    }

    const WORD_AND_BIT: &str = r#"{"layout":{
        "word":{"bytes":2,"order":"little","encoding":"u16be"},
        "bit":{"bytes":1,"encoding":"bool","values":{"00":"00","10":"01"}}}}"#;

    #[test]
    fn words_reorder_and_bits_use_their_table_losslessly() {
        let l = layouts(WORD_AND_BIT).unwrap();
        let word = l.get("word").unwrap();
        assert_eq!(word.payload("D:0", &[0x34, 0x12]).unwrap(), [0x12, 0x34]);
        let bit = l.get("bit").unwrap();
        assert_eq!(bit.payload("M:0", &[0x10]).unwrap(), [1]);
        assert!(bit.payload("M:0", &[0x11]).is_err());
        assert!(word.payload("D:0", &[1, 2, 3]).is_err());
        for (language, bytes) in [(word, vec![0xff, 0x7f]), (bit, vec![0x10]), (bit, vec![0])] {
            let wire = Wire {
                path: "X:1".into(),
                bytes,
            };
            assert_eq!(
                language.encode(&language.decode(&wire).unwrap()).unwrap(),
                wire
            );
        }
    }

    #[test]
    fn hostile_or_ambiguous_layouts_are_refused() {
        for text in [
            r#"{"layout":{}}"#,
            r#"{"layout":{"w":{"bytes":2,"encoding":"u16be"}}}"#,
            r#"{"layout":{"w":{"bytes":4,"order":"big","encoding":"u16be"}}}"#,
            r#"{"layout":{"w":{"bytes":0,"order":"big","encoding":"bytes"}}}"#,
            r#"{"layout":{"w":{"bytes":2,"order":"big","encoding":"json"}}}"#,
            r#"{"layout":{"w":{"bytes":2,"order":"big","encoding":"drop table"}}}"#,
            r#"{"layout":{"w":{"bytes":9999999,"order":"big","encoding":"bytes"}}}"#,
            r#"{"layout":{"b":{"bytes":1,"encoding":"bool","values":{"00":"01","10":"01"}}}}"#,
            r#"{"layout":{"b":{"bytes":1,"encoding":"bool","values":{"00":"02"}}}}"#,
            r#"{"layout":{"b":{"bytes":1,"encoding":"bool","values":{"0":"00"}}}}"#,
            r#"{"layout":{"b":{"bytes":1,"order":"big","encoding":"bool","values":{"00":"00"}}}}"#,
            r#"{"layout":{"b":{"bytes":1,"encoding":"bool","values":{"ZZ":"00"}}}}"#,
            r#"{"layout":{"w":{"bytes":2,"order":"big","encoding":"u16be","extra":1}}}"#,
        ] {
            assert!(layouts(text).is_err(), "{text}");
        }
    }
}
