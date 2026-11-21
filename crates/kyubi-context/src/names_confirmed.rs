//! A group of tag names confirmed in one step (`NamesConfirmed`, config/kinds.toml): who, when,
//! which group, exactly the tags it covered and, when asked, the time from which outputs are
//! corrected. Sealed in the mapping log before the mapping change it belongs to; the change
//! that follows names the same mapping digest. A large group is sealed in parts.
use kyubi_core::{DecodeError, Decoder, Encoder};

/// Tags in one part, at most; a group with more is sealed in several parts.
pub const TAGS_PER_PART: usize = 2048;
/// Parts of one confirmation, at most (so a group covers at most this many times
/// `TAGS_PER_PART` tags, and the mapping log's last change is found past them).
pub const MAX_PARTS: usize = 64;
/// The longest device or address, label or key, in bytes.
pub const MAX_TEXT_BYTES: usize = 1024;

/// One part of one group confirmation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NamesConfirmed {
    /// Who confirmed.
    pub by: String,
    /// When, in milliseconds since 1970.
    pub at_ms: i64,
    /// The group as shown: Sure, a pattern ("VSD*_SPEED -> drive speed") or a machine.
    pub group: String,
    /// Hex SHA-256 of the mapping this confirmation stores; the mapping change that follows
    /// names the same one.
    pub mapping: String,
    /// This part, from 1, of `parts`.
    pub part: u32,
    /// Parts in all.
    pub parts: u32,
    /// The tags of this part: device and address.
    pub tags: Vec<(String, String)>,
    /// Fix the past too: outputs get a correction from this time (ms since 1970).
    pub fix_past_from: Option<i64>,
}

impl NamesConfirmed {
    /// The parts of one confirmation of `tags`.
    pub fn parts(
        by: &str,
        at_ms: i64,
        group: &str,
        mapping: &str,
        tags: &[(String, String)],
        fix_past_from: Option<i64>,
    ) -> Vec<Self> {
        let chunks: Vec<_> = tags.chunks(TAGS_PER_PART).collect();
        let parts = u32::try_from(chunks.len()).unwrap_or(u32::MAX);
        chunks
            .into_iter()
            .enumerate()
            .map(|(i, chunk)| Self {
                by: by.to_owned(),
                at_ms,
                group: group.to_owned(),
                mapping: mapping.to_owned(),
                part: u32::try_from(i + 1).unwrap_or(u32::MAX),
                parts,
                tags: chunk.to_vec(),
                fix_past_from,
            })
            .collect()
    }
}

impl kyubi_core::RecordKind for NamesConfirmed {
    const NAMES: &'static [&'static str] = &["NamesConfirmed"];
    fn check(&self) -> Result<(), String> {
        let plain = |t: &str| {
            !t.is_empty() && t.len() <= MAX_TEXT_BYTES && !t.chars().any(char::is_control)
        };
        if !plain(&self.by) || !plain(&self.group) {
            return Err("who or which group is empty, too long or not plain text".into());
        }
        if self.mapping.len() != 64 || !self.mapping.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("the mapping digest is not 64 hex characters".into());
        }
        if self.part == 0 || self.part > self.parts || self.parts as usize > MAX_PARTS {
            return Err(format!(
                "part {} of {} is not a part",
                self.part, self.parts
            ));
        }
        if self.tags.is_empty() || self.tags.len() > TAGS_PER_PART {
            return Err(format!("a part covers 1 to {TAGS_PER_PART} tags"));
        }
        if self.tags.iter().any(|(d, a)| !plain(d) || !plain(a)) {
            return Err("a tag's device or address is empty, too long or not plain text".into());
        }
        if self.fix_past_from.is_some_and(|from| from > self.at_ms) {
            return Err("the past is fixed from a time after the confirmation".into());
        }
        Ok(())
    }
    fn encode_body(&self, enc: &mut Encoder) {
        enc.text(&self.by)
            .i64(self.at_ms)
            .text(&self.group)
            .text(&self.mapping)
            .u32(self.part)
            .u32(self.parts)
            .u32(u32::try_from(self.tags.len()).unwrap_or(u32::MAX));
        for (device, address) in &self.tags {
            enc.text(device).text(address);
        }
        match self.fix_past_from {
            Some(from) => enc.option_tag(true).i64(from),
            None => enc.option_tag(false),
        };
    }
    fn decode_body(_: &str, _: u32, dec: &mut Decoder<'_>) -> Result<Self, DecodeError> {
        let by = dec.text()?.to_owned();
        let at_ms = dec.i64()?;
        let group = dec.text()?.to_owned();
        let mapping = dec.text()?.to_owned();
        let part = dec.u32()?;
        let parts = dec.u32()?;
        let count = dec.u32()? as usize;
        if count > TAGS_PER_PART {
            return Err(DecodeError::InvalidValue(
                kyubi_core::ValueError::RefusedByOwner {
                    kind: "NamesConfirmed".into(),
                    reason: format!("{count} tags in one part"),
                },
            ));
        }
        let mut tags = Vec::with_capacity(count);
        for _ in 0..count {
            tags.push((dec.text()?.to_owned(), dec.text()?.to_owned()));
        }
        let fix_past_from = if dec.option_tag()? {
            Some(dec.i64()?)
        } else {
            None
        };
        let value = Self {
            by,
            at_ms,
            group,
            mapping,
            part,
            parts,
            tags,
            fix_past_from,
        };
        // A damaged or foreign record is refused, never guessed.
        kyubi_core::RecordKind::check(&value).map_err(|reason| {
            DecodeError::InvalidValue(kyubi_core::ValueError::RefusedByOwner {
                kind: "NamesConfirmed".into(),
                reason,
            })
        })?;
        Ok(value)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use kyubi_core::Record;

    fn tags(n: usize) -> Vec<(String, String)> {
        (0..n)
            .map(|i| ("plc-1".to_owned(), format!("VSD{i}_SPEED")))
            .collect()
    }

    #[test]
    fn a_confirmation_lists_exactly_its_tags_and_a_large_one_is_sealed_in_parts() {
        let digest = "ab".repeat(32);
        let parts = NamesConfirmed::parts(
            "anna",
            9,
            "VSD*_SPEED \u{2192} drive speed",
            &digest,
            &tags(TAGS_PER_PART + 3),
            Some(5),
        );
        assert_eq!(parts.len(), 2);
        assert_eq!(
            (parts[1].part, parts[1].parts, parts[1].tags.len()),
            (2, 2, 3)
        );
        for part in &parts {
            let record = Record::of(part).unwrap();
            assert_eq!(record.open::<NamesConfirmed>().unwrap().unwrap(), *part);
        }
        let covered: usize = parts.iter().map(|p| p.tags.len()).sum();
        assert_eq!(covered, TAGS_PER_PART + 3);
    }

    #[test]
    fn a_damaged_or_hostile_confirmation_is_refused() {
        let good =
            NamesConfirmed::parts("anna", 9, "Sure", &"ab".repeat(32), &tags(2), None).remove(0);
        for bad in [
            NamesConfirmed {
                mapping: "x".into(),
                ..good.clone()
            },
            NamesConfirmed {
                part: 2,
                ..good.clone()
            },
            NamesConfirmed {
                tags: vec![],
                ..good.clone()
            },
            NamesConfirmed {
                group: "a\nb".into(),
                ..good.clone()
            },
            NamesConfirmed {
                fix_past_from: Some(10),
                ..good.clone()
            },
            NamesConfirmed {
                tags: vec![("plc-1".into(), String::new())],
                ..good.clone()
            },
        ] {
            assert!(Record::of(&bad).is_err(), "{bad:?}");
        }
    }
}
