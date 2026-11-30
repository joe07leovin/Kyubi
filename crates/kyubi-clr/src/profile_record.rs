//! The write profile an output writes under, sealed (`FormatProfile`, kind 42 in
//! config/kinds.toml, the definitions log; ADR 0002 amendment 17): its cite (`id@version`), its
//! digest and exactly the canonical bytes the digest covers ([`crate::output::Compiled::record`]).
//! Sealed when a contract first pins the profile, so the log says which profile wrote what: a
//! batch cites its contract, the contract pins the profile's digest, and this record holds the
//! profile those bytes are.

use kyubi_core::{DecodeError, Decoder, Encoder, Hash32};
use sha2::{Digest, Sha256};

/// One write profile as sealed: what its fingerprint covers, and nothing a reader could take
/// on trust (the digest and cite are checked against the bytes).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormatProfile {
    /// `id@version`, as the profile names itself.
    pub cite: String,
    /// The SHA-256 of `canonical`: the profile's digest.
    pub digest: Hash32,
    /// The profile's canonical form (context/formats/README.md, "Fingerprint").
    pub canonical: Vec<u8>,
}

/// The identity a canonical form opens with (the profile's own `id` and `version`).
#[derive(serde::Deserialize)]
struct Named {
    id: String,
    version: u64,
}

impl FormatProfile {
    /// The record of a canonical form the CLR made: its digest is computed here, never given.
    pub(crate) fn sealing(cite: String, canonical: Vec<u8>) -> Self {
        Self {
            cite,
            digest: Hash32::from_bytes(Sha256::digest(&canonical).into()),
            canonical,
        }
    }

    /// The digest as a profile's fingerprint is written (lower-case hex, as
    /// [`crate::output::Compiled::digest`]).
    #[must_use]
    pub fn digest_hex(&self) -> String {
        self.digest.to_string()
    }

    /// The most bytes a canonical form (and so its cite) may be: the output-format settings'
    /// `max_canonical_bytes`.
    fn limit() -> Result<usize, String> {
        crate::writer::shipped_limits()
            .map(|l| l.max_canonical_bytes)
            .map_err(|e| e.to_string())
    }
}

impl kyubi_core::RecordKind for FormatProfile {
    const NAMES: &'static [&'static str] = &["FormatProfile"];

    fn check(&self) -> Result<(), String> {
        let limit = Self::limit()?;
        if self.canonical.is_empty() || self.canonical.len() > limit {
            return Err(format!(
                "a profile's canonical form is 1 to {limit} bytes, not {}",
                self.canonical.len()
            ));
        }
        if Hash32::from_bytes(Sha256::digest(&self.canonical).into()) != self.digest {
            return Err(format!(
                "the digest {} is not the canonical form's",
                self.digest
            ));
        }
        // The form opens with the profile itself (a metrics profile's quality table follows it).
        let named = serde_json::Deserializer::from_slice(&self.canonical)
            .into_iter::<Named>()
            .next()
            .and_then(Result::ok)
            .ok_or("the canonical form does not open with a profile's id and version")?;
        let cite = format!("{}@{}", named.id, named.version);
        if cite != self.cite {
            return Err(format!(
                "the record says {}, its canonical form is {cite}",
                self.cite
            ));
        }
        Ok(())
    }

    fn encode_body(&self, enc: &mut Encoder) {
        enc.text(&self.cite)
            .hash(&self.digest)
            .bytes(&self.canonical);
    }

    fn decode_body(_: &str, _: u32, dec: &mut Decoder<'_>) -> Result<Self, DecodeError> {
        let refused = |reason: String| {
            DecodeError::InvalidValue(kyubi_core::ValueError::RefusedByOwner {
                kind: "FormatProfile".into(),
                reason,
            })
        };
        let limit = Self::limit().map_err(refused)?;
        let cite = dec.text_within(limit, "format profile cite")?.to_owned();
        let digest = dec.hash()?;
        // An oversized form is refused by its stated length, before it is read.
        let len = dec.u64()?;
        let len = usize::try_from(len)
            .ok()
            .filter(|len| *len <= limit)
            .ok_or(DecodeError::Oversized {
                field: "format profile canonical form",
                limit,
            })?;
        let canonical = dec.take_exact(len)?.to_vec();
        let value = Self {
            cite,
            digest,
            canonical,
        };
        // A damaged or forged profile record is refused, never trusted.
        kyubi_core::RecordKind::check(&value).map_err(refused)?;
        Ok(value)
    }
}

/// The owners of this crate's record kinds, for a reader built by the composition root.
#[must_use]
pub fn owners() -> Vec<Box<dyn kyubi_core::KindOwner>> {
    vec![kyubi_core::kinds::owner::<FormatProfile>()]
}

#[cfg(test)]
mod tests {
    use super::*;
    use kyubi_core::Record;

    fn shipped() -> FormatProfile {
        crate::writer::Writer::shipped("readable-json@2")
            .unwrap()
            .profile()
            .record()
    }

    /// A shipped profile's record round-trips, and its digest is the profile's own.
    #[test]
    fn a_profile_record_round_trips_with_the_profiles_digest() {
        let writer = crate::writer::Writer::shipped("readable-json@2").unwrap();
        let record = writer.profile().record();
        assert_eq!(record.cite, "readable-json@2");
        assert_eq!(record.digest_hex(), writer.profile().digest());
        let sealed = Record::of(&record).unwrap();
        assert_eq!(sealed.open::<FormatProfile>().unwrap().unwrap(), record);
    }

    /// A record whose digest, cite or form does not hold is refused before it is sealed.
    #[test]
    fn a_forged_profile_record_is_refused() {
        let good = shipped();
        let mut other_digest = good.clone();
        other_digest.digest = Hash32::from_bytes([7; 32]);
        let mut other_cite = good.clone();
        other_cite.cite = "readable-json@3".into();
        let mut other_bytes = good.clone();
        other_bytes.canonical.push(b' ');
        let empty = FormatProfile::sealing("x@1".into(), Vec::new());
        let not_a_profile = FormatProfile::sealing("x@1".into(), b"[1,2]".to_vec());
        for bad in [other_digest, other_cite, other_bytes, empty, not_a_profile] {
            assert!(Record::of(&bad).is_err(), "{bad:?}");
        }
    }
}
