//! The outbound CLR (hole 60): every sealed value reads back, every value kind is written by every
//! output form under its profile's rules, and the audit set travels with each record.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use std::path::PathBuf;

use kyubi_clr::output::{
    Cell, Compiled, ContractRef, OutputLimits, OutputRecord, Refused, encode_message,
    encode_metrics, encode_row, typed_from_sealed,
};
use kyubi_clr::seal::{Typed, seal};
use kyubi_core::*;

fn limits() -> OutputLimits {
    OutputLimits {
        max_fields: 64,
        max_depth: 4,
        max_profile_bytes: 65_536,
        max_record_bytes: 65_536,
    }
}

fn profile(name: &str) -> Compiled {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../context/formats")
        .join(format!("{name}.toml"));
    Compiled::load(&std::fs::read(path).unwrap(), limits()).unwrap()
}

fn every_kind() -> Vec<Typed> {
    vec![
        Typed::Bool(true),
        Typed::I8(i8::MIN),
        Typed::U8(u8::MAX),
        Typed::I16(-2),
        Typed::U16(2),
        Typed::I32(i32::MIN),
        Typed::U32(u32::MAX),
        Typed::I64(i64::MIN),
        Typed::U64(u64::MAX),
        Typed::F32(1.5),
        Typed::F64(-0.25),
        Typed::F64(f64::NAN),
        Typed::F32(f32::INFINITY),
        Typed::Utf8("ä \"quoted\"".into()),
        Typed::Json(r#"{"a":[1,2]}"#.into()),
        Typed::Bytes(vec![0, 39, 92, 255]),
    ]
}

fn envelope(value: &Typed, quality: Option<QualityClass>) -> Envelope {
    let (encoding, payload) = seal(value);
    Envelope::seal(
        SeqId::new(7).unwrap(),
        Hash32::from_bytes([0; 32]),
        Record::RawPayload(RawReading {
            channel: SourceChannel {
                device: DeviceId::new("plc-1").unwrap(),
                adapter: "fixture".into(),
                address: ChannelAddress::new("tank/level").unwrap(),
                encoding,
            },
            payload,
            run: RunId::new(1),
            t_wall: TimestampMs::new(2000),
            t_mono: MonoNs::new(0),
            t_origin: Some(TimestampMs::new(1000)),
            source_id: None,
            source_quality: quality.map(|class| SourceQuality {
                class,
                native: None,
            }),
            late: None,
        }),
    )
}

fn log() -> LogId {
    LogId::raw(EdgeId::new("site-a").unwrap())
}

fn record(value: &Typed) -> OutputRecord {
    OutputRecord::from_envelope(
        &log(),
        &envelope(value, Some(QualityClass::Good)),
        ContractRef {
            name: "test-db".into(),
            version: 3,
        },
    )
    .unwrap()
}

#[test]
fn every_sealed_value_reads_back_exactly_and_a_wrong_payload_is_refused() {
    for value in every_kind() {
        let (encoding, payload) = seal(&value);
        let back = typed_from_sealed(encoding, payload.as_bytes()).unwrap();
        // NaN is not equal to itself: compare the sealed bytes.
        assert_eq!(seal(&back), seal(&value), "{value:?}");
    }
    assert!(typed_from_sealed(PayloadEncoding::U64Be, &[1, 2, 3]).is_err());
    assert!(typed_from_sealed(PayloadEncoding::Bool, &[2]).is_err());
    assert!(typed_from_sealed(PayloadEncoding::Utf8, &[0xff]).is_err());
}

#[test]
fn the_json_message_writes_every_kind_by_its_rules_with_the_audit_set() {
    let json = profile("readable-json");
    for value in every_kind() {
        let message = encode_message(&record(&value), &json);
        let message = match (&value, message) {
            (_, Ok(m)) => m,
            (v, Err(e)) => panic!("{v:?}: {e}"),
        };
        let body: serde_json::Value = serde_json::from_slice(message.bytes()).unwrap();
        let written = &body["readable"]["value"];
        match &value {
            Typed::U64(x) => assert_eq!(
                written,
                &serde_json::json!(x.to_string()),
                "beyond 2^53 is text"
            ),
            Typed::I64(x) => assert_eq!(written, &serde_json::json!(x.to_string())),
            Typed::U32(x) => assert_eq!(written, &serde_json::json!(x)),
            Typed::F64(x) if !x.is_finite() => {
                assert!(written.is_null(), "non-finite carries no value")
            }
            Typed::F32(x) if !x.is_finite() => assert!(written.is_null()),
            Typed::Json(_) => assert_eq!(written, &serde_json::json!({"a": [1, 2]}), "embedded"),
            Typed::Bytes(_) => assert_eq!(written, &serde_json::json!("ACdc/w==")),
            Typed::Utf8(s) => assert_eq!(written, &serde_json::json!(s)),
            Typed::Bool(b) => assert_eq!(written, &serde_json::json!(b)),
            _ => assert!(written.is_number(), "{value:?} → {written}"),
        }
        assert_eq!(body["contract"], "test-db");
        assert_eq!(body["contract_version"], 3);
        let headers = message.audit().headers();
        assert_eq!(headers[1], ("kyubi-position", "7".to_owned()));
        assert_eq!(headers[3], ("kyubi-format", "readable-json@1".to_owned()));
        assert_eq!(headers[4], ("kyubi-contract", "test-db@3".to_owned()));
    }
}

#[test]
fn the_row_keeps_integers_exact_and_writes_json_and_bytes_as_text() {
    let row = profile("readable-row");
    let value_of = |v: &Typed| {
        encode_row(&record(v), &row)
            .unwrap()
            .cells()
            .iter()
            .find(|(name, _)| name == "value")
            .unwrap()
            .1
            .clone()
    };
    assert_eq!(value_of(&Typed::U64(u64::MAX)), Cell::U64(u64::MAX));
    assert_eq!(value_of(&Typed::I64(i64::MIN)), Cell::I64(i64::MIN));
    assert_eq!(value_of(&Typed::F64(f64::NAN)), Cell::Null);
    assert_eq!(
        value_of(&Typed::Json("[1]".into())),
        Cell::Text("[1]".into())
    );
    assert_eq!(
        value_of(&Typed::Bytes(vec![0, 255])),
        Cell::Text("00ff".into())
    );
    assert_eq!(value_of(&Typed::Bool(false)), Cell::Bool(false));
}

#[test]
fn sparkplug_metrics_take_their_datatype_and_int32_quality_from_the_profile() {
    let sp = profile("sparkplug-b");
    let metrics = encode_metrics(&record(&Typed::F64(2.5)), &sp).unwrap();
    let m = &metrics.metrics()[0];
    assert_eq!((m.datatype, m.value.clone()), (10, Cell::F64(2.5)));
    assert_eq!(m.properties, vec![("Quality".into(), 3, Cell::I64(192))]);
    let metrics = encode_metrics(&record(&Typed::U64(u64::MAX)), &sp).unwrap();
    assert_eq!(metrics.metrics()[0].datatype, 8);
}

#[test]
fn a_profile_that_refuses_bytes_records_it_as_a_loss_and_a_form_mismatch_is_refused() {
    let text = std::fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../context/formats/readable-json.toml"),
    )
    .unwrap()
    .replace("bytes = \"base64\"", "bytes = \"refuse\"");
    let strict = Compiled::load(text.as_bytes(), limits()).unwrap();
    assert_eq!(
        encode_message(&record(&Typed::Bytes(vec![1])), &strict).unwrap_err(),
        Refused::Kind("bytes")
    );
    assert!(matches!(
        encode_row(&record(&Typed::Bool(true)), &profile("readable-json")),
        Err(Refused::Family(_))
    ));
}

#[test]
fn a_self_describing_sample_gives_its_own_value_like_every_other_output() {
    // Hole 58: the value is the sample's value, not the whole document.
    let sample = Typed::Json(
        r#"{"key": "tank/level", "value": 21.5, "unit": "°C", "time_ms": 900, "topic": "t"}"#
            .into(),
    );
    assert!(kyubi_adapter_contract::sample_reading::read(seal(&sample).1.as_bytes()).is_some());
    let r = record(&sample);
    assert_eq!(r.value, Some(Typed::F64(21.5)));
    assert_eq!(r.unit.as_deref(), Some("°C"));
    // The source clock wins over the sample's own stamp when both exist.
    assert_eq!(r.source_time_ms, Some(1000));
    // Any other JSON stays a JSON value.
    let other = Typed::Json(r#"{"not": "a sample"}"#.into());
    assert_eq!(record(&other).value, Some(other));
}

#[test]
fn the_fingerprint_is_the_canonical_form_and_changes_with_meaning() {
    let a = profile("readable-json");
    let text = std::fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../context/formats/readable-json.toml"),
    )
    .unwrap();
    // Comments and line endings do not change the fingerprint.
    let same = Compiled::load(
        format!("# a comment\r\n{}", text.replace('\n', "\r\n")).as_bytes(),
        limits(),
    )
    .unwrap();
    assert_eq!(a.digest(), same.digest());
    let changed = Compiled::load(
        text.replace("large_integers = \"text\"", "large_integers = \"number\"")
            .as_bytes(),
        limits(),
    )
    .unwrap();
    assert_ne!(a.digest(), changed.digest());
}

#[test]
fn hostile_profiles_and_oversized_records_are_refused_within_their_bounds() {
    let fields: String = (0..65)
        .map(|i| format!("[[field]]\nname = \"f{i}\"\npart = \"site\"\n"))
        .collect();
    let head = "id = \"x\"
version = 1
label = \"x\"
family = \"json\"
[values]
large_integers = \"text\"
safe_integer_bits = 53
bytes = \"hex\"
json = \"text\"
";
    // The head alone with one field is a valid profile: each refusal below is for its own reason.
    let one = format!(
        "{head}[[field]]
name = \"a\"
part = \"site\"
"
    );
    assert!(Compiled::load(one.as_bytes(), limits()).is_ok());
    assert!(matches!(
        Compiled::load(format!("{head}{fields}").as_bytes(), limits()),
        Err(kyubi_clr::Error::Budget("write profile fields"))
    ));
    let deep = format!(
        "{head}[[field]]
name = \"a.b.c.d.e\"
part = \"site\"
"
    );
    assert!(matches!(
        Compiled::load(deep.as_bytes(), limits()),
        Err(kyubi_clr::Error::Budget("write profile nesting"))
    ));
    let twice = format!(
        "{head}[[field]]
name = \"a\"
part = \"site\"
[[field]]
name = \"a.b\"
part = \"site\"
"
    );
    assert!(matches!(
        Compiled::load(twice.as_bytes(), limits()),
        Err(kyubi_clr::Error::Collision(_))
    ));
    let small = Compiled::load(
        std::fs::read(
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../context/formats/readable-json.toml"),
        )
        .unwrap()
        .as_slice(),
        OutputLimits {
            max_record_bytes: 64,
            ..limits()
        },
    )
    .unwrap();
    assert!(matches!(
        encode_message(&record(&Typed::Utf8("x".repeat(100))), &small),
        Err(Refused::TooLarge(_, 64))
    ));
}
