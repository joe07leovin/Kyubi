//! A custom schema's versions are sealed records (`SchemaDefinition`, kind 35 in
//! config/kinds.toml, the definitions log): the schema's file text as it was put, or its
//! removal, with who and when. The schema list and its names are a read side replayed from
//! these records; a file is never the source.

use crate::custom_schema::Schema;
use kyubi_core::{DecodeError, Decoder, Encoder};

/// The longest schema text a record carries, in bytes (a frame holds much more; a schema file is
/// a few lines).
pub const MAX_TEXT_BYTES: usize = 16 * 1024;
/// The longest principal, in bytes.
pub const MAX_BY_BYTES: usize = 256;

/// One version of one schema: its text, or None when it was removed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SchemaDefinition {
    /// The schema's id.
    pub id: String,
    /// Its version, from 1, one more each time it is put or removed.
    pub version: u32,
    /// The schema file's text; None when this version removes it.
    pub text: Option<String>,
    /// Who.
    pub by: String,
    /// When, in milliseconds since 1970.
    pub at_ms: i64,
}

impl kyubi_core::RecordKind for SchemaDefinition {
    const NAMES: &'static [&'static str] = &["SchemaDefinition"];
    fn check(&self) -> Result<(), String> {
        if self.version == 0 {
            return Err("a schema version starts at 1".into());
        }
        if self.by.is_empty() || self.by.len() > MAX_BY_BYTES {
            return Err("who put it is empty or too long".into());
        }
        match &self.text {
            Some(text) => {
                if text.len() > MAX_TEXT_BYTES {
                    return Err(format!("the schema text is over {MAX_TEXT_BYTES} bytes"));
                }
                let schema = Schema::parse(text).map_err(|e| e.to_string())?;
                if schema.id != self.id {
                    return Err(format!(
                        "the text is the schema {}, not {}",
                        schema.id, self.id
                    ));
                }
            }
            None => {
                Schema::parse(&format!(
                    "id = {:?}\ntitle = \"x\"\ntemplate = \"{{signal}}\"\ncase = \"as_is\"\nmax_bytes = 1\n",
                    self.id
                ))
                .map_err(|_| format!("{:?} is not a schema id", self.id))?;
            }
        }
        Ok(())
    }
    fn encode_body(&self, enc: &mut Encoder) {
        enc.text(&self.id).u32(self.version);
        match &self.text {
            Some(text) => enc.option_tag(true).text(text),
            None => enc.option_tag(false),
        };
        enc.text(&self.by).i64(self.at_ms);
    }
    fn decode_body(_: &str, _: u32, dec: &mut Decoder<'_>) -> Result<Self, DecodeError> {
        let id = dec.text()?.to_owned();
        let version = dec.u32()?;
        let text = if dec.option_tag()? {
            Some(dec.text()?.to_owned())
        } else {
            None
        };
        let value = Self {
            id,
            version,
            text,
            by: dec.text()?.to_owned(),
            at_ms: dec.i64()?,
        };
        // A damaged or foreign version is refused, never guessed.
        kyubi_core::RecordKind::check(&value).map_err(|reason| {
            DecodeError::InvalidValue(kyubi_core::ValueError::RefusedByOwner {
                kind: "SchemaDefinition".into(),
                reason,
            })
        })?;
        Ok(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kyubi_core::Record;

    const LAKE: &str = "id = \"data-lake\"\ntitle = \"Data lake\"\ntemplate = \"plants.{site}.{signal}\"\ncase = \"snake\"\nmax_bytes = 128\n";

    fn put() -> SchemaDefinition {
        SchemaDefinition {
            id: "data-lake".into(),
            version: 1,
            text: Some(LAKE.into()),
            by: "anna".into(),
            at_ms: 5,
        }
    }

    #[test]
    fn a_schema_version_round_trips_and_a_removal_has_no_text() {
        for value in [
            put(),
            SchemaDefinition {
                text: None,
                version: 2,
                ..put()
            },
        ] {
            let record = Record::of(&value).unwrap();
            assert_eq!(record.open::<SchemaDefinition>().unwrap().unwrap(), value);
        }
    }

    #[test]
    fn a_bad_version_is_refused_before_it_is_sealed() {
        for bad in [
            SchemaDefinition {
                version: 0,
                ..put()
            },
            SchemaDefinition {
                by: String::new(),
                ..put()
            },
            SchemaDefinition {
                id: "other".into(),
                ..put()
            },
            SchemaDefinition {
                text: Some("id = 1".into()),
                ..put()
            },
            SchemaDefinition {
                text: Some("x".repeat(MAX_TEXT_BYTES + 1)),
                ..put()
            },
            SchemaDefinition {
                id: "../x".into(),
                text: None,
                ..put()
            },
        ] {
            assert!(Record::of(&bad).is_err(), "{bad:?}");
        }
    }
}
