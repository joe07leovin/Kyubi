//! When a label came into force is a sealed record (`LabelInForce`, config/kinds.toml, the
//! definitions log): whenever the label of a meaning in a language changes, for any cause (the
//! site's decision, a pack installed or upgraded, the first load), the collector seals the new
//! label, its cause and the time it sealed it. A label's effective time is that record's time,
//! never guessed (docs/designs/thesaurus.md, "When a label took effect").

use kyubi_context_contract::LabelSource;
use kyubi_core::{DecodeError, Decoder, Encoder};
use std::num::NonZeroU32;

/// The longest label a record carries, in bytes.
pub const MAX_TEXT_BYTES: usize = 4 * 1024;
/// The longest language tag a record carries, in bytes.
pub const MAX_LANGUAGE_BYTES: usize = 64;

/// Why a label came into force. Codes are part of the sealed encoding: never reused or
/// renumbered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LabelCause {
    /// The label in force when Kyubi first knew the meaning: readings older than this record are
    /// shown under it.
    FirstLoad,
    /// The site signed the wording.
    SiteDecision,
    /// The selected packs changed (installed, upgraded or removed).
    Pack,
}

impl LabelCause {
    fn code(self) -> u8 {
        match self {
            Self::FirstLoad => 1,
            Self::SiteDecision => 2,
            Self::Pack => 3,
        }
    }
    fn from_code(code: u8) -> Option<Self> {
        Some(match code {
            1 => Self::FirstLoad,
            2 => Self::SiteDecision,
            3 => Self::Pack,
            _ => return None,
        })
    }
}

fn source_code(source: LabelSource) -> u8 {
    match source {
        LabelSource::Output => 1,
        LabelSource::Site => 2,
        LabelSource::Dictionary => 3,
        LabelSource::Alias => 4,
    }
}

fn source_from(code: u8) -> Option<LabelSource> {
    Some(match code {
        1 => LabelSource::Output,
        2 => LabelSource::Site,
        3 => LabelSource::Dictionary,
        4 => LabelSource::Alias,
        _ => return None,
    })
}

/// The label of one meaning in one language from `at_ms` on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LabelInForce {
    /// The meaning.
    pub concept: NonZeroU32,
    /// The language the label is in; None for the dictionary's own label or the key.
    pub language: Option<String>,
    /// The label.
    pub text: String,
    /// Where it comes from.
    pub source: LabelSource,
    /// Why it came into force.
    pub cause: LabelCause,
    /// When it was sealed, in milliseconds since 1970: when the label took effect.
    pub at_ms: i64,
}

impl kyubi_core::RecordKind for LabelInForce {
    const NAMES: &'static [&'static str] = &["LabelInForce"];
    fn check(&self) -> Result<(), String> {
        if self.text.is_empty() || self.text.len() > MAX_TEXT_BYTES {
            return Err(format!("a label is empty or over {MAX_TEXT_BYTES} bytes"));
        }
        if self
            .language
            .as_ref()
            .is_some_and(|tag| tag.is_empty() || tag.len() > MAX_LANGUAGE_BYTES)
        {
            return Err(format!(
                "a language tag is empty or over {MAX_LANGUAGE_BYTES} bytes"
            ));
        }
        if self.at_ms < 0 {
            return Err("a label's time is before 1970".into());
        }
        Ok(())
    }
    fn encode_body(&self, enc: &mut Encoder) {
        enc.u32(self.concept.get());
        match &self.language {
            Some(tag) => enc.option_tag(true).text(tag),
            None => enc.option_tag(false),
        };
        enc.text(&self.text)
            .u8(source_code(self.source))
            .u8(self.cause.code())
            .i64(self.at_ms);
    }
    fn decode_body(_: &str, _: u32, dec: &mut Decoder<'_>) -> Result<Self, DecodeError> {
        let refused = |reason: String| {
            DecodeError::InvalidValue(kyubi_core::ValueError::RefusedByOwner {
                kind: "LabelInForce".into(),
                reason,
            })
        };
        let concept =
            NonZeroU32::new(dec.u32()?).ok_or_else(|| refused("meaning number 0".into()))?;
        let language = if dec.option_tag()? {
            Some(dec.text()?.to_owned())
        } else {
            None
        };
        let text = dec.text()?.to_owned();
        let source = source_from(dec.u8()?).ok_or_else(|| refused("unknown source".into()))?;
        let cause =
            LabelCause::from_code(dec.u8()?).ok_or_else(|| refused("unknown cause".into()))?;
        let value = Self {
            concept,
            language,
            text,
            source,
            cause,
            at_ms: dec.i64()?,
        };
        // A damaged record is refused, never guessed.
        kyubi_core::RecordKind::check(&value).map_err(refused)?;
        Ok(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kyubi_core::Record;

    fn value() -> LabelInForce {
        LabelInForce {
            concept: NonZeroU32::new(151).unwrap(),
            language: Some("pt".into()),
            text: "Temperatura do ar".into(),
            source: LabelSource::Output,
            cause: LabelCause::Pack,
            at_ms: 5_000,
        }
    }

    #[test]
    fn a_label_in_force_round_trips() {
        for value in [
            value(),
            LabelInForce {
                language: None,
                source: LabelSource::Dictionary,
                cause: LabelCause::FirstLoad,
                ..value()
            },
            LabelInForce {
                cause: LabelCause::SiteDecision,
                source: LabelSource::Site,
                ..value()
            },
        ] {
            let record = Record::of(&value).unwrap();
            assert_eq!(record.open::<LabelInForce>().unwrap().unwrap(), value);
        }
    }

    #[test]
    fn a_label_in_force_that_is_not_one_is_refused() {
        for bad in [
            LabelInForce {
                text: String::new(),
                ..value()
            },
            LabelInForce {
                text: "x".repeat(MAX_TEXT_BYTES + 1),
                ..value()
            },
            LabelInForce {
                language: Some(String::new()),
                ..value()
            },
            LabelInForce {
                at_ms: -1,
                ..value()
            },
        ] {
            assert!(Record::of(&bad).is_err(), "{bad:?}");
        }
    }
}
