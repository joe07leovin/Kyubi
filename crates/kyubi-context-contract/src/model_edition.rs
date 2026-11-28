use kyubi_core::{DecodeError, Decoder, Encoder, Hash32, TimestampMs, ValueError};
use std::collections::{BTreeMap, BTreeSet};

/// Directed relation identified independently of display names or endpoint order in a file.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct Link {
    /// Stable identity of the source node.
    pub from: Hash32,
    /// Numeric identity of the declared relationship kind.
    pub kind: u32,
    /// Stable identity of the destination node.
    pub to: Hash32,
}

/// Stable numeric identity of a schema pack's relation key. Independent of its
/// translated labels, declaration order and which other packs are active.
pub fn kind_number(key: &str) -> u32 {
    let mut encoder = Encoder::new(b"kyubi.model-link-kind.v1");
    let digest = encoder.text(key).finish();
    let bytes = digest.as_bytes();
    u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
}

/// One approved transition. Log position orders transitions with the same approval time.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ModelEdition {
    /// Wall-clock time of the relationship approval, in milliseconds.
    pub at: TimestampMs,
    /// Identity of the predecessor edition.
    pub before: Hash32,
    /// Identity of the edition produced by this approval.
    pub after: Hash32,
    /// Directed links added (true) or removed (false) at this position.
    pub changes: BTreeMap<Link, bool>,
}

impl ModelEdition {
    /// Create one edition for the effective difference between two confirmed sets.
    /// An unchanged approval has no new edition, including a retried approval.
    pub fn between(
        before: Hash32,
        at: TimestampMs,
        previous: &BTreeSet<Link>,
        next: &BTreeSet<Link>,
    ) -> Option<Self> {
        let changes: BTreeMap<_, _> = previous
            .difference(next)
            .cloned()
            .map(|l| (l, false))
            .chain(next.difference(previous).cloned().map(|l| (l, true)))
            .collect();
        if changes.is_empty() {
            return None;
        }
        let mut identity = Encoder::new(b"kyubi.model-edition.v1");
        identity.hash(&before).i64(at.get());
        Self::encode_changes(&changes, &mut identity);
        Some(Self {
            at,
            before,
            after: identity.finish(),
            changes,
        })
    }

    /// Apply a complete delta to its predecessor. A duplicate or missing position leaves state intact.
    ///
    /// # Errors
    /// The predecessor or the membership of a changed link disagrees with this edition.
    pub fn apply_to(
        &self,
        edition: &mut Hash32,
        links: &mut BTreeSet<Link>,
    ) -> Result<(), ValueError> {
        if *edition != self.before
            || self
                .changes
                .iter()
                .any(|(link, holds)| links.contains(link) == *holds)
        {
            return Err(ValueError::InvalidContextSnapshot);
        }
        for (link, holds) in &self.changes {
            if *holds {
                links.insert(link.clone());
            } else {
                links.remove(link);
            }
        }
        *edition = self.after;
        Ok(())
    }

    fn encode(&self, enc: &mut Encoder) {
        enc.i64(self.at.get()).hash(&self.before).hash(&self.after);
        Self::encode_changes(&self.changes, enc);
    }

    fn encode_changes(changes: &BTreeMap<Link, bool>, enc: &mut Encoder) {
        enc.u64(changes.len() as u64);
        for (link, holds) in changes {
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
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        reason = "invalid fixture data must fail the test"
    )]
    use super::*;
    #[test]
    fn rewiring_twice_in_one_second_replays_each_intermediate_state() {
        let id = |n| Hash32::from_bytes([n; 32]);
        let wiring = |n| {
            BTreeSet::from([Link {
                from: id(1),
                kind: 7,
                to: id(n),
            }])
        };
        let mut head = id(0);
        let mut state = wiring(2);
        let first =
            ModelEdition::between(head, TimestampMs::new(1001), &state, &wiring(3)).unwrap();
        let second =
            ModelEdition::between(first.after, TimestampMs::new(1009), &wiring(3), &wiring(2))
                .unwrap();
        assert!(second.apply_to(&mut head, &mut state).is_err());
        assert_eq!(state, wiring(2));
        first.apply_to(&mut head, &mut state).unwrap();
        assert_eq!(state, wiring(3));
        assert!(first.apply_to(&mut head, &mut state).is_err());
        second.apply_to(&mut head, &mut state).unwrap();
        assert_eq!(state, wiring(2));
        assert_ne!(head, id(0));
        assert!(ModelEdition::between(head, TimestampMs::new(1010), &state, &state).is_none());
    }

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
