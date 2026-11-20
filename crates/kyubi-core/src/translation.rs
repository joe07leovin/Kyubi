//! Table activation is ordered in the same chain as unchanged readings.
use crate::encoding::{Decoder, Encoder};
use crate::{ActorId, DecodeError, Hash32, TimestampMs};
/// The last revision before a reading identifies its translation table.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TranslationTableRevision {
    /// Digest of the complete immutable table and its captured inputs.
    pub digest: Hash32,
    /// Bounded operator description of the profile, mapping or pack change.
    pub changed: String,
    /// Author of the reviewed change.
    pub author: ActorId,
    /// Injected wall time; provenance is ordered by log position, not this time.
    pub at: TimestampMs,
}
impl TranslationTableRevision {
    pub(crate) fn encode(&self, e: &mut Encoder) {
        e.hash(&self.digest)
            .text(&self.changed)
            .text(self.author.as_str())
            .i64(self.at.get());
    }
    pub(crate) fn decode(d: &mut Decoder<'_>) -> Result<Self, DecodeError> {
        Ok(Self {
            digest: d.hash()?,
            changed: d.text()?.into(),
            author: ActorId::new(d.text()?)?,
            at: TimestampMs::new(d.i64()?),
        })
    }
}
impl std::fmt::Display for TranslationTableRevision {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "translation table {} by {}: {}",
            self.digest, self.author, self.changed
        )
    }
}

crate::kinds::record_kind!(TranslationTableRevision, "TranslationTableRevision");
