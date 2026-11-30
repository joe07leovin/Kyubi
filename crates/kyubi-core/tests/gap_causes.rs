//! Gap causes (hole 57): a `DiskLow` gap keeps its counted loss through the log's encoding while
//! every older cause encodes as before; codes are fixed. Their display text is
//! kyubi-presentation's.
#![allow(clippy::unwrap_used, missing_docs)]
use kyubi_core::testing::sample_log;
use kyubi_core::{
    ChannelAddress, DataGap, DeviceId, Envelope, GapCause, Lost, PayloadEncoding, Record, SeqId,
    SourceChannel, TimestampMs,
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

/// A DiskLow gap without its count would seal a loss of nothing: refused.
#[test]
#[cfg(debug_assertions)]
#[should_panic(expected = "a gap carries a count exactly when it is a DiskLow gap")]
fn a_disk_low_gap_without_its_count_is_refused() {
    let _ = gap(GapCause::DiskLow, None).to_bytes();
}

/// A count on any other cause would vanish from the log: refused.
#[test]
#[cfg(debug_assertions)]
#[should_panic(expected = "a gap carries a count exactly when it is a DiskLow gap")]
fn a_count_on_another_cause_is_refused() {
    let lost = Lost {
        values: 1,
        first: TimestampMs::new(11),
        last: TimestampMs::new(11),
    };
    let _ = gap(GapCause::Overflow, Some(lost)).to_bytes();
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
