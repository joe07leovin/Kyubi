//! Gap causes (hole 57): every cause is a row of `config/kinds.toml`, and a `DiskLow` gap keeps
//! its counted loss through the log's encoding while every older cause encodes as before.
#![allow(clippy::unwrap_used, missing_docs)]
use kyubi_core::testing::sample_log;
use kyubi_core::{
    ChannelAddress, DataGap, DeviceId, Envelope, GapCause, Lost, PayloadEncoding, Record, SeqId,
    SourceChannel, TimestampMs,
};

#[test]
fn every_cause_is_listed_in_the_kinds_table_and_every_row_is_a_cause() {
    let listed: Vec<u8> = kyubi_core::kinds::GAP_CAUSES.iter().map(|r| r.0).collect();
    let known: Vec<u8> = (0..=u8::MAX)
        .filter_map(GapCause::from_code)
        .map(GapCause::code)
        .collect();
    assert_eq!(listed, known);
    for code in known {
        let cause = GapCause::from_code(code).unwrap();
        let (name, word) = cause.names();
        assert!(!name.is_empty() && !word.is_empty());
    }
    assert_eq!(GapCause::DiskLow.names(), ("diskLow", "disk low"));
}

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
