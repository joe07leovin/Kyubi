#![expect(
    clippy::unwrap_used,
    reason = "Fixture construction deliberately panics on invalid test data"
)]
//! Open records: the core seals and verifies bytes, a kind it does not read is kept and copied
//! unchanged, and only a kind's owner opens its body.

use kyubi_core::{
    DecodeError, EdgeId, Encoder, Envelope, Kind, LogId, Record, RecordKind, SeqId,
    kinds::{
        NAMED, NAMED_MAX_BYTES, SITE,
        table::{Row, check},
    },
    verify,
};

/// The envelope hash domain, written out independently of the crate (ADR 0003).
const TAG: &[u8] = b"\x73elvedge.envelope.v1";

fn log() -> LogId {
    LogId::raw(EdgeId::new("pbg-salts-edge01").unwrap())
}

fn unhex(text: &str) -> Vec<u8> {
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
        .collect()
}

/// A frame sealed by hand: `id ‖ prev ‖ kind bytes ‖ body ‖ SHA-256(TAG ‖ all of that)`.
fn frame(id: u64, prev: &kyubi_core::Hash32, kind: &[u8], body: &[u8]) -> Vec<u8> {
    let mut enc = Encoder::default();
    enc.u64(id).hash(prev).raw(kind).raw(body);
    let mut bytes = enc.into_bytes();
    let mut hashed = Encoder::new(TAG);
    hashed.raw(&bytes);
    bytes.extend_from_slice(hashed.finish().as_bytes());
    bytes
}

#[test]
fn a_log_sealed_before_open_records_verifies_without_opening_kinds_the_core_does_not_own() {
    let text = include_str!("../fixtures/log-before-open-records.txt");
    let mut envelopes = Vec::new();
    let mut unopened = 0;
    for line in text.lines() {
        let (hex, _) = line.split_once('\t').unwrap();
        let bytes = unhex(hex);
        let envelope = Envelope::decode_old(&bytes, &[]).unwrap();
        assert_eq!(
            envelope.to_bytes(),
            bytes,
            "re-encoding changed a stored frame"
        );
        assert_eq!(envelope.stored_size(), bytes.len());
        assert_eq!(Envelope::kind_of(&bytes).unwrap(), envelope.kind());
        if envelope.kind().record_type().is_none() {
            let Record::Unknown(kept) = envelope.record() else {
                panic!("a kind the core does not own must stay unopened")
            };
            assert!(bytes.windows(kept.body().len()).any(|w| w == kept.body()));
            unopened += 1;
        }
        envelopes.push(envelope);
    }
    assert_eq!(envelopes.len(), 240);
    assert!(
        unopened > 0,
        "the fixture holds kinds the core does not own"
    );
    assert!(envelopes.iter().any(|e| e.assigned_site().is_some()));
    verify(&log(), &envelopes).unwrap();
}

#[test]
fn a_site_is_sealed_in_the_header_and_the_body_ends_at_the_hash() {
    let record = Record::Tombstone {
        subject: kyubi_core::RecordRef {
            log: log(),
            seq: SeqId::FIRST,
        },
        reason: kyubi_core::TombstoneReason::TestData,
        actor: kyubi_core::ActorId::new("op").unwrap(),
        note: "n".into(),
    };
    let site = EdgeId::new("plant-one").unwrap();
    let envelope = Envelope::seal_at_site(SeqId::FIRST, log().genesis(), record.clone(), site);
    let bytes = envelope.to_bytes();
    assert_eq!(bytes[40], SITE);
    assert_eq!(bytes.len(), envelope.stored_size());
    assert_eq!(Envelope::decode(&bytes).unwrap(), envelope);
    let plain = Envelope::seal(SeqId::FIRST, log().genesis(), record).to_bytes();
    assert_eq!(
        &bytes[bytes.len() - 32 - (plain.len() - 72)..bytes.len() - 32],
        &plain[40..plain.len() - 32]
    );
}

#[test]
fn a_kind_not_installed_is_verified_kept_and_exported_unchanged() {
    let first = Envelope::seal(SeqId::FIRST, log().genesis(), tombstone());
    let unknown = frame(2, first.hash(), &[200], b"opaque body bytes");
    let envelope = Envelope::decode(&unknown).unwrap();
    assert_eq!(envelope.kind(), Kind::Code(200));
    assert_eq!(
        envelope.kind().describe(),
        "unknown kind 200 (not installed)"
    );
    let Record::Unknown(kept) = envelope.record() else {
        panic!("an unread kind must stay unopened")
    };
    assert_eq!(kept.body(), b"opaque body bytes");
    assert_eq!(envelope.to_bytes(), unknown);
    let third = Envelope::seal(SeqId::new(3).unwrap(), *envelope.hash(), tombstone());
    verify(&log(), [&first, &envelope, &third]).unwrap();
    assert!(envelope.open::<Probe>().is_none());
}

#[test]
fn a_named_kind_is_opened_only_by_its_owner() {
    let probe = Probe(41);
    let record = Record::of(&probe).unwrap();
    let envelope = Envelope::seal(SeqId::FIRST, log().genesis(), record);
    assert_eq!(envelope.kind().code(), NAMED);
    assert_eq!(envelope.kind().describe(), "vendor.probe v2");
    let back = Envelope::decode(&envelope.to_bytes()).unwrap();
    assert_eq!(back.open::<Probe>().unwrap().unwrap(), probe);
    verify(&log(), [&back]).unwrap();
}

#[test]
fn a_body_that_lies_about_its_length_is_refused_and_the_log_verifies_up_to_it() {
    let first = Envelope::seal(SeqId::FIRST, log().genesis(), tombstone());
    let mut lying = Envelope::seal(SeqId::new(2).unwrap(), *first.hash(), tombstone()).to_bytes();
    // The subject's edge text length, right after the kind byte, now claims more than is there.
    lying[41..49].copy_from_slice(&u64::MAX.to_be_bytes());
    assert!(matches!(
        Envelope::decode(&lying),
        Err(DecodeError::Truncated { .. })
    ));
    verify(&log(), [&first]).unwrap();
}

#[test]
fn an_oversized_kind_name_is_refused_at_the_limit_before_it_is_read() {
    let mut kind = Encoder::default();
    kind.u8(NAMED).u64(NAMED_MAX_BYTES as u64 + 1);
    let bytes = frame(1, &log().genesis(), &kind.into_bytes(), b"");
    assert_eq!(
        Envelope::decode(&bytes),
        Err(DecodeError::Oversized {
            field: "kind name",
            limit: NAMED_MAX_BYTES
        })
    );
    assert!(kyubi_core::NamedKind::new("x".repeat(NAMED_MAX_BYTES + 1), 1).is_err());
    assert!(kyubi_core::NamedKind::new("x".repeat(NAMED_MAX_BYTES), 1).is_ok());
}

#[test]
fn a_code_collision_in_the_kinds_table_is_refused_at_load() {
    let row = |code, name| Row {
        code,
        name,
        owner: "kyubi-core",
    };
    let frame = [SITE, NAMED];
    assert!(check(&[row(1, "A"), row(2, "B")], frame).is_ok());
    assert!(check(&[row(1, "A"), row(1, "B")], frame).is_err());
    assert!(check(&[row(1, "A"), row(2, "A")], frame).is_err());
    assert!(check(&[row(NAMED, "A")], frame).is_err());
    assert!(check(&[row(SITE, "A")], frame).is_err());
    assert!(check(&[row(1, "A")], [9, 9]).is_err());
}

fn tombstone() -> Record {
    Record::Tombstone {
        subject: kyubi_core::RecordRef {
            log: log(),
            seq: SeqId::FIRST,
        },
        reason: kyubi_core::TombstoneReason::TestData,
        actor: kyubi_core::ActorId::new("op").unwrap(),
        note: String::new(),
    }
}

/// A kind owned by this test, as a package would own one: named, versioned, its own codec.
#[derive(Debug, PartialEq, Eq)]
struct Probe(u64);

impl RecordKind for Probe {
    const NAMES: &'static [&'static str] = &["vendor.probe"];
    const VERSION: u32 = 2;
    fn encode_body(&self, enc: &mut Encoder) {
        enc.u64(self.0);
    }
    fn decode_body(
        _: &str,
        version: u32,
        dec: &mut kyubi_core::Decoder<'_>,
    ) -> Result<Self, DecodeError> {
        if version != 2 {
            return Err(DecodeError::UnknownCode {
                field: "probe version",
                code: 0,
            });
        }
        dec.u64().map(Probe)
    }
}

/// A kind the core does not own, named as a listed rules kind: its body is never opened here.
#[derive(Debug, PartialEq, Eq)]
struct Listed(&'static str, u64);

impl RecordKind for Listed {
    const NAMES: &'static [&'static str] = &["Tick", "RuleDefinition", "vendor.note"];
    fn name(&self) -> &'static str {
        self.0
    }
    fn encode_body(&self, enc: &mut Encoder) {
        enc.u64(self.1);
    }
    fn decode_body(
        name: &str,
        _: u32,
        dec: &mut kyubi_core::Decoder<'_>,
    ) -> Result<Self, DecodeError> {
        let name = Self::NAMES
            .iter()
            .find(|n| **n == name)
            .copied()
            .unwrap_or("");
        dec.u64().map(|v| Listed(name, v))
    }
}

#[test]
fn log_membership_comes_from_the_kinds_table_without_opening_the_body() {
    use kyubi_core::{Chain, LogKind, ValueError};
    let edge = EdgeId::new("pbg-salts-edge01").unwrap();
    let log = |kind| LogId {
        edge: edge.clone(),
        kind,
    };
    let tick = Record::of(&Listed("Tick", 1)).unwrap();
    let definition = Record::of(&Listed("RuleDefinition", 2)).unwrap();
    let named = Record::of(&Listed("vendor.note", 3)).unwrap();
    assert!(
        matches!(tick, Record::Unknown(_)),
        "the core does not open rules bodies"
    );
    // A kind that names its log goes there and nowhere else.
    assert!(Chain::new(log(LogKind::Rules)).append(tick.clone()).is_ok());
    assert!(
        Chain::new(log(LogKind::Definitions))
            .append(definition.clone())
            .is_ok()
    );
    for (record, wrong) in [
        (&tick, LogKind::Raw),
        (&tick, LogKind::Definitions),
        (&definition, LogKind::Rules),
    ] {
        let refused = Chain::new(log(wrong)).append(record.clone()).unwrap_err();
        assert!(
            matches!(refused, ValueError::KindNotInLog { .. }),
            "{refused}"
        );
    }
    // A log some kind names takes only listed kinds: an unlisted kind is refused by its name.
    let refused = Chain::new(log(LogKind::Rules))
        .append(named.clone())
        .unwrap_err();
    assert_eq!(
        refused.to_string(),
        "vendor.note v1 records do not belong in the rules log"
    );
    // Logs no kind names take any kind, named ones included.
    assert!(Chain::new(log(LogKind::Raw)).append(named).is_ok());
}

#[test]
fn a_value_its_owner_refuses_is_never_sealed_and_the_reason_is_the_owners() {
    struct Picky;
    impl RecordKind for Picky {
        const NAMES: &'static [&'static str] = &["vendor.picky"];
        fn check(&self) -> Result<(), String> {
            Err("stored digest differs from its bytes".into())
        }
        fn encode_body(&self, _: &mut Encoder) {}
        fn decode_body(
            _: &str,
            _: u32,
            _: &mut kyubi_core::Decoder<'_>,
        ) -> Result<Self, DecodeError> {
            Ok(Picky)
        }
    }
    let refused = Record::of(&Picky).unwrap_err();
    assert_eq!(
        refused,
        DecodeError::InvalidValue(kyubi_core::ValueError::RefusedByOwner {
            kind: "vendor.picky".into(),
            reason: "stored digest differs from its bytes".into(),
        })
    );
}
