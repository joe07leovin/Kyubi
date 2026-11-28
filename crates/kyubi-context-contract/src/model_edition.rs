use kyubi_core::{DecodeError, Decoder, Encoder, Hash32, TimestampMs, ValueError};
use std::collections::BTreeMap;

/// Directed relation identified independently of display names or endpoint order in a file.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct Link {
    pub from: Hash32,
    pub kind: u32,
    pub to: Hash32,
}

/// One approved transition. Log position orders transitions with the same approval time.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ModelEdition {
    pub at: TimestampMs,
    pub before: Hash32,
    pub after: Hash32,
    pub changes: BTreeMap<Link, bool>,
}

impl ModelEdition {
    fn encode(&self, enc: &mut Encoder) {
        enc.i64(self.at.get())
            .hash(&self.before)
            .hash(&self.after)
            .u64(self.changes.len() as u64);
        for (link, holds) in &self.changes {
            enc.hash(&link.from)
                .u32(link.kind)
                .hash(&link.to)
                .option_tag(*holds);
        }
    }

    fn decode(dec: &mut Decoder<'_>) -> Result<Self, DecodeError> {
        let at = TimestampMs::new(dec.i64()?);
        let before = dec.hash()?;
        let after = dec.hash()?;
        let mut changes = BTreeMap::new();
        for _ in 0..dec.u64()? {
            let link = Link {
                from: dec.hash()?,
                kind: dec.u32()?,
                to: dec.hash()?,
            };
            if changes.insert(link, dec.option_tag()?).is_some() {
                return Err(ValueError::InvalidContextSnapshot.into());
            }
        }
        Ok(Self {
            at,
            before,
            after,
            changes,
        })
    }
}

impl std::fmt::Display for ModelEdition {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "model edition {} at {} ({} link changes)",
            self.after,
            self.at.get(),
            self.changes.len()
        )
    }
}

kyubi_core::record_kind!(ModelEdition, "ModelEdition");

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn two_changes_in_one_second_keep_their_approval_times_and_direction() {
        let id = |n| Hash32::from_bytes([n; 32]);
        let link = Link {
            from: id(1),
            kind: 7,
            to: id(2),
        };
        for (ms, before, after, holds) in [(1001, 3, 4, true), (1009, 4, 5, false)] {
            let edition = ModelEdition {
                at: TimestampMs::new(ms),
                before: id(before),
                after: id(after),
                changes: BTreeMap::from([(link.clone(), holds)]),
            };
            let record = kyubi_core::Record::of(&edition).expect("encode model edition");
            let decoded = record
                .open::<ModelEdition>()
                .expect("model edition kind")
                .expect("decode model edition");
            assert_eq!(decoded, edition);
        }
    }
}
