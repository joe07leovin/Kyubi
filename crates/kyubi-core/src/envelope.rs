//! Envelopes: records sealed with their position and hash-chain link.

use crate::encoding::{Decoder, ENVELOPE_TAG, Encoder};
use crate::error::{DecodeError, EnvelopeError};
use crate::id::{Hash32, SeqId};
use crate::record::Record;

/// A record sealed into the log.
///
/// The fields are private and the only constructors compute or verify the
/// hash, so an `Envelope` value always carries a hash that matches its
/// contents. Whether it links correctly to its predecessor is checked by the
/// chain, not by the envelope alone.
///
/// Stored form: `id ‖ prev_hash ‖ [site header] ‖ kind ‖ body ‖ hash`, and the hash covers
/// `ENVELOPE_TAG ‖` everything before it. A site is sealed in a header before the kind (frame
/// code `SITE`), so the body ends where the hash starts and the core never opens it to find
/// the end. Logs sealed earlier carry the site after the body; that layout is still read and
/// re-encoded byte for byte.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Envelope {
    id: SeqId,
    prev_hash: Hash32,
    record: Record,
    hash: Hash32,
    site: Option<crate::EdgeId>,
    site_after_body: bool,
    site_unknown: bool,
}

/// The site of a record from an old frame cannot be told: its body may carry the site after it,
/// and the reader was not given the kind's owner to find where the body ends.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("site of a {kind} record is unknown (old frame): its owner was not given to the reader")]
pub struct SiteUnknown {
    /// The record's kind.
    pub kind: crate::Kind,
}

impl Envelope {
    /// Seals `record` at position `id`, linked to the envelope whose hash is `prev_hash`.
    pub fn seal(id: SeqId, prev_hash: Hash32, record: Record) -> Self {
        Self::sealed(id, prev_hash, record, None, false)
    }

    /// Seal with an enrolled site identity. Existing, unassigned envelopes remain byte-identical.
    pub fn seal_at_site(id: SeqId, prev_hash: Hash32, record: Record, site: crate::EdgeId) -> Self {
        Self::sealed(id, prev_hash, record, Some(site), false)
    }

    fn sealed(
        id: SeqId,
        prev_hash: Hash32,
        record: Record,
        site: Option<crate::EdgeId>,
        site_after_body: bool,
    ) -> Self {
        let mut envelope = Self {
            id,
            prev_hash,
            record,
            hash: Hash32::from_bytes([0; 32]),
            site,
            site_after_body,
            site_unknown: false,
        };
        let mut enc = Encoder::new(ENVELOPE_TAG);
        envelope.encode_body(&mut enc);
        envelope.hash = enc.finish();
        envelope
    }

    /// Site covered by this seal; pre-enrolment records belong to their original box.
    ///
    /// # Errors
    /// The site cannot be told without the kind's owner (see [`Envelope::decode_old`]).
    pub fn site<'a>(&'a self, log: &'a crate::LogId) -> Result<&'a crate::EdgeId, SiteUnknown> {
        if self.site_unknown {
            return Err(SiteUnknown { kind: self.kind() });
        }
        Ok(self.site.as_ref().unwrap_or(&log.edge))
    }

    /// Complete record identity including its immutable site attribution.
    ///
    /// # Errors
    /// The site cannot be told without the kind's owner.
    pub fn identity(&self, log: &crate::LogId) -> Result<crate::log::SiteRecordRef, SiteUnknown> {
        Ok(crate::log::SiteRecordRef {
            site: self.site(log)?.clone(),
            record: crate::RecordRef {
                log: log.clone(),
                seq: self.id,
            },
        })
    }

    /// Explicit enrolled attribution, if this is a new-format envelope.
    pub fn assigned_site(&self) -> Option<&crate::EdgeId> {
        self.site.as_ref()
    }

    /// Rebuilds an envelope read from storage, verifying the stored hash.
    ///
    /// # Errors
    /// The stored hash does not match the hash computed from the supplied parts.
    pub fn from_parts(
        id: SeqId,
        prev_hash: Hash32,
        record: Record,
        stored: Hash32,
    ) -> Result<Self, EnvelopeError> {
        Self::seal(id, prev_hash, record).verified(stored)
    }

    fn verified(self, stored: Hash32) -> Result<Self, EnvelopeError> {
        if self.hash == stored {
            Ok(self)
        } else {
            Err(EnvelopeError::HashMismatch {
                id: self.id,
                stored,
                computed: self.hash,
            })
        }
    }

    /// Position in the log.
    pub fn id(&self) -> SeqId {
        self.id
    }

    /// Hash of the previous envelope; the log's [`LogId::genesis`](crate::LogId::genesis) for the first.
    pub fn prev_hash(&self) -> &Hash32 {
        &self.prev_hash
    }

    /// The sealed record.
    pub fn record(&self) -> &Record {
        &self.record
    }

    /// The record's kind, read from the frame; a reader filters on it without opening bodies.
    pub fn kind(&self) -> crate::Kind {
        self.record.kind()
    }

    /// Opens the record as `T`, decoded by `T` alone; `None` when the kind is not one of `T`'s.
    pub fn open<T: crate::RecordKind>(&self) -> Option<Result<T, DecodeError>> {
        self.record.open()
    }

    /// SHA-256 over the canonical encoding of id, prev_hash and record.
    pub fn hash(&self) -> &Hash32 {
        &self.hash
    }

    /// The storage form: the canonical body (id, prev_hash, record) followed by
    /// the 32-byte hash. The domain tag is not stored; the hash covers
    /// `ENVELOPE_TAG ‖ body` (see ADR 0003).
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut enc = Encoder::default();
        self.encode_body(&mut enc);
        enc.hash(&self.hash);
        enc.into_bytes()
    }

    /// Bytes the storage form of an envelope holding `record` takes:
    /// id (8), `prev_hash` (32), the record, and the hash (32).
    pub fn stored_len(record: &Record) -> usize {
        8 + 32 + record.encoded_len() + 32
    }

    /// Exact stored size, including an enrolled site if present.
    pub fn stored_size(&self) -> usize {
        Self::stored_len(&self.record) + self.site.as_ref().map_or(0, |s| 1 + 8 + s.as_str().len())
    }

    /// The kind of a stored envelope, read from its frame without opening the body or checking
    /// the seal: for filtering before a full [`Envelope::decode`].
    ///
    /// # Errors
    /// The frame is truncated or names an unusable kind.
    pub fn kind_of(bytes: &[u8]) -> Result<crate::Kind, DecodeError> {
        let mut dec = Decoder::new(bytes);
        dec.u64()?;
        dec.hash()?;
        if bytes.get(dec.position()) == Some(&crate::kinds::SITE) {
            dec.u8()?;
            dec.text()?;
        }
        crate::Kind::decode(&mut dec)
    }

    /// Reads the storage form back, then verifies the stored hash. Rejects truncated input,
    /// trailing bytes and invalid values; a kind this build does not read is kept unopened.
    ///
    /// # Errors
    /// The bytes are malformed, contain an invalid record, or fail the envelope seal.
    pub fn decode(bytes: &[u8]) -> Result<Self, DecodeError> {
        Self::decode_layout(bytes, None)
    }

    /// Reads an envelope from an old frame (sealed before open records), where a site may
    /// follow the body. The owners of kinds the core does not open, passed by the composition
    /// root, tell where such a body ends, so its site is read exactly. Without its owner the
    /// record stays unopened, still verifies, and its site is unknown when its body could end
    /// in one.
    ///
    /// # Errors
    /// As [`Envelope::decode`], or an owner refuses the body.
    pub fn decode_old(
        bytes: &[u8],
        owners: &[Box<dyn crate::KindOwner>],
    ) -> Result<Self, DecodeError> {
        Self::decode_layout(bytes, Some(owners))
    }

    /// `old` holds the owners when the frame is old and may carry a site after the body.
    fn decode_layout(
        bytes: &[u8],
        old: Option<&[Box<dyn crate::KindOwner>]>,
    ) -> Result<Self, DecodeError> {
        let mut dec = Decoder::new(bytes);
        let id = SeqId::new(dec.u64()?)?;
        let prev_hash = dec.hash()?;
        let mut site = None;
        if bytes.get(dec.position()) == Some(&crate::kinds::SITE) {
            dec.u8()?;
            site = Some(crate::EdgeId::new(dec.text()?)?);
        }
        let mut record = Record::decode(&mut dec, 32)?;
        let mut site_after_body = old.is_some() && site.is_none() && dec.remaining() > 32;
        if site_after_body {
            dec.code("envelope extension", |code| (code == 1).then_some(()))?;
            site = Some(crate::EdgeId::new(dec.text()?)?);
        }
        let mut site_unknown = false;
        if let (Some(owners), None, Record::Unknown(unknown)) = (old, &site, &mut record) {
            match owners.iter().find(|owner| owner.owns(unknown.kind())) {
                Some(owner) => {
                    let len = owner.body_len(unknown.kind(), unknown.body())?;
                    if len < unknown.body().len() {
                        let trailer = unknown.split_off(len);
                        let mut t = Decoder::new(&trailer);
                        t.code("envelope extension", |code| (code == 1).then_some(()))?;
                        site = Some(crate::EdgeId::new(t.text()?)?);
                        t.finish()?;
                        site_after_body = true;
                    }
                }
                None => site_unknown = may_end_in_a_site(unknown.body()),
            }
        }
        let stored = dec.hash()?;
        dec.finish()?;
        let code = match &record {
            Record::Unknown(unknown) => Some(unknown.kind().code()),
            _ => None,
        };
        let mut envelope = Self::sealed(id, prev_hash, record, site, site_after_body);
        envelope.site_unknown = site_unknown;
        envelope.verified(stored).map_err(|error| match code {
            // An unopened kind whose seal fails is not evidence of anything.
            Some(code) => DecodeError::UnknownCode {
                field: "record type",
                code,
            },
            None => error.into(),
        })
    }

    /// The form an envelope travels in between processes: its stored bytes after one layout
    /// byte, so the receiver needs no kind owner. 2: this build's layout. 1: an old envelope
    /// whose site follows the body; a `u32` record length comes before the stored bytes. 0: an
    /// old envelope whose site is unknown. The seal covers the stored bytes alone, unchanged.
    pub fn to_wire(&self) -> Vec<u8> {
        let mut enc = Encoder::default();
        if self.site_unknown {
            enc.u8(0);
        } else if self.site_after_body {
            let len = u32::try_from(self.record.encoded_len()).unwrap_or(u32::MAX);
            enc.u8(1).u32(len);
        } else {
            enc.u8(2);
        }
        let mut bytes = enc.into_bytes();
        bytes.extend_from_slice(&self.to_bytes());
        bytes
    }

    /// Reads [`Envelope::to_wire`], verifying the seal over the stored bytes.
    ///
    /// # Errors
    /// The layout byte is unknown, the record length does not fit, or the stored bytes are
    /// malformed or fail the seal.
    pub fn from_wire(bytes: &[u8]) -> Result<Self, DecodeError> {
        let mut dec = Decoder::new(bytes);
        match dec.u8()? {
            2 => Self::decode(dec.all_but(0)?),
            0 => {
                let mut envelope = Self::decode(dec.all_but(0)?)?;
                envelope.site_unknown = matches!(envelope.record, Record::Unknown(_));
                Ok(envelope)
            }
            1 => {
                let len = usize::try_from(dec.u32()?).unwrap_or(usize::MAX);
                let stored = dec.all_but(0)?;
                let mut frame = Decoder::new(stored);
                let id = SeqId::new(frame.u64()?)?;
                let prev_hash = frame.hash()?;
                let record_bytes = frame.take_exact(len)?;
                let mut body = Decoder::new(record_bytes);
                let record = Record::decode(&mut body, 0)?;
                body.finish()?;
                frame.code("envelope extension", |code| (code == 1).then_some(()))?;
                let site = Some(crate::EdgeId::new(frame.text()?)?);
                let stored_hash = frame.hash()?;
                frame.finish()?;
                Ok(Self::sealed(id, prev_hash, record, site, true).verified(stored_hash)?)
            }
            code => Err(DecodeError::UnknownCode {
                field: "envelope layout",
                code,
            }),
        }
    }

    /// Whether this envelope has the old layout, where a site may follow the body: it is
    /// stored and sent as old (a version 1 WAL frame, wire layout 1 or 0).
    pub fn old_layout(&self) -> bool {
        self.site_after_body || self.site_unknown
    }

    /// Whether the site is unknown (see [`Envelope::site`]).
    pub fn site_unknown(&self) -> bool {
        self.site_unknown
    }

    fn encode_body(&self, enc: &mut Encoder) {
        enc.u64(self.id.get()).hash(&self.prev_hash);
        match &self.site {
            Some(site) if !self.site_after_body => {
                enc.u8(crate::kinds::SITE).text(site.as_str());
                self.record.encode(enc);
            }
            Some(site) => {
                self.record.encode(enc);
                enc.u8(1).text(site.as_str());
            }
            None => self.record.encode(enc),
        }
    }
}

/// Whether `body` could end in an old-layout site: `1 ‖ u64 length ‖ a valid site name`.
fn may_end_in_a_site(body: &[u8]) -> bool {
    (1..=crate::EdgeId::MAX_LEN).any(|len| {
        let Some(start) = body.len().checked_sub(len + 9) else {
            return false;
        };
        body[start] == 1
            && body[start + 1..start + 9] == (len as u64).to_be_bytes()
            && std::str::from_utf8(&body[start + 9..]).is_ok_and(|t| crate::EdgeId::new(t).is_ok())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::channel::{ChannelAddress, DeviceId, PayloadEncoding, SourceChannel};
    use crate::gap::{DataGap, GapCause};
    use crate::log::{EdgeId, LogId, RecordRef};
    use crate::reading::{
        LateDelivery, LateReason, Payload, QualityClass, RawReading, SourceMessageId, SourceQuality,
    };
    use crate::record::{ActorId, CheckId, CheckOutcome, TombstoneReason};
    use crate::time::{MonoNs, RunId, TimestampMs};

    #[test]
    fn site_is_sealed_without_rewriting_legacy_evidence() {
        let log = LogId::raw(EdgeId::new("box-one").unwrap());
        let record = Record::RawPayload(reading());
        let old = Envelope::seal(SeqId::FIRST, log.genesis(), record.clone());
        assert_eq!(old.site(&log), Ok(&log.edge));
        assert_eq!(old.to_bytes().len(), Envelope::stored_len(&record));
        assert_eq!(Envelope::decode(&old.to_bytes()).unwrap(), old);
        let site = EdgeId::new("plant-one").unwrap();
        let new =
            Envelope::seal_at_site(old.id().next().unwrap(), *old.hash(), record, site.clone());
        assert_eq!(new.site(&log), Ok(&site));
        assert_eq!(Envelope::decode(&new.to_bytes()).unwrap(), new);
        crate::verify(&log, [&old, &new]).unwrap();
        let mut altered = new.to_bytes();
        let at = altered
            .windows(site.as_str().len())
            .position(|v| v == site.as_str().as_bytes())
            .unwrap();
        altered[at] = b'x';
        assert!(Envelope::decode(&altered).is_err());
        for n in 0..new.to_bytes().len() {
            assert!(Envelope::decode(&new.to_bytes()[..n]).is_err());
        }
    }

    fn reading() -> RawReading {
        RawReading {
            channel: SourceChannel {
                device: DeviceId::new("plc-salts-01").unwrap(),
                adapter: "fixture-a".into(),
                address: ChannelAddress::new("ns=2;s=Tank1.Level").unwrap(),
                encoding: PayloadEncoding::F32Be,
            },
            payload: Payload::from(vec![0x41, 0x20, 0x00, 0x00]),
            run: RunId::new(3),
            t_wall: TimestampMs::new(1_761_739_200_000),
            t_mono: MonoNs::new(5_000_000),
            t_origin: Some(TimestampMs::new(1_761_739_199_990)),
            source_id: None,
            source_quality: None,
            late: None,
        }
    }

    /// Any fixed link works here; chain linkage is tested in `chain`.
    const PREV: Hash32 = Hash32::from_bytes([0; 32]);

    fn raw_log() -> LogId {
        LogId::raw(EdgeId::new("pbg-salts-edge01").unwrap())
    }

    fn rref(n: u64) -> RecordRef {
        RecordRef {
            log: raw_log(),
            seq: seq(n),
        }
    }

    fn seq(n: u64) -> SeqId {
        SeqId::new(n).unwrap()
    }

    fn hash_of(id: SeqId, prev: Hash32, record: Record) -> Hash32 {
        *Envelope::seal(id, prev, record).hash()
    }

    fn raw_hash(edit: impl FnOnce(&mut RawReading)) -> Hash32 {
        let mut r = reading();
        edit(&mut r);
        hash_of(SeqId::FIRST, PREV, Record::RawPayload(r))
    }

    #[test]
    fn hash_changes_with_every_envelope_field() {
        let base = hash_of(SeqId::FIRST, PREV, Record::RawPayload(reading()));
        assert_ne!(hash_of(seq(2), PREV, Record::RawPayload(reading())), base);
        assert_ne!(
            hash_of(
                SeqId::FIRST,
                Hash32::from_bytes([1; 32]),
                Record::RawPayload(reading())
            ),
            base
        );
    }

    type ReadingEdit = Box<dyn FnOnce(&mut RawReading)>;

    #[test]
    fn hash_changes_with_every_reading_field() {
        let base = raw_hash(|_| {});
        let edits: Vec<(&str, ReadingEdit)> = vec![
            (
                "device",
                Box::new(|r| r.channel.device = DeviceId::new("plc-salts-02").unwrap()),
            ),
            (
                "protocol",
                Box::new(|r| r.channel.adapter = "fixture-b".into()),
            ),
            (
                "address",
                Box::new(|r| r.channel.address = ChannelAddress::new("40001").unwrap()),
            ),
            (
                "encoding",
                Box::new(|r| r.channel.encoding = PayloadEncoding::Bytes),
            ),
            (
                "payload",
                Box::new(|r| r.payload = Payload::from(vec![0x41, 0x20, 0x00, 0x01])),
            ),
            ("run", Box::new(|r| r.run = RunId::new(4))),
            (
                "t_wall",
                Box::new(|r| r.t_wall = TimestampMs::new(1_761_739_200_001)),
            ),
            ("t_mono", Box::new(|r| r.t_mono = MonoNs::new(5_000_001))),
            ("t_origin", Box::new(|r| r.t_origin = None)),
            (
                "source_id",
                Box::new(|r| r.source_id = Some(SourceMessageId::new("m-1").unwrap())),
            ),
            (
                "source_quality",
                Box::new(|r| {
                    r.source_quality = Some(SourceQuality {
                        class: QualityClass::Good,
                        native: None,
                    })
                }),
            ),
        ];
        for (field, edit) in edits {
            assert_ne!(
                raw_hash(edit),
                base,
                "changing {field} did not change the hash"
            );
        }
    }

    #[test]
    fn hash_changes_with_every_tombstone_field() {
        let tombstone = |subject, reason, actor: &str, note: &str| Record::Tombstone {
            subject: rref(subject),
            reason,
            actor: ActorId::new(actor).unwrap(),
            note: note.to_owned(),
        };
        let h = |r| hash_of(seq(9), PREV, r);
        let base = h(tombstone(
            5,
            TombstoneReason::ConfigError,
            "op-1",
            "wrong scaling",
        ));
        assert_ne!(
            h(tombstone(
                6,
                TombstoneReason::ConfigError,
                "op-1",
                "wrong scaling"
            )),
            base
        );
        assert_ne!(
            h(tombstone(
                5,
                TombstoneReason::TestData,
                "op-1",
                "wrong scaling"
            )),
            base
        );
        assert_ne!(
            h(tombstone(
                5,
                TombstoneReason::ConfigError,
                "op-2",
                "wrong scaling"
            )),
            base
        );
        assert_ne!(
            h(tombstone(
                5,
                TombstoneReason::ConfigError,
                "op-1",
                "wrong offset"
            )),
            base
        );
    }

    #[test]
    fn hash_changes_with_every_check_result_and_data_gap_field() {
        let h = |r| hash_of(seq(9), PREV, r);
        let check = |subject, name: &str, outcome| Record::CheckResult {
            subject: rref(subject),
            check: CheckId::new(name).unwrap(),
            outcome,
        };
        let base = h(check(5, "range", CheckOutcome::Pass));
        assert_ne!(h(check(6, "range", CheckOutcome::Pass)), base);
        assert_ne!(h(check(5, "stuck", CheckOutcome::Pass)), base);
        assert_ne!(h(check(5, "range", CheckOutcome::Flagged)), base);

        let channel = reading().channel.id();
        let gap = |channel, cause, last, detected| {
            Record::DataGap(DataGap {
                channel,
                cause,
                last_seen: TimestampMs::new(last),
                detected_at: TimestampMs::new(detected),
            })
        };
        let mut other = reading().channel;
        other.address = ChannelAddress::new("other").unwrap();
        let base = h(gap(channel, GapCause::Disconnected, 100, 200));
        assert_ne!(h(gap(other.id(), GapCause::Disconnected, 100, 200)), base);
        assert_ne!(h(gap(channel, GapCause::Disconnected, 101, 200)), base);
        assert_ne!(h(gap(channel, GapCause::Disconnected, 100, 201)), base);
        for cause in [
            GapCause::Silence,
            GapCause::Overflow,
            GapCause::Downtime,
            GapCause::EncodeFailure,
        ] {
            assert_ne!(h(gap(channel, cause, 100, 200)), base);
        }
    }

    #[test]
    fn hash_changes_with_the_subject_log() {
        let check = |log: LogId| Record::CheckResult {
            subject: RecordRef { log, seq: seq(5) },
            check: CheckId::new("range").unwrap(),
            outcome: CheckOutcome::Pass,
        };
        let h = |r| hash_of(seq(9), PREV, r);
        let base = h(check(raw_log()));
        assert_ne!(h(check(LogId::derived(raw_log().edge))), base);
        assert_ne!(
            h(check(LogId::raw(EdgeId::new("pbg-salts-edge02").unwrap()))),
            base
        );
    }

    #[test]
    fn absent_source_fields_differ_from_every_present_value() {
        let id = |s: &str| Some(SourceMessageId::new(s).unwrap());
        let q = |class, native| Some(SourceQuality { class, native });
        let mut hashes = vec![raw_hash(|r| {
            r.source_id = None;
            r.source_quality = None;
        })];
        for source_id in [id("0"), id("m-1")] {
            hashes.push(raw_hash(|r| r.source_id = source_id));
        }
        for class in [
            QualityClass::Good,
            QualityClass::Uncertain,
            QualityClass::Bad,
        ] {
            for native in [None, Some(0), Some(0x8034_0000)] {
                hashes.push(raw_hash(|r| r.source_quality = q(class, native)));
            }
        }
        let distinct: std::collections::HashSet<_> = hashes.iter().collect();
        assert_eq!(distinct.len(), hashes.len(), "two encodings collided");
    }

    #[test]
    fn source_id_and_quality_cannot_be_shifted_into_each_other() {
        // An id present with no quality, against no id with a quality.
        let a = raw_hash(|r| {
            r.source_id = Some(SourceMessageId::new("1").unwrap());
            r.source_quality = None;
        });
        let b = raw_hash(|r| {
            r.source_id = None;
            r.source_quality = Some(SourceQuality {
                class: QualityClass::Good,
                native: None,
            });
        });
        assert_ne!(a, b);
    }

    #[test]
    fn late_changes_the_hash_and_its_fields_cannot_be_shifted() {
        let late = |operator: &str, reason: &str| {
            raw_hash(|r| {
                r.late = Some(LateDelivery::Operator {
                    operator: ActorId::new(operator).unwrap(),
                    reason: LateReason::new(reason).unwrap(),
                });
            })
        };
        assert_ne!(late("op-1", "outage"), raw_hash(|_| {}));
        assert_ne!(late("op-1", "outage"), late("op-2", "outage"));
        assert_ne!(late("op-1", "outage"), late("op-1", "backfill"));
        assert_ne!(late("ab", "c"), late("a", "bc"));
    }

    #[test]
    fn backfill_late_is_distinct_and_names_its_gap() {
        let gap = |seq| RecordRef {
            log: LogId::raw(EdgeId::new("pbg-salts-edge01").unwrap()),
            seq: SeqId::new(seq).unwrap(),
        };
        let backfill = |seq| raw_hash(|r| r.late = Some(LateDelivery::Backfill { gap: gap(seq) }));
        assert_ne!(backfill(2), raw_hash(|_| {}));
        assert_ne!(backfill(2), backfill(3));
        let operator = raw_hash(|r| {
            r.late = Some(LateDelivery::Operator {
                operator: ActorId::new("op-1").unwrap(),
                reason: LateReason::new("outage").unwrap(),
            });
        });
        assert_ne!(backfill(2), operator);
    }

    #[test]
    fn gap_recovery_round_trips_and_every_field_counts() {
        use crate::gap_recovery::{
            ConflictExample, DedupeSummary, GapRecovery, NotRecoverableReason, PartialReason,
            RecoveredValues, RecoveryOutcome,
        };
        use std::num::NonZeroU64;
        let gap = RecordRef {
            log: LogId::raw(EdgeId::new("pbg-salts-edge01").unwrap()),
            seq: seq(2),
        };
        let values = |n| RecoveredValues {
            count: NonZeroU64::new(n).unwrap(),
            first_origin: TimestampMs::new(10),
            last_origin: TimestampMs::new(20),
        };
        let recovery = |recovered, outcome| {
            Record::GapRecovery(GapRecovery {
                gap: gap.clone(),
                recovered,
                outcome,
                dedupe: None,
            })
        };
        let example = |stored: u8, recovered_origin| ConflictExample {
            channel: crate::channel::ChannelId::from_hash(Hash32::from_bytes([7; 32])),
            encoding: crate::channel::PayloadEncoding::F32Be,
            stored_origin: TimestampMs::new(15),
            stored: vec![stored].into(),
            recovered_origin: TimestampMs::new(recovered_origin),
            recovered: vec![2].into(),
        };
        let deduped = |dedupe| {
            Record::GapRecovery(GapRecovery {
                gap: gap.clone(),
                recovered: Some(values(1)),
                outcome: RecoveryOutcome::Full,
                dedupe: Some(dedupe),
            })
        };
        let summary = |skew_duplicates, conflicts: &[(u8, i64)]| {
            let mut s = DedupeSummary {
                skew_duplicates,
                conflicts: None,
            };
            for &(stored, origin) in conflicts {
                s.note_conflict(|| example(stored, origin));
            }
            s
        };
        let variants = [
            recovery(None, RecoveryOutcome::Full),
            recovery(Some(values(1)), RecoveryOutcome::Full),
            recovery(Some(values(2)), RecoveryOutcome::Full),
            recovery(
                Some(values(1)),
                RecoveryOutcome::Partial(PartialReason::CutShort),
            ),
            recovery(
                Some(values(1)),
                RecoveryOutcome::Partial(PartialReason::Failed),
            ),
            recovery(
                None,
                RecoveryOutcome::NotRecoverable(NotRecoverableReason::NoHistory),
            ),
            recovery(
                None,
                RecoveryOutcome::NotRecoverable(NotRecoverableReason::TooOld),
            ),
            deduped(summary(0, &[])),
            deduped(summary(1, &[])),
            deduped(summary(0, &[(1, 15)])),
            deduped(summary(0, &[(1, 15), (3, 16)])),
            deduped(summary(0, &[(3, 15)])),
            deduped(summary(0, &[(1, 16)])),
        ];
        let hashes: Vec<_> = variants
            .iter()
            .map(|r| hash_of(seq(3), PREV, r.clone()))
            .collect();
        for (i, a) in hashes.iter().enumerate() {
            for b in &hashes[i + 1..] {
                assert_ne!(a, b);
            }
        }
        for record in variants {
            let sealed = Envelope::seal(seq(3), PREV, record);
            assert_eq!(Envelope::decode(&sealed.to_bytes()).unwrap(), sealed);
        }
    }

    #[test]
    fn t_origin_none_differs_from_some_zero() {
        assert_ne!(
            raw_hash(|r| r.t_origin = None),
            raw_hash(|r| r.t_origin = Some(TimestampMs::new(0)))
        );
    }

    #[test]
    fn device_and_address_cannot_be_shifted() {
        let shifted = |device: &str, address: &str| {
            raw_hash(|r| {
                r.channel.device = DeviceId::new(device).unwrap();
                r.channel.address = ChannelAddress::new(address).unwrap();
            })
        };
        assert_ne!(shifted("ab", "c"), shifted("a", "bc"));
    }

    #[test]
    fn empty_payload_has_its_own_hash() {
        assert_ne!(
            raw_hash(|r| r.payload = Payload::default()),
            raw_hash(|_| {})
        );
    }

    #[test]
    fn same_record_kind_with_different_data_never_collides_across_kinds() {
        let gap = Record::DataGap(DataGap {
            channel: reading().channel.id(),
            cause: GapCause::Disconnected,
            last_seen: TimestampMs::new(0),
            detected_at: TimestampMs::new(0),
        });
        let check = Record::CheckResult {
            subject: rref(1),
            check: CheckId::new("range").unwrap(),
            outcome: CheckOutcome::Pass,
        };
        assert_ne!(
            hash_of(SeqId::FIRST, PREV, gap),
            hash_of(SeqId::FIRST, PREV, check)
        );
    }

    #[test]
    fn stored_len_matches_to_bytes() {
        for record in [
            Record::RawPayload(reading()),
            Record::RawPayload(RawReading {
                t_origin: None,
                source_id: None,
                source_quality: None,
                ..reading()
            }),
        ] {
            let env = Envelope::seal(seq(1), PREV, record.clone());
            assert_eq!(Envelope::stored_len(&record), env.to_bytes().len());
        }
    }

    #[test]
    fn from_parts_accepts_matching_hash() {
        let sealed = Envelope::seal(SeqId::FIRST, PREV, Record::RawPayload(reading()));
        let rebuilt = Envelope::from_parts(
            SeqId::FIRST,
            PREV,
            Record::RawPayload(reading()),
            *sealed.hash(),
        );
        assert_eq!(rebuilt, Ok(sealed));
    }

    #[test]
    fn from_parts_rejects_tampered_contents() {
        let sealed = Envelope::seal(SeqId::FIRST, PREV, Record::RawPayload(reading()));
        let mut tampered = reading();
        tampered.payload = Payload::from(vec![0x42, 0x20, 0x00, 0x00]);
        let result = Envelope::from_parts(
            SeqId::FIRST,
            PREV,
            Record::RawPayload(tampered),
            *sealed.hash(),
        );
        match result {
            Err(EnvelopeError::HashMismatch {
                id,
                stored,
                computed,
            }) => {
                assert_eq!(id, SeqId::FIRST);
                assert_eq!(&stored, sealed.hash());
                assert_ne!(computed, stored);
            }
            other => panic!("expected HashMismatch, got {other:?}"),
        }
    }
}
