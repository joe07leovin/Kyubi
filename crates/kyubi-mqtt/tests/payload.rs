//! Kokonoe payloads (ADR 0018, M6 step 3): the golden JSON in `fixtures/kokonoe_payload/`
//! pins the format, and the rest of the rules are checked end to end on sealed
//! envelopes. A change to a fixture is a change to the published format: bump
//! `schemaVersion`.

// Test-only file: fixtures are valid by construction.
#![allow(clippy::unwrap_used)]

use kyubi_context::ChannelMapping;
use kyubi_core::{
    ChannelAddress, DataGap, DeviceId, EdgeId, Envelope, GapCause, Hash32, LogId, MonoNs,
    PayloadEncoding, Record, RecordRef, RunId, SeqId, SourceChannel, TimestampMs,
};
use kyubi_core::{LateDelivery, LateReason, Payload, QualityClass, RawReading, SourceQuality};
use kyubi_history_contract::{
    ConflictExample, Conflicts, DedupeSummary, GapRecovery, NotRecoverableReason, PartialReason,
    RecoveredValues, RecoveryOutcome,
};
use kyubi_mqtt::payload::encode;
use kyubi_mqtt::{PayloadContext, PointPath, TopicTree};
use kyubi_payload::{MappingVersion, MessageKind};

const EDGE: &str = "pbg-salts-edge01";
const T0: i64 = 1_700_000_000_123; // 2023-11-14T22:13:20.123Z

fn log() -> LogId {
    LogId::raw(EdgeId::new(EDGE).unwrap())
}

fn seg(s: &str) -> String {
    s.to_owned()
}

fn mapped() -> PointPath {
    PointPath::mapped(schema_fixture::resolved([
        seg("gis"),
        seg("pbg"),
        seg("salts"),
        seg("u200"),
        seg("tk-201"),
        seg("level"),
    ]))
}

fn channel(encoding: PayloadEncoding) -> SourceChannel {
    SourceChannel {
        device: DeviceId::new("plc-salts-01").unwrap(),
        adapter: "fixture-a".into(),
        address: ChannelAddress::new("ns=2;s=Tk201.Level").unwrap(),
        encoding,
    }
}

fn reading(encoding: PayloadEncoding, payload: &[u8]) -> RawReading {
    RawReading {
        channel: channel(encoding),
        payload: Payload::from(payload.to_vec()),
        run: RunId::new(1),
        t_wall: TimestampMs::new(T0 + 27),
        t_mono: MonoNs::new(0),
        t_origin: Some(TimestampMs::new(T0)),
        source_id: None,
        source_quality: Some(SourceQuality {
            class: QualityClass::Good,
            native: Some(0),
        }),
        late: None,
    }
}

fn seal(seq: u64, record: Record) -> Envelope {
    Envelope::seal(
        SeqId::new(seq).unwrap(),
        Hash32::from_bytes([7; 32]),
        record,
    )
}

fn ref_at(seq: u64) -> RecordRef {
    RecordRef {
        log: log(),
        seq: SeqId::new(seq).unwrap(),
    }
}

fn context(point: &PointPath) -> PayloadContext<'_> {
    PayloadContext {
        point,
        mapping_version: Some(MappingVersion::new(3)),
        kind: Some("tank"),
    }
}

fn message(envelope: &Envelope) -> kyubi_payload::KokonoeMessage {
    encode(&log(), envelope, &context(&mapped())).unwrap()
}

fn json(envelope: &Envelope) -> serde_json::Value {
    serde_json::from_str(message(envelope).as_str()).unwrap()
}

/// The fixture is one line of compact JSON.
fn golden(name: &str, got: &str) {
    let path = format!(
        "{}/tests/fixtures/kokonoe_payload/{name}.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let want = std::fs::read_to_string(&path).unwrap();
    assert_eq!(got, want.trim_end(), "{path}");
}

fn value_envelope() -> Envelope {
    seal(
        42,
        Record::RawPayload(reading(PayloadEncoding::F32Be, &21.5f32.to_be_bytes())),
    )
}

fn gap_envelope() -> Envelope {
    seal(
        43,
        Record::DataGap(DataGap {
            channel: channel(PayloadEncoding::F32Be).id(),
            cause: GapCause::Disconnected,
            last_seen: TimestampMs::new(T0),
            detected_at: TimestampMs::new(T0 + 4_877), // 22:13:25.000Z
            lost: None,
        }),
    )
}

fn backfill_envelope() -> Envelope {
    let mut r = reading(PayloadEncoding::F32Be, &21.25f32.to_be_bytes());
    r.t_origin = Some(TimestampMs::new(T0 + 1_877)); // 22:13:22.000Z
    r.source_quality = None;
    r.late = Some(LateDelivery::Backfill { gap: ref_at(43) });
    seal(44, Record::RawPayload(r))
}

fn operator_envelope() -> Envelope {
    let mut r = reading(PayloadEncoding::F32Be, &21.5f32.to_be_bytes());
    r.late = Some(LateDelivery::Operator {
        operator: kyubi_core::ActorId::new("shift-lead").unwrap(),
        reason: LateReason::new("sidecar dead-letter replay").unwrap(),
    });
    seal(48, Record::RawPayload(r))
}

fn recovery_envelope() -> Envelope {
    seal(
        45,
        Record::of(&GapRecovery {
            gap: ref_at(43),
            recovered: Some(RecoveredValues {
                count: 3.try_into().unwrap(),
                first_origin: TimestampMs::new(T0 + 877),
                last_origin: TimestampMs::new(T0 + 3_877),
            }),
            outcome: RecoveryOutcome::Partial(PartialReason::CutShort),
            dedupe: None,
        })
        .unwrap(),
    )
}

fn conflict_envelope() -> Envelope {
    let example = ConflictExample {
        channel: channel(PayloadEncoding::F32Be).id(),
        encoding: PayloadEncoding::F32Be,
        stored_origin: TimestampMs::new(T0 + 1_877),
        stored: Payload::from(21.25f32.to_be_bytes().to_vec()),
        recovered_origin: TimestampMs::new(T0 + 1_878),
        recovered: Payload::from(21.5f32.to_be_bytes().to_vec()),
    };
    seal(
        46,
        Record::of(&GapRecovery {
            gap: ref_at(43),
            recovered: Some(RecoveredValues {
                count: 5.try_into().unwrap(),
                first_origin: TimestampMs::new(T0 + 877),
                last_origin: TimestampMs::new(T0 + 3_877),
            }),
            outcome: RecoveryOutcome::Full,
            dedupe: Some(DedupeSummary {
                skew_duplicates: 1,
                conflicts: Some(Conflicts {
                    count: 2.try_into().unwrap(),
                    first: example,
                }),
            }),
        })
        .unwrap(),
    )
}

#[test]
fn golden_value() {
    golden("value", message(&value_envelope()).as_str());
}

#[test]
fn golden_gap() {
    golden("gap", message(&gap_envelope()).as_str());
}

#[test]
fn golden_backfilled_value() {
    golden("backfill", message(&backfill_envelope()).as_str());
}

#[test]
fn golden_operator_value() {
    golden("operator", message(&operator_envelope()).as_str());
}

#[test]
fn golden_recovery() {
    golden("recovery", message(&recovery_envelope()).as_str());
}

#[test]
fn golden_conflict() {
    golden("conflict", message(&conflict_envelope()).as_str());
}

#[test]
fn golden_unmapped_value_without_a_bundle() {
    let point = PointPath::unmapped(
        &DeviceId::new("plc-salts-01").unwrap(),
        &ChannelAddress::new("ns=2;s=Tk201.Level").unwrap(),
    )
    .unwrap();
    let ctx = PayloadContext {
        point: &point,
        mapping_version: None,
        kind: None,
    };
    let got = encode(&log(), &value_envelope(), &ctx).unwrap();
    golden("unmapped", got.as_str());
}

#[test]
fn messages_go_to_the_state_or_the_recovery_topic() {
    assert_eq!(message(&value_envelope()).kind(), MessageKind::State);
    assert_eq!(message(&gap_envelope()).kind(), MessageKind::State);
    assert_eq!(message(&backfill_envelope()).kind(), MessageKind::State);
    assert_eq!(message(&recovery_envelope()).kind(), MessageKind::Recovery);
    assert_eq!(message(&conflict_envelope()).kind(), MessageKind::Recovery);
}

#[test]
fn only_values_gaps_and_recoveries_are_published() {
    let subject = ref_at(42);
    for record in [
        Record::CheckResult {
            subject: subject.clone(),
            check: kyubi_core::CheckId::new("range").unwrap(),
            outcome: kyubi_core::CheckOutcome::Pass,
        },
        Record::Tombstone {
            subject,
            reason: kyubi_core::TombstoneReason::TestData,
            actor: kyubi_core::ActorId::new("tester").unwrap(),
            note: String::new(),
        },
    ] {
        assert_eq!(encode(&log(), &seal(50, record), &context(&mapped())), None);
    }
}

#[test]
fn a_gap_is_never_published_as_a_value() {
    let v = json(&gap_envelope());
    assert_eq!(v["value"], serde_json::Value::Null);
    assert_eq!(v["quality"], "bad");
    assert_eq!(v["sourceTimePresent"], false);
    assert_eq!(v["gap"]["cause"], "disconnected");
    assert_eq!(v["source"], "live");
    // A gap's time is where it starts; when it was detected is inside the gap part.
    assert_eq!(v["sourceTime"], v["gap"]["from"]);
    assert_eq!(v["sourceTime"], "2023-11-14T22:13:20.123Z");
    assert_eq!(v["gap"]["detectedAt"], "2023-11-14T22:13:25.000Z");
    assert_eq!(v["gap"]["detectedAt"], v["gap"]["to"]);
    // And a value is never published as a gap.
    let v = json(&value_envelope());
    assert_eq!(v["gap"], serde_json::Value::Null);
    assert_ne!(v["value"], serde_json::Value::Null);
}

#[test]
fn every_gap_cause_has_its_own_name() {
    let mut names = std::collections::BTreeSet::new();
    for cause in [
        GapCause::Disconnected,
        GapCause::Silence,
        GapCause::Overflow,
        GapCause::Downtime,
        GapCause::EncodeFailure,
    ] {
        let envelope = seal(
            9,
            Record::DataGap(DataGap {
                channel: channel(PayloadEncoding::F32Be).id(),
                cause,
                last_seen: TimestampMs::new(T0),
                detected_at: TimestampMs::new(T0),
                lost: None,
            }),
        );
        names.insert(json(&envelope)["gap"]["cause"].as_str().unwrap().to_owned());
    }
    assert_eq!(names.len(), 5);
}

#[test]
fn gap_and_recovery_markers_are_set_only_when_present() {
    let value = json(&value_envelope());
    assert_eq!(value["gap"], serde_json::Value::Null);
    assert_eq!(value["recovery"], serde_json::Value::Null);

    let gap = json(&gap_envelope());
    assert!(gap["gap"].is_object());
    assert_eq!(gap["recovery"], serde_json::Value::Null);

    let backfill = json(&backfill_envelope());
    assert_eq!(backfill["gap"], serde_json::Value::Null);
    assert_eq!(backfill["recovery"]["gapRecord"], format!("{EDGE}/raw#43"));
    assert_eq!(backfill["source"], "backfill");
    // A backfilled value knows only its gap; the outcome is on the link record.
    assert_eq!(backfill["recovery"].as_object().unwrap().len(), 1);
}

#[test]
fn an_operator_late_value_is_never_called_live() {
    let v = json(&operator_envelope());
    assert_eq!(v["source"], "operator");
    assert_eq!(v["gap"], serde_json::Value::Null);
    assert_eq!(v["recovery"], serde_json::Value::Null);
    assert_eq!(message(&operator_envelope()).kind(), MessageKind::State);
    // Only a reading with no late delivery is live.
    assert_eq!(json(&value_envelope())["source"], "live");
    assert_eq!(json(&backfill_envelope())["source"], "backfill");
}

#[test]
fn conflicts_are_counted_only_when_dedupe_saw_them() {
    let none = json(&recovery_envelope());
    assert_eq!(none["recovery"]["conflicts"], 0);
    let some = json(&conflict_envelope());
    assert_eq!(some["recovery"]["conflicts"], 2);
    assert_eq!(some["recovery"]["recovered"], 5);
    // Dedupe ran but saw no conflict.
    let envelope = seal(
        47,
        Record::of(&GapRecovery {
            gap: ref_at(43),
            recovered: None,
            outcome: RecoveryOutcome::NotRecoverable(NotRecoverableReason::NoHistory),
            dedupe: Some(DedupeSummary {
                skew_duplicates: 4,
                conflicts: None,
            }),
        })
        .unwrap(),
    );
    let v = json(&envelope);
    assert_eq!(v["recovery"]["conflicts"], 0);
    assert_eq!(v["recovery"]["recovered"], 0);
    assert_eq!(v["recovery"]["outcome"]["kind"], "notRecoverable");
    assert_eq!(v["recovery"]["outcome"]["reason"], "noHistory");
}

#[test]
fn source_time_is_iso_8601_utc_with_milliseconds() {
    let shape = |s: &str| {
        let b = s.as_bytes();
        s.len() == 24
            && b[4] == b'-'
            && b[7] == b'-'
            && b[10] == b'T'
            && b[13] == b':'
            && b[16] == b':'
            && b[19] == b'.'
            && b[23] == b'Z'
    };
    for envelope in [value_envelope(), gap_envelope(), backfill_envelope()] {
        let v = json(&envelope);
        assert!(shape(v["sourceTime"].as_str().unwrap()), "{v}");
    }
    let gap = json(&gap_envelope());
    assert!(shape(gap["gap"]["from"].as_str().unwrap()));
    assert!(shape(gap["gap"]["to"].as_str().unwrap()));
    assert!(shape(gap["gap"]["detectedAt"].as_str().unwrap()));
}

#[test]
fn source_time_is_the_receive_time_when_the_source_gave_none() {
    let mut r = reading(PayloadEncoding::F32Be, &1.0f32.to_be_bytes());
    r.t_origin = None;
    let v = json(&seal(60, Record::RawPayload(r)));
    assert_eq!(v["sourceTime"], "2023-11-14T22:13:20.150Z");
    assert_eq!(v["sourceTimePresent"], false);
    assert_eq!(json(&value_envelope())["sourceTimePresent"], true);
}

#[test]
fn a_time_outside_years_0_to_9999_is_null() {
    let mut r = reading(PayloadEncoding::F32Be, &1.0f32.to_be_bytes());
    r.t_origin = Some(TimestampMs::new(i64::MAX));
    let v = json(&seal(61, Record::RawPayload(r)));
    assert_eq!(v["sourceTime"], serde_json::Value::Null);
    assert_eq!(v["sourceTimePresent"], true);
}

#[test]
fn recovery_messages_carry_no_source_time_or_value() {
    let v = json(&recovery_envelope());
    for absent in [
        "value",
        "quality",
        "status",
        "sourceTime",
        "sourceTimePresent",
        "source",
        "gap",
    ] {
        assert!(v.get(absent).is_none(), "{absent}");
    }
}

#[test]
fn seq_is_the_global_seal_id_and_record_ref_names_the_record() {
    for (envelope, seq) in [
        (value_envelope(), 42u64),
        (gap_envelope(), 43),
        (backfill_envelope(), 44),
        (recovery_envelope(), 45),
        (conflict_envelope(), 46),
    ] {
        let v = json(&envelope);
        assert_eq!(v["seq"], seq);
        assert_eq!(v["recordRef"], format!("{EDGE}/raw#{seq}"));
    }
    // Large ids stay exact.
    let v = json(&seal(
        u64::MAX,
        Record::RawPayload(reading(PayloadEncoding::U8, &[1])),
    ));
    assert_eq!(v["seq"].as_u64(), Some(u64::MAX));
}

#[test]
fn quality_and_status_follow_the_source() {
    let with = |class, native| {
        let mut r = reading(PayloadEncoding::F32Be, &1.0f32.to_be_bytes());
        r.source_quality = Some(SourceQuality { class, native });
        json(&seal(70, Record::RawPayload(r)))
    };
    let v = with(QualityClass::Uncertain, Some(0x4000_0000));
    assert_eq!(
        (v["quality"].as_str(), v["status"].as_u64()),
        (Some("uncertain"), Some(0x4000_0000))
    );
    let v = with(QualityClass::Bad, Some(0x8000_0000));
    assert_eq!(
        (v["quality"].as_str(), v["status"].as_u64()),
        (Some("bad"), Some(0x8000_0000))
    );
    let v = with(QualityClass::Good, None);
    assert_eq!(
        (v["quality"].as_str(), v["status"].clone()),
        (Some("good"), serde_json::Value::Null)
    );
    // A source that said nothing is uncertain, with no status; good only for an
    // explicit Good.
    let mut r = reading(PayloadEncoding::F32Be, &1.0f32.to_be_bytes());
    r.source_quality = None;
    let v = json(&seal(71, Record::RawPayload(r)));
    assert_eq!(
        (v["quality"].as_str(), v["status"].clone()),
        (Some("uncertain"), serde_json::Value::Null)
    );
    // A source's Bad quality is not improved by a decodable value.
    let v = with(QualityClass::Bad, None);
    assert_eq!(v["quality"], "bad");
}

#[test]
fn nan_and_infinity_are_null_with_bad_quality() {
    for bytes in [f32::NAN.to_be_bytes(), f32::INFINITY.to_be_bytes()] {
        let v = json(&seal(
            72,
            Record::RawPayload(reading(PayloadEncoding::F32Be, &bytes)),
        ));
        assert_eq!(v["value"], serde_json::Value::Null);
        assert_eq!(v["quality"], "bad");
    }
}

#[test]
fn every_message_is_valid_json_and_keys_keep_their_order() {
    let keys =
        |e: &Envelope| -> Vec<String> { json(e).as_object().unwrap().keys().cloned().collect() };
    // `serde_json` sorts keys, so read the order from the text.
    let order = |e: &Envelope| -> Vec<String> {
        let text = message(e).as_str().to_owned();
        let mut at: Vec<(usize, String)> = keys(e)
            .into_iter()
            .map(|k| (text.find(&format!("\"{k}\":")).unwrap(), k))
            .collect();
        at.sort();
        at.into_iter().map(|(_, k)| k).collect()
    };
    assert_eq!(
        order(&value_envelope()),
        [
            "schemaVersion",
            "value",
            "quality",
            "status",
            "sourceTime",
            "sourceTimePresent",
            "seq",
            "recordRef",
            "mappingVersion",
            "kind",
            "mapped",
            "source",
            "gap",
            "recovery",
            "site"
        ]
    );
    assert_eq!(
        order(&recovery_envelope()),
        [
            "schemaVersion",
            "seq",
            "recordRef",
            "mappingVersion",
            "kind",
            "mapped",
            "recovery",
            "site"
        ]
    );
    assert_eq!(json(&value_envelope())["schemaVersion"], 1);
}

#[test]
fn every_encoding_gives_valid_json_whatever_the_bytes() {
    use PayloadEncoding as E;
    let samples: [&[u8]; 8] = [
        &[],
        &[0],
        &[1],
        &[0xff],
        &[0xff, 0xfe, 0x00, 0x00],
        b"{\"a\":[1,2,{\"b\":null}]}",
        b"\"unterminated",
        &[0x7f, 0xc0, 0, 0, 0, 0, 0, 1],
    ];
    for encoding in [
        E::F32Be,
        E::I16Be,
        E::U16Be,
        E::Json,
        E::Bytes,
        E::F64Be,
        E::I32Be,
        E::U32Be,
        E::I64Be,
        E::U64Be,
        E::I8,
        E::U8,
        E::Bool,
        E::Utf8,
        E::Bytes,
    ] {
        for bytes in samples {
            let v = json(&seal(80, Record::RawPayload(reading(encoding, bytes))));
            assert!(v.get("value").is_some(), "{encoding:?} {bytes:?}");
        }
    }
}

proptest::proptest! {
    #[test]
    fn arbitrary_bytes_never_break_the_json(
        encoding in proptest::sample::select(PayloadEncoding::ALL.to_vec()),
        bytes in proptest::collection::vec(proptest::num::u8::ANY, 0..40),
    ) {
        let envelope = seal(81, Record::RawPayload(reading(encoding, &bytes)));
        let text = message(&envelope).as_str().to_owned();
        let parsed: Result<serde_json::Value, _> = serde_json::from_str(&text);
        proptest::prop_assert!(parsed.is_ok(), "{text}");
    }
}

#[test]
fn bytes_value_is_hex_with_a_marker() {
    let v = json(&seal(
        74,
        Record::RawPayload(reading(PayloadEncoding::Bytes, &[0x00, 0xab])),
    ));
    assert_eq!(v["value"], "00ab");
    assert_eq!(v["valueEncoding"], "hex");
    assert_eq!(v["quality"], "good");
}

#[test]
fn json_encoded_value_is_embedded_as_the_document() {
    let v = json(&seal(
        75,
        Record::RawPayload(reading(
            PayloadEncoding::Json,
            b"{\"recipe\":\"r1\",\"step\":[1,2]}",
        )),
    ));
    assert_eq!(v["value"]["recipe"], "r1");
    assert_eq!(v["value"]["step"][1], 2);
}

#[test]
fn kokonoe_never_uses_channel_mapping_topic() {
    // `ChannelMapping::topic()` (ADR 0006) is not what Kokonoe publishes to; Kokonoe's
    // builder is `TopicTree`. They agree on the path of a mapped channel...
    let edge = EdgeId::new(EDGE).unwrap();
    let path = schema_fixture::resolved([
        seg("gis"),
        seg("pbg"),
        seg("salts"),
        seg("u200"),
        seg("tk-201"),
        seg("level"),
    ]);
    let mut mapping = ChannelMapping {
        device: DeviceId::new("plc-salts-01").unwrap(),
        address: ChannelAddress::new("ns=2;s=Tk201.Level").unwrap(),
        path: Some(path.clone()),
        display_name: None,
        uom: None,
        uom_ucum: None,
        range: None,
        measure: None,
    };
    let tree = TopicTree::default();
    let state = tree.state(&PointPath::mapped(path));
    assert_eq!(
        state.as_str(),
        format!(
            "kokonoe/{}/state",
            mapping.topic(&edge, Some("Tk201.Level"))
        )
    );

    // ...and differ on purpose for an unmapped one: `kokonoe/_unmapped/<device>/<address>/state`
    // against the old `<edge>/<device>/<tag>`.
    mapping.path = None;
    assert_eq!(mapping.topic(&edge, None), "ns=2;s=Tk201.Level");
    let unmapped = tree.state(&PointPath::unmapped(&mapping.device, &mapping.address).unwrap());
    assert_eq!(
        unmapped.as_str(),
        "kokonoe/_unmapped/plc-salts-01/ns-2-s-tk201-level/state"
    );
    assert_eq!(
        mapping.topic(&edge, Some("Tk201.Level")),
        "ns=2;s=Tk201.Level"
    );
    assert_ne!(
        unmapped.as_str(),
        format!(
            "kokonoe/{}/state",
            mapping.topic(&edge, Some("Tk201.Level"))
        )
    );
}

#[path = "../../kyubi-context/tests/support/schema.rs"]
mod schema_fixture;

#[test]
fn selected_layout_renames_root_key_and_quality_without_changing_evidence() {
    let mut layout = kyubi_mqtt::layout::Layout::default();
    layout.topics.values = "plant-events".into();
    layout.keys.insert("value".into(), "measurement".into());
    layout.quality.good = "valid".into();
    layout.validate().unwrap();
    let envelope = seal(1, Record::RawPayload(reading(PayloadEncoding::Json, b"12")));
    let point = mapped();
    let message =
        kyubi_mqtt::payload::encode_with_layout(&log(), &envelope, &context(&point), &layout)
            .unwrap();
    let value: serde_json::Value = serde_json::from_str(message.as_str()).unwrap();
    assert_eq!(value["measurement"], 12);
    assert!(value.get("value").is_none());
    assert_eq!(value["quality"], "valid");
    let tree = TopicTree::with_layout(layout.clone()).unwrap();
    assert!(tree.state(&point).as_str().starts_with("plant-events/"));
    layout.keys.insert("quality".into(), "measurement".into());
    assert!(layout.validate().unwrap_err().contains("distinct"));
}
