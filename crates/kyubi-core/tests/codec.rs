#![expect(
    clippy::unwrap_used,
    reason = "Fixture construction deliberately panics on invalid test data"
)]
//! Storage form of envelopes: `Envelope::to_bytes` and `Envelope::decode` (ADR 0003).

// Test-only file: fixtures are valid by construction.

use kyubi_core::testing::sample_log;
use kyubi_core::testing::strategies::{record, records};
use kyubi_core::{
    Chain, ChannelAddress, CheckId, CheckOutcome, DataGap, DecodeError, DeviceId, Envelope,
    EnvelopeError, GapCause, MonoNs, Payload, PayloadEncoding, RawReading, Record, RecordRef,
    RunId, SeqId, SourceChannel, TimestampMs, ValueError,
};
use proptest::prelude::*;
use proptest::sample::Index;

fn chain_of(records: Vec<Record>) -> Vec<Envelope> {
    let mut chain = Chain::new(sample_log());
    records
        .into_iter()
        .map(|r| chain.append(r).unwrap())
        .collect()
}

proptest! {
    #[test]
    fn decode_inverts_to_bytes(records in records(1)) {
        for envelope in chain_of(records) {
            prop_assert_eq!(Envelope::decode(&envelope.to_bytes()), Ok(envelope));
        }
    }

    #[test]
    fn every_strict_prefix_is_truncated(record in record()) {
        let bytes = Envelope::seal(SeqId::FIRST, sample_log().genesis(), record).to_bytes();
        for len in 0..bytes.len() {
            let result = Envelope::decode(&bytes[..len]);
            let is_truncated = matches!(result, Err(DecodeError::Truncated { .. }));
            prop_assert!(is_truncated, "prefix of {} bytes gave {:?}", len, result);
        }
    }

    #[test]
    fn trailing_bytes_are_rejected(record in record(), extra in proptest::collection::vec(any::<u8>(), 1..8)) {
        // Versioned site trailers make surplus bytes ambiguous with a malformed extension.
        // Both legacy and enrolled formats must refuse them, regardless of the diagnostic category.
        let legacy = Envelope::seal(SeqId::FIRST, sample_log().genesis(), record.clone());
        let enrolled = Envelope::seal_at_site(SeqId::FIRST, sample_log().genesis(), record, kyubi_core::EdgeId::new("plant-one").unwrap());
        for envelope in [legacy, enrolled] {
            let mut bytes = envelope.to_bytes();
            bytes.extend_from_slice(&extra);
            prop_assert!(Envelope::decode(&bytes).is_err());
        }
    }

    #[test]
    fn any_flipped_bit_is_rejected(record in record(), at in any::<Index>(), bit in 0u8..8) {
        let mut bytes = Envelope::seal(SeqId::FIRST, sample_log().genesis(), record).to_bytes();
        let i = at.index(bytes.len());
        bytes[i] ^= 1 << bit;
        prop_assert!(Envelope::decode(&bytes).is_err(), "flip at byte {} bit {} was accepted", i, bit);
    }

    #[test]
    fn arbitrary_bytes_never_panic(bytes in proptest::collection::vec(any::<u8>(), 0..256)) {
        let _ = Envelope::decode(&bytes);
    }
}

/// A check result with a known layout:
/// id (8) | prev_hash (32) | kind (1) |
/// subject: edge len (8) | edge | log kind (1) | seq (8) |
/// name len (8) | name | outcome (1) | hash (32).
fn check_result_bytes(name: &str) -> Vec<u8> {
    let record = Record::CheckResult {
        subject: RecordRef {
            log: sample_log(),
            seq: SeqId::FIRST,
        },
        check: CheckId::new(name).unwrap(),
        outcome: CheckOutcome::Pass,
    };
    Envelope::seal(SeqId::FIRST, sample_log().genesis(), record).to_bytes()
}

const EDGE: &str = "pbg-salts-edge01";
const KIND: usize = 40;
const SUBJECT_EDGE: usize = KIND + 1 + 8;
const SUBJECT_LOG_KIND: usize = SUBJECT_EDGE + EDGE.len();
const NAME_LEN: usize = SUBJECT_LOG_KIND + 1 + 8;
const NAME: usize = NAME_LEN + 8;

#[test]
fn layout_offsets_match_the_sample_log() {
    assert_eq!(sample_log().edge.as_str(), EDGE);
    let bytes = check_result_bytes("range");
    assert_eq!(&bytes[SUBJECT_EDGE..SUBJECT_LOG_KIND], EDGE.as_bytes());
    assert_eq!(&bytes[NAME..NAME + 5], b"range");
}

#[test]
fn unknown_log_kind_is_named() {
    let mut bytes = check_result_bytes("range");
    bytes[SUBJECT_LOG_KIND] = 255;
    assert_eq!(
        Envelope::decode(&bytes),
        Err(DecodeError::UnknownCode {
            field: "log kind",
            code: 255
        })
    );
}

#[test]
fn invalid_edge_id_in_a_reference_is_an_invalid_value() {
    let mut bytes = check_result_bytes("range");
    bytes[SUBJECT_EDGE] = b'P';
    assert!(matches!(
        Envelope::decode(&bytes),
        Err(DecodeError::InvalidValue(ValueError::InvalidEdgeId { .. }))
    ));
}

#[test]
fn unknown_record_kind_is_named() {
    let mut bytes = check_result_bytes("range");
    bytes[KIND] = 255;
    assert_eq!(
        Envelope::decode(&bytes),
        Err(DecodeError::UnknownCode {
            field: "record type",
            code: 255
        })
    );
}

#[test]
fn unknown_check_outcome_is_named() {
    let mut bytes = check_result_bytes("range");
    bytes[NAME + 5] = 0;
    assert_eq!(
        Envelope::decode(&bytes),
        Err(DecodeError::UnknownCode {
            field: "check outcome",
            code: 0
        })
    );
}

#[test]
fn zero_id_is_an_invalid_value() {
    let mut bytes = check_result_bytes("range");
    bytes[..8].fill(0);
    assert_eq!(
        Envelope::decode(&bytes),
        Err(DecodeError::InvalidValue(ValueError::ZeroSeqId))
    );
}

#[test]
fn empty_name_is_an_invalid_value() {
    let mut bytes = check_result_bytes("x");
    bytes[NAME_LEN..NAME].copy_from_slice(&0u64.to_be_bytes());
    bytes.remove(NAME);
    assert_eq!(
        Envelope::decode(&bytes),
        Err(DecodeError::InvalidValue(ValueError::EmptyText {
            kind: "check id"
        }))
    );
}

#[test]
fn invalid_utf8_is_rejected() {
    let mut bytes = check_result_bytes("ab");
    bytes[NAME] = 0xff;
    assert_eq!(
        Envelope::decode(&bytes),
        Err(DecodeError::InvalidUtf8 { offset: NAME_LEN })
    );
}

#[test]
fn huge_length_prefix_is_truncated_without_allocating() {
    let mut bytes = check_result_bytes("range");
    bytes[NAME_LEN..NAME].copy_from_slice(&u64::MAX.to_be_bytes());
    assert!(matches!(
        Envelope::decode(&bytes),
        Err(DecodeError::Truncated { .. })
    ));
}

#[test]
fn invalid_option_tag_is_rejected() {
    // With every optional field absent, the last option tag (late) is the byte before the hash.
    let record = Record::RawPayload(RawReading {
        channel: SourceChannel {
            device: DeviceId::new("d").unwrap(),
            adapter: "fixture-a".into(),
            address: ChannelAddress::new("a").unwrap(),
            encoding: PayloadEncoding::Bytes,
        },
        payload: Payload::default(),
        run: RunId::new(1),
        t_wall: TimestampMs::new(0),
        t_mono: MonoNs::new(0),
        t_origin: None,
        source_id: None,
        source_quality: None,
        late: None,
    });
    let mut bytes = Envelope::seal(SeqId::FIRST, sample_log().genesis(), record).to_bytes();
    let tag = bytes.len() - 32 - 1;
    bytes[tag] = 3;
    assert_eq!(
        Envelope::decode(&bytes),
        Err(DecodeError::InvalidOptionTag {
            offset: tag,
            tag: 3
        })
    );
}

#[test]
fn wrong_hash_goes_through_from_parts() {
    let mut bytes = check_result_bytes("range");
    let last = bytes.len() - 1;
    bytes[last] ^= 1;
    assert!(matches!(
        Envelope::decode(&bytes),
        Err(DecodeError::Hash(EnvelopeError::HashMismatch { .. }))
    ));
}

/// A raw payload ending in: id tag, id, quality tag, class, native tag,
/// native (u32), late tag (absent), hash.
fn raw_with_source_fields() -> Vec<u8> {
    let record = Record::RawPayload(RawReading {
        channel: SourceChannel {
            device: DeviceId::new("d").unwrap(),
            adapter: "fixture-a".into(),
            address: ChannelAddress::new("a").unwrap(),
            encoding: PayloadEncoding::F32Be,
        },
        payload: Payload::default(),
        run: RunId::new(1),
        t_wall: TimestampMs::new(0),
        t_mono: MonoNs::new(0),
        t_origin: None,
        source_id: Some(kyubi_core::SourceMessageId::new("msg-1").unwrap()),
        source_quality: Some(kyubi_core::SourceQuality {
            class: kyubi_core::QualityClass::Bad,
            native: Some(0x8034_0000),
        }),
        late: None,
    });
    Envelope::seal(SeqId::FIRST, sample_log().genesis(), record).to_bytes()
}

#[test]
fn unknown_gap_cause_is_named() {
    let gap = Record::DataGap(DataGap {
        channel: SourceChannel {
            device: DeviceId::new("d").unwrap(),
            adapter: "fixture-a".into(),
            address: ChannelAddress::new("a").unwrap(),
            encoding: PayloadEncoding::F64Be,
        }
        .id(),
        cause: GapCause::Overflow,
        last_seen: TimestampMs::new(0),
        detected_at: TimestampMs::new(0),
        lost: None,
    });
    let mut bytes = Envelope::seal(SeqId::FIRST, sample_log().genesis(), gap).to_bytes();
    // id, prev_hash, record kind, channel id, then the cause.
    let cause = 8 + 32 + 1 + 32;
    assert_eq!(bytes[cause], 3);
    bytes[cause] = 255;
    assert_eq!(
        Envelope::decode(&bytes),
        Err(DecodeError::UnknownCode {
            field: "gap cause",
            code: 255
        })
    );
}

#[test]
fn unknown_quality_class_is_named() {
    let mut bytes = raw_with_source_fields();
    let class = bytes.len() - 32 - 1 - 4 - 1 - 1;
    assert_eq!(bytes[class], 3);
    bytes[class] = 9;
    assert_eq!(
        Envelope::decode(&bytes),
        Err(DecodeError::UnknownCode {
            field: "quality class",
            code: 9
        })
    );
}

#[test]
fn a_non_printable_source_id_is_an_invalid_value() {
    let mut bytes = raw_with_source_fields();
    let last_id_byte = bytes.len() - 32 - 1 - 4 - 1 - 1 - 1 - 1;
    assert_eq!(bytes[last_id_byte], b'1');
    bytes[last_id_byte] = b' ';
    assert!(matches!(
        Envelope::decode(&bytes),
        Err(DecodeError::InvalidValue(
            ValueError::InvalidSourceMessageId { .. }
        ))
    ));
}
