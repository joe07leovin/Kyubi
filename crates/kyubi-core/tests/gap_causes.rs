//! Gap causes (hole 57): a `DiskLow` gap keeps its counted loss through the log's encoding while
//! every older cause encodes as before, and a count on another cause is sealed as
//! `DataGapCounted`; codes are fixed. Their display text is
//! kyubi-presentation's.
#![allow(clippy::unwrap_used, missing_docs)]
use kyubi_core::testing::sample_log;
use kyubi_core::{
    Chain, ChannelAddress, DataGap, DeviceId, Envelope, GapCause, Lost, PayloadEncoding, Record,
    RecordType, SeqId, SourceChannel, TimestampMs, ValueError,
};

#[test]
fn a_disk_low_gap_keeps_its_count_and_span_and_other_gaps_encode_as_before() {
    let mut gap = DataGap {
        channel: SourceChannel {
            device: DeviceId::new("d").unwrap(),
            adapter: "fixture-a".into(),
            address: ChannelAddress::new("a").unwrap(),
            encoding: PayloadEncoding::F64Be,
        }
        .id(),
        cause: GapCause::Overflow,
        last_seen: TimestampMs::new(10),
        detected_at: TimestampMs::new(20),
        lost: None,
    };
    let seal = |gap: &DataGap| {
        Envelope::seal(
            SeqId::FIRST,
            sample_log().genesis(),
            Record::DataGap(gap.clone()),
        )
        .to_bytes()
    };
    let before = seal(&gap);
    // id, prev hash, kind, channel, cause, last seen, detected at, the record hash: no more.
    assert_eq!(before.len(), 8 + 32 + 1 + 32 + 1 + 8 + 8 + 32);
    assert_eq!(
        Envelope::decode(&before).unwrap().record(),
        &Record::DataGap(gap.clone())
    );
    gap.cause = GapCause::DiskLow;
    gap.lost = Some(Lost {
        values: 41,
        first: TimestampMs::new(11),
        last: TimestampMs::new(19),
    });
    let bytes = seal(&gap);
    assert_eq!(bytes.len(), before.len() + 8 + 8 + 8);
    assert_eq!(
        Envelope::decode(&bytes).unwrap().record(),
        &Record::DataGap(gap)
    );
}

fn gap(cause: GapCause, lost: Option<Lost>) -> Record {
    Record::DataGap(DataGap {
        channel: SourceChannel {
            device: DeviceId::new("d").unwrap(),
            adapter: "fixture-a".into(),
            address: ChannelAddress::new("a").unwrap(),
            encoding: PayloadEncoding::F64Be,
        }
        .id(),
        cause,
        last_seen: TimestampMs::new(10),
        detected_at: TimestampMs::new(20),
        lost,
    })
}

fn lost() -> Lost {
    Lost {
        values: 1,
        first: TimestampMs::new(11),
        last: TimestampMs::new(11),
    }
}

/// A DiskLow gap without its count would seal a loss of nothing: every sealed path refuses it
/// with a typed error, in release builds too, and nothing is sealed.
#[test]
fn a_disk_low_gap_without_its_count_is_refused() {
    let refused = ValueError::RefusedByOwner {
        kind: "DataGap".into(),
        reason: "a DiskLow gap carries its count".into(),
    };
    let uncounted = gap(GapCause::DiskLow, None);
    assert_eq!(uncounted.check(), Err(refused.clone()));
    let mut chain = Chain::new(sample_log());
    assert_eq!(chain.append(uncounted), Err(refused));
    assert_eq!(chain.head(), None);
    let Record::DataGap(value) = gap(GapCause::DiskLow, None) else {
        unreachable!()
    };
    assert!(Record::of(&value).is_err());
    // The same gap with its count, and a gap of another cause without one, are sealed.
    chain.append(gap(GapCause::DiskLow, Some(lost()))).unwrap();
    chain.append(gap(GapCause::Overflow, None)).unwrap();
}

/// A count on any other cause is sealed as `DataGapCounted` (code 66) and round-trips; a
/// code-66 record whose cause is DiskLow is a second encoding of one value: refused.
#[test]
fn a_count_on_another_cause_is_sealed_as_code_66_and_round_trips() {
    let counted = gap(GapCause::Overflow, Some(lost()));
    assert_eq!(counted.kind(), RecordType::DataGapCounted);
    assert_eq!(RecordType::DataGapCounted.code(), 66);
    let sealed = Chain::new(sample_log()).append(counted.clone()).unwrap();
    assert_eq!(
        Envelope::decode(&sealed.to_bytes()).unwrap().record(),
        &counted
    );
    let mut disk_low = gap(GapCause::DiskLow, Some(lost())).to_bytes();
    assert_eq!(disk_low[0], RecordType::DataGap.code());
    disk_low[0] = RecordType::DataGapCounted.code();
    assert!(Record::from_bytes(&disk_low).is_err());
}

#[test]
fn codes_are_fixed() {
    assert_eq!(
        [
            GapCause::Disconnected,
            GapCause::Silence,
            GapCause::Overflow,
            GapCause::Downtime,
            GapCause::EncodeFailure,
            GapCause::Reconfiguration,
            GapCause::DiskLow,
        ]
        .map(GapCause::code),
        [1, 2, 3, 4, 5, 6, 7]
    );
}

#[test]
fn from_code_inverts_code() {
    for code in 0..=u8::MAX {
        if let Some(c) = GapCause::from_code(code) {
            assert_eq!(c.code(), code);
        }
    }
    assert_eq!((1..=7).filter_map(GapCause::from_code).count(), 7);
    assert_eq!(GapCause::from_code(0), None);
    assert_eq!(GapCause::from_code(8), None);
}

#[test]
fn only_encode_failure_is_not_recoverable() {
    for code in 1..=7 {
        let cause = GapCause::from_code(code).unwrap();
        assert_eq!(cause.is_recoverable(), cause != GapCause::EncodeFailure);
    }
}
