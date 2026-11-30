#![expect(
    clippy::unwrap_used,
    reason = "Fixture construction deliberately panics on invalid test data"
)]
//! Known-answer tests that freeze canonical encoding v1 (ADR 0002) and the
//! envelope storage form (ADR 0003).
//!
//! The expected values were computed by an independent implementation of the
//! spec (`tools/kat/kat.py`), not by this crate. They were regenerated before
//! any real data existed, once for each amendment of ADR 0002: 1 (genesis
//! bound to the log, `RecordRef` subjects), 2 (`source_id` and
//! `source_quality`), 3 (gap cause, `late`, new payload encodings) and 4
//! (domain tags renamed with the project to `kyubi.*`). Amendment 6
//! (late backfill, `GapRecovery`) only adds fixtures 7 to 9: 1 to 6 are
//! unchanged. Amendment 8 (`GapRecovery` with its dedupe summary, type 8) only adds
//! fixture 10. They
//! are frozen from the first real data onwards: if one of these fails, the
//! hash input changed, which breaks every existing log and needs a new
//! encoding version, not an updated constant.

// Test-only file: fixture helpers may panic on invalid constants.

use std::num::NonZeroU64;

use kyubi_core::{
    ActorId, ChannelAddress, CheckId, CheckOutcome, DataGap, DeviceId, EdgeId, Envelope, GapCause,
    Hash32, LateDelivery, LateReason, LogId, MonoNs, Payload, PayloadEncoding, QualityClass,
    RawReading, Record, RecordRef, RunId, SeqId, SourceChannel, SourceMessageId, SourceQuality,
    TimestampMs, TombstoneReason, verify,
};
use kyubi_history_contract::{
    ConflictExample, Conflicts, DedupeSummary, GapRecovery, NotRecoverableReason, PartialReason,
    RecoveredValues, RecoveryOutcome,
};

fn edge() -> EdgeId {
    EdgeId::new("pbg-salts-edge01").unwrap()
}

fn channel() -> SourceChannel {
    SourceChannel {
        device: DeviceId::new("plc-salts-01").unwrap(),
        adapter: "fixture-a".into(),
        address: ChannelAddress::new("ns=2;s=Tank1.Level").unwrap(),
        encoding: PayloadEncoding::F32Be,
    }
}

fn hex(s: &str) -> Hash32 {
    s.parse().unwrap()
}

#[test]
fn genesis_v1() {
    assert_eq!(
        LogId::raw(edge()).genesis(),
        hex("ace545b10fdc2f331a10b5fe0ba80adc28e9817c7df1a1d9555691042022f2c4")
    );
    assert_eq!(
        LogId::derived(edge()).genesis(),
        hex("ca2553fd781794a68397a4d1053824a142e8edeb96e9fe312841b8a0732931cb")
    );
}

#[test]
fn channel_id_v1() {
    assert_eq!(
        *channel().id().as_hash(),
        hex("a9a10bcd2dd4203bdf6568938b9951ca9f243d1369693fd4eb32d1739ec32782")
    );
}

/// One envelope of each record kind, chained in `pbg-salts-edge01/raw`:
/// raw payload (with both source fields), data gap, check result, tombstone,
/// then a raw payload with every optional field absent, then a late raw
/// payload in `F64Be`.
///
/// Amendment 6 appends three: a raw payload backfilled for gap 2, then two
/// gap recoveries closing it (`Partial` with values, `NotRecoverable` with none).
fn fixtures() -> [Envelope; 10] {
    let raw = Envelope::seal(
        SeqId::FIRST,
        LogId::raw(edge()).genesis(),
        Record::RawPayload(RawReading {
            channel: channel(),
            payload: Payload::from(vec![0x41, 0x20, 0x00, 0x00]),
            run: RunId::new(3),
            t_wall: TimestampMs::new(1_761_739_200_000),
            t_mono: MonoNs::new(5_000_000),
            t_origin: Some(TimestampMs::new(1_761_739_199_990)),
            source_id: Some(SourceMessageId::new("018f6b2e-7c4a-7d1e-9a3b-5f2c1e0d4b6a").unwrap()),
            source_quality: Some(SourceQuality {
                class: QualityClass::Uncertain,
                native: Some(0x4089_0000),
            }),
            late: None,
        }),
    );
    let gap = Envelope::seal(
        SeqId::new(2).unwrap(),
        *raw.hash(),
        Record::DataGap(DataGap {
            channel: channel().id(),
            cause: GapCause::Disconnected,
            last_seen: TimestampMs::new(1_761_739_200_000),
            detected_at: TimestampMs::new(1_761_739_260_000),
            lost: None,
        }),
    );
    let check = Envelope::seal(
        SeqId::new(3).unwrap(),
        *gap.hash(),
        Record::CheckResult {
            subject: RecordRef {
                log: LogId::raw(edge()),
                seq: SeqId::FIRST,
            },
            check: CheckId::new("range").unwrap(),
            outcome: CheckOutcome::Flagged,
        },
    );
    let tombstone = Envelope::seal(
        SeqId::new(4).unwrap(),
        *check.hash(),
        Record::Tombstone {
            subject: RecordRef {
                log: LogId::derived(edge()),
                seq: SeqId::new(3).unwrap(),
            },
            reason: TombstoneReason::ConfigError,
            actor: ActorId::new("op-1").unwrap(),
            note: "wrong scaling".to_owned(),
        },
    );
    let absent = Envelope::seal(
        SeqId::new(5).unwrap(),
        *tombstone.hash(),
        Record::RawPayload(RawReading {
            channel: channel(),
            payload: Payload::from(vec![0x41, 0x24, 0x00, 0x00]),
            run: RunId::new(3),
            t_wall: TimestampMs::new(1_761_739_201_000),
            t_mono: MonoNs::new(6_000_000),
            t_origin: None,
            source_id: None,
            source_quality: None,
            late: None,
        }),
    );
    let late = Envelope::seal(
        SeqId::new(6).unwrap(),
        *absent.hash(),
        Record::RawPayload(RawReading {
            channel: SourceChannel {
                encoding: PayloadEncoding::F64Be,
                ..channel()
            },
            payload: Payload::from(12.5f64.to_be_bytes().to_vec()),
            run: RunId::new(3),
            t_wall: TimestampMs::new(1_761_739_202_000),
            t_mono: MonoNs::new(7_000_000),
            t_origin: None,
            source_id: Some(SourceMessageId::new("018f6b2e-7c4a-7d1e-9a3b-5f2c1e0d4b6b").unwrap()),
            source_quality: None,
            late: Some(LateDelivery::Operator {
                operator: ActorId::new("op-1").unwrap(),
                reason: LateReason::new("pushed from dead letters after outage").unwrap(),
            }),
        }),
    );
    let backfill = Envelope::seal(
        SeqId::new(7).unwrap(),
        *late.hash(),
        Record::RawPayload(RawReading {
            channel: channel(),
            payload: Payload::from(vec![0x41, 0x28, 0x00, 0x00]),
            run: RunId::new(4),
            t_wall: TimestampMs::new(1_761_739_300_000),
            t_mono: MonoNs::new(8_000_000),
            t_origin: Some(TimestampMs::new(1_761_739_230_000)),
            source_id: None,
            source_quality: Some(SourceQuality {
                class: QualityClass::Good,
                native: Some(0),
            }),
            late: Some(LateDelivery::Backfill {
                gap: RecordRef {
                    log: LogId::raw(edge()),
                    seq: SeqId::new(2).unwrap(),
                },
            }),
        }),
    );
    let gap_ref = RecordRef {
        log: LogId::raw(edge()),
        seq: SeqId::new(2).unwrap(),
    };
    let partial = Envelope::seal(
        SeqId::new(8).unwrap(),
        *backfill.hash(),
        Record::of(&GapRecovery {
            gap: gap_ref.clone(),
            recovered: Some(RecoveredValues {
                count: NonZeroU64::new(1).unwrap(),
                first_origin: TimestampMs::new(1_761_739_230_000),
                last_origin: TimestampMs::new(1_761_739_230_000),
            }),
            outcome: RecoveryOutcome::Partial(PartialReason::CutShort),
            dedupe: None,
        })
        .unwrap(),
    );
    let none = Envelope::seal(
        SeqId::new(9).unwrap(),
        *partial.hash(),
        Record::of(&GapRecovery {
            gap: gap_ref.clone(),
            recovered: None,
            outcome: RecoveryOutcome::NotRecoverable(NotRecoverableReason::NoHistory),
            dedupe: None,
        })
        .unwrap(),
    );
    let deduped = Envelope::seal(
        SeqId::new(10).unwrap(),
        *none.hash(),
        Record::of(&GapRecovery {
            gap: gap_ref,
            recovered: Some(RecoveredValues {
                count: NonZeroU64::new(2).unwrap(),
                first_origin: TimestampMs::new(1_761_739_230_000),
                last_origin: TimestampMs::new(1_761_739_240_000),
            }),
            outcome: RecoveryOutcome::Full,
            dedupe: Some(DedupeSummary {
                skew_duplicates: 1,
                conflicts: Some(Conflicts {
                    count: NonZeroU64::new(2).unwrap(),
                    first: ConflictExample {
                        channel: channel().id(),
                        encoding: PayloadEncoding::F32Be,
                        stored_origin: TimestampMs::new(1_761_739_240_000),
                        stored: Payload::from(vec![0x41, 0x30, 0, 0]),
                        recovered_origin: TimestampMs::new(1_761_739_240_000),
                        recovered: Payload::from(vec![0x41, 0x34, 0, 0]),
                    },
                }),
            }),
        })
        .unwrap(),
    );
    [
        raw, gap, check, tombstone, absent, late, backfill, partial, none, deduped,
    ]
}

#[test]
fn envelope_v1_for_every_record_kind() {
    let expected = [
        "49f4b110c12f1df063d594f03730b19538536cea6766662e732f39c93a963412",
        "673e1afa64744f275a3765147269cdd836b36bc21c89620955c011e76ee0d632",
        "a1b90a9ddf63769a79126dfdbc38704045022e4d70f435a37649f65e99f74a8f",
        "4692247e225bbc91e230457a62eec5195a7e599d19cbbcbc59111d6236a1810f",
        "c7d373944c98fd7d326d3492aca13b8a738aefc11316ee7f23e1d6fb9619a10d",
        "2b3505ce29389698e69febca5b982dc81c3156983735cc581561eda5bbca2e84",
        "1a69b056d633d8ac34f2ea1b45f40bc214d2a46f9ebd5fc804f464c2c57bcee2",
        "62f5ff5c772f81628bc9a250a28639ed8ef62936b216e0a3018be06f4c50cd53",
        "b471ffc3e724db873fb7f45fb7d51ca967fc28236b6c193f7ac9c1de7410f745",
        "a5933e90ce797d010b4cb23cd842c170baf143ff9b83a7b0736962c3d4831986",
    ];
    for (envelope, expected) in fixtures().iter().zip(expected) {
        assert_eq!(
            *envelope.hash(),
            hex(expected),
            "envelope {}",
            envelope.id()
        );
    }
}

/// Storage form (ADR 0003), as printed by `kat.py` (`storedN`).
const STORED: [&str; 10] = [
    "0000000000000001ace545b10fdc2f331a10b5fe0ba80adc28e9817c7df1a1d9555691042022f2c401000000000000000c706c632d73616c74732d30310000000000000009666978747572652d6100000000000000126e733d323b733d54616e6b312e4c6576656c0100000000000000044120000000000000000000030000019a2fd6d60000000000004c4b40010000019a2fd6d5f601000000000000002430313866366232652d376334612d376431652d396133622d356632633165306434623661010201408900000049f4b110c12f1df063d594f03730b19538536cea6766662e732f39c93a963412",
    "000000000000000249f4b110c12f1df063d594f03730b19538536cea6766662e732f39c93a96341202a9a10bcd2dd4203bdf6568938b9951ca9f243d1369693fd4eb32d1739ec32782010000019a2fd6d6000000019a2fd7c060673e1afa64744f275a3765147269cdd836b36bc21c89620955c011e76ee0d632",
    "0000000000000003673e1afa64744f275a3765147269cdd836b36bc21c89620955c011e76ee0d6320300000000000000107062672d73616c74732d656467653031010000000000000001000000000000000572616e676502a1b90a9ddf63769a79126dfdbc38704045022e4d70f435a37649f65e99f74a8f",
    "0000000000000004a1b90a9ddf63769a79126dfdbc38704045022e4d70f435a37649f65e99f74a8f0400000000000000107062672d73616c74732d6564676530310200000000000000030200000000000000046f702d31000000000000000d77726f6e67207363616c696e674692247e225bbc91e230457a62eec5195a7e599d19cbbcbc59111d6236a1810f",
    "00000000000000054692247e225bbc91e230457a62eec5195a7e599d19cbbcbc59111d6236a1810f01000000000000000c706c632d73616c74732d30310000000000000009666978747572652d6100000000000000126e733d323b733d54616e6b312e4c6576656c0100000000000000044124000000000000000000030000019a2fd6d9e800000000005b8d8000000000c7d373944c98fd7d326d3492aca13b8a738aefc11316ee7f23e1d6fb9619a10d",
    "0000000000000006c7d373944c98fd7d326d3492aca13b8a738aefc11316ee7f23e1d6fb9619a10d01000000000000000c706c632d73616c74732d30310000000000000009666978747572652d6100000000000000126e733d323b733d54616e6b312e4c6576656c060000000000000008402900000000000000000000000000030000019a2fd6ddd000000000006acfc00001000000000000002430313866366232652d376334612d376431652d396133622d356632633165306434623662000100000000000000046f702d3100000000000000257075736865642066726f6d2064656164206c657474657273206166746572206f75746167652b3505ce29389698e69febca5b982dc81c3156983735cc581561eda5bbca2e84",
    "00000000000000072b3505ce29389698e69febca5b982dc81c3156983735cc581561eda5bbca2e8401000000000000000c706c632d73616c74732d30310000000000000009666978747572652d6100000000000000126e733d323b733d54616e6b312e4c6576656c0100000000000000044128000000000000000000040000019a2fd85ca000000000007a1200010000019a2fd74b3000010101000000000200000000000000107062672d73616c74732d6564676530310100000000000000021a69b056d633d8ac34f2ea1b45f40bc214d2a46f9ebd5fc804f464c2c57bcee2",
    "00000000000000081a69b056d633d8ac34f2ea1b45f40bc214d2a46f9ebd5fc804f464c2c57bcee20600000000000000107062672d73616c74732d6564676530310100000000000000020100000000000000010000019a2fd74b300000019a2fd74b30020162f5ff5c772f81628bc9a250a28639ed8ef62936b216e0a3018be06f4c50cd53",
    "000000000000000962f5ff5c772f81628bc9a250a28639ed8ef62936b216e0a3018be06f4c50cd530600000000000000107062672d73616c74732d656467653031010000000000000002000301b471ffc3e724db873fb7f45fb7d51ca967fc28236b6c193f7ac9c1de7410f745",
    "000000000000000ab471ffc3e724db873fb7f45fb7d51ca967fc28236b6c193f7ac9c1de7410f7450800000000000000107062672d73616c74732d6564676530310100000000000000020100000000000000020000019a2fd74b300000019a2fd77240010000000000000001010000000000000002a9a10bcd2dd4203bdf6568938b9951ca9f243d1369693fd4eb32d1739ec32782010000019a2fd772400000000000000004413000000000019a2fd77240000000000000000441340000a5933e90ce797d010b4cb23cd842c170baf143ff9b83a7b0736962c3d4831986",
];

fn hex_bytes(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}

#[test]
fn storage_bytes_v1_for_every_record_kind() {
    for (envelope, expected) in fixtures().iter().zip(STORED) {
        assert_eq!(
            envelope.to_bytes(),
            hex_bytes(expected),
            "envelope {}",
            envelope.id()
        );
    }
}

#[test]
fn reference_storage_bytes_decode_to_the_fixtures() {
    for (envelope, stored) in fixtures().iter().zip(STORED) {
        assert_eq!(&Envelope::decode(&hex_bytes(stored)).unwrap(), envelope);
    }
}

#[test]
fn fixtures_form_a_valid_chain_of_their_log() {
    let head = verify(&LogId::raw(edge()), fixtures()).unwrap().unwrap();
    assert_eq!(head.id().get(), 10);
    assert!(verify(&LogId::derived(edge()), fixtures()).is_err());
}
