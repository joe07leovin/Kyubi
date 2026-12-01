//! Frozen independent source epoch vectors; old formats remain unchanged.
use kyubi_core::source_lifecycle::{
    SourceHistory, SourceLifecycle, SourceTransition, source_origin,
};
use kyubi_core::{
    ActorId, Chain, DataGap, DeviceId, Envelope, GapCause, Hash32, LogId, Lost, Record, RecordRef,
    RecordType, SeqId, TimestampMs,
};
#[test]
fn origin_epoch_history_and_gap_encodings_match_independent_python() {
    let log = LogId::raw(kyubi_core::EdgeId::new("pbg-salts-edge01").unwrap());
    let reference = |n| RecordRef {
        log: log.clone(),
        seq: SeqId::new(n).unwrap(),
    };
    let a = source_origin("fixture-a", "opc.tcp://127.0.0.1:50000");
    let b = source_origin("fixture-a", "opc.tcp://127.0.0.1:50001");
    // Stored source-epoch hashes are independent of the package RPC version.
    let fixtures = include_str!("../fixtures/source-v1.txt");
    let get = |name: String| {
        fixtures
            .lines()
            .find_map(|l| {
                l.split_once(' ')
                    .filter(|(key, _)| *key == name)
                    .map(|(_, value)| value)
            })
            .unwrap()
    };
    assert_eq!(a.to_string(), get("source_origin_a".into()));
    assert_ne!(a, source_origin("fixture-b", "opc.tcp://127.0.0.1:50000"));
    let items = [
        (a, 0x55, SourceHistory::Legacy, SourceTransition::Opened),
        (
            a,
            0x55,
            SourceHistory::Legacy,
            SourceTransition::Closed(reference(1)),
        ),
        (b, 0x66, SourceHistory::ThisEpoch, SourceTransition::Opened),
        (
            b,
            0x66,
            SourceHistory::ThisEpoch,
            SourceTransition::Failed(reference(3)),
        ),
        (
            b,
            0x77,
            SourceHistory::Since(reference(3)),
            SourceTransition::Opened,
        ),
    ];
    let mut chain = Chain::new(log);
    for (index, record) in items
        .into_iter()
        .enumerate()
        .map(|(index, (origin, selected, history, transition))| {
            let event = SourceLifecycle {
                by: ActorId::new("run").unwrap(),
                device: DeviceId::new("opc-plc").unwrap(),
                origin,
                selected: Hash32::from_bytes([selected; 32]),
                history,
                at: TimestampMs::new(f::ISSUED + index as i64 + 1),
                transition,
            };
            event.validate().unwrap();
            (index, Record::SourceLifecycle(event))
        })
        .chain(std::iter::once((
            5,
            Record::DataGap(DataGap {
                channel: f::target().id(),
                cause: GapCause::Reconfiguration,
                last_seen: TimestampMs::new(f::ISSUED + 5),
                detected_at: TimestampMs::new(f::ISSUED + 6),
                lost: None,
            }),
        )))
    {
        let envelope = chain.append(record).unwrap();
        assert_eq!(
            envelope.hash().to_string(),
            get(format!("source_env{}", index + 1))
        );
        let bytes: Vec<_> = get(format!("source_stored{}", index + 1))
            .as_bytes()
            .as_chunks::<2>()
            .0
            .iter()
            .map(|p| u8::from_str_radix(std::str::from_utf8(p).unwrap(), 16).unwrap())
            .collect();
        assert_eq!(envelope.to_bytes(), bytes);
        assert_eq!(Envelope::decode(&bytes).unwrap(), envelope);
    }
}

/// ADR 0002 amendment 16: a DiskLow gap keeps its count in record type 2, an Overflow gap that
/// counted what it dropped seals it as type 66; both read back with the count.
#[test]
fn counted_gaps_match_independent_python() {
    let fixtures = include_str!("../fixtures/kat-v1.txt");
    let get = |name: String| {
        fixtures
            .lines()
            .find_map(|l| l.strip_prefix(&format!("{name} ")))
            .unwrap()
    };
    let at = |offset| TimestampMs::new(f::ISSUED + offset);
    let gap = |cause, values, first, last| DataGap {
        channel: f::target().id(),
        cause,
        last_seen: at(10),
        detected_at: at(20),
        lost: Some(Lost {
            values,
            first: at(first),
            last: at(last),
        }),
    };
    let mut chain = Chain::new(LogId::raw(
        kyubi_core::EdgeId::new("pbg-salts-edge01").unwrap(),
    ));
    let gaps = [
        (gap(GapCause::DiskLow, 3, 11, 19), RecordType::DataGap),
        (
            gap(GapCause::Overflow, 5, 12, 18),
            RecordType::DataGapCounted,
        ),
    ];
    for (number, (gap, kind)) in (1..).zip(gaps) {
        let envelope = chain.append(Record::DataGap(gap)).unwrap();
        assert_eq!(envelope.record().kind(), kind);
        assert_eq!(
            envelope.hash().to_string(),
            get(format!("counted_env{number}"))
        );
        let bytes: Vec<_> = get(format!("counted_stored{number}"))
            .as_bytes()
            .as_chunks::<2>()
            .0
            .iter()
            .map(|p| u8::from_str_radix(std::str::from_utf8(p).unwrap(), 16).unwrap())
            .collect();
        assert_eq!(envelope.to_bytes(), bytes);
        assert_eq!(Envelope::decode(&bytes).unwrap(), envelope);
    }
}

#[test]
fn a_retryable_failed_record_roundtrips_without_closing_its_source_epoch() {
    let log = LogId::raw(kyubi_core::EdgeId::new("pbg-salts-edge01").unwrap());
    let mut chain = Chain::new(log);
    let record = Record::SourceLifecycle(SourceLifecycle {
        by: ActorId::new("host").unwrap(),
        device: DeviceId::new("device").unwrap(),
        origin: Hash32::from_bytes([1; 32]),
        selected: Hash32::from_bytes([2; 32]),
        history: SourceHistory::Legacy,
        at: TimestampMs::new(100),
        transition: SourceTransition::ReadFailed {
            next_try: TimestampMs::new(200),
        },
    });
    let envelope = chain.append(record).unwrap();
    assert_eq!(Envelope::decode(&envelope.to_bytes()).unwrap(), envelope);
    let Record::SourceLifecycle(event) = envelope.record() else {
        panic!("wrong record")
    };
    assert!(event.to_string().contains("Failed"));
}

/// The command fixtures' time and channel, written out here: the core's tests do not depend on
/// the crate that owns command records.
#[expect(
    clippy::unwrap_used,
    reason = "Fixture constants are valid by construction"
)]
mod f {
    use kyubi_core::{ChannelAddress, DeviceId, PayloadEncoding, SourceChannel};
    pub const ISSUED: i64 = 1_761_739_200_000;
    pub fn target() -> SourceChannel {
        SourceChannel {
            device: DeviceId::new("opc-plc").unwrap(),
            adapter: "fixture-a".into(),
            address: ChannelAddress::new(
                "nsu=http://microsoft.com/Opc/OpcPlc/ReferenceTest;s=Scalar_Static_Int16",
            )
            .unwrap(),
            encoding: PayloadEncoding::I16Be,
        }
    }
}
