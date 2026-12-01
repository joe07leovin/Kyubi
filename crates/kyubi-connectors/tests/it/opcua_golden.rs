//! What the OPC UA reader seals for a fixed set of server values, compared with the golden
//! recorded before its translation moved onto the shared core.
#![allow(clippy::unwrap_used)]
use kyubi_connectors::opcua::{Received, map_data_value};
use kyubi_core::{
    ChannelAddress, DeviceId, MonoNs, PayloadEncoding, RunId, SourceChannel, TimestampMs,
};
use opcua::types::{
    ByteString, ContextOwned, DataValue, DateTime, StatusCode, UAString, Variant,
    VariantScalarTypeId,
};

/// The values the reference simulator serves (every scalar type, arrays, dates, empty and
/// null values) and the statuses and times the subscription and history runs see.
pub fn corpus() -> Vec<(&'static str, PayloadEncoding, DataValue)> {
    use PayloadEncoding as E;
    let at = |ticks: i64, status: u32, v: Variant| DataValue {
        value: Some(v),
        status: Some(StatusCode::from(status)),
        source_timestamp: Some(DateTime::from(ticks)),
        server_timestamp: Some(DateTime::from(ticks + 10_000_000)),
        ..DataValue::null()
    };
    let only = |v: Variant| DataValue::value_only(v);
    let t = 134_377_709_247_762_360i64;
    vec![
        ("bool-true", E::Bool, only(Variant::Boolean(true))),
        ("bool-false", E::Bool, only(Variant::Boolean(false))),
        ("sbyte", E::I8, only(Variant::SByte(-2))),
        ("byte", E::U8, only(Variant::Byte(200))),
        ("int16", E::I16Be, only(Variant::Int16(-2))),
        ("uint16", E::U16Be, only(Variant::UInt16(0x1234))),
        ("int32", E::I32Be, only(Variant::Int32(i32::MIN))),
        ("uint32", E::U32Be, only(Variant::UInt32(u32::MAX))),
        ("int64", E::I64Be, only(Variant::Int64(i64::MIN))),
        ("uint64", E::U64Be, only(Variant::UInt64(u64::MAX))),
        ("float", E::F32Be, only(Variant::Float(0.1))),
        (
            "float-nan",
            E::F32Be,
            only(Variant::Float(f32::from_bits(0x7fc0_0001))),
        ),
        ("float-neg-zero", E::F32Be, only(Variant::Float(-0.0))),
        (
            "float-inf",
            E::F32Be,
            only(Variant::Float(f32::NEG_INFINITY)),
        ),
        (
            "double",
            E::F64Be,
            only(Variant::Double(12.345_678_901_234_5)),
        ),
        (
            "double-nan",
            E::F64Be,
            only(Variant::Double(f64::from_bits(0x7ff8_0000_0000_0001))),
        ),
        ("double-max", E::F64Be, only(Variant::Double(f64::MAX))),
        (
            "double-tiny",
            E::F64Be,
            only(Variant::Double(f64::from_bits(1))),
        ),
        (
            "string",
            E::Utf8,
            only(Variant::String("Tank \"1\" \u{e9}".into())),
        ),
        ("string-empty", E::Utf8, only(Variant::String("".into()))),
        (
            "string-null",
            E::Utf8,
            only(Variant::String(UAString::null())),
        ),
        (
            "bytestring",
            E::Bytes,
            only(Variant::ByteString(ByteString::from(vec![9, 8, 0]))),
        ),
        (
            "bytestring-null",
            E::Bytes,
            only(Variant::ByteString(ByteString::null())),
        ),
        ("empty", E::F64Be, only(Variant::Empty)),
        (
            "mismatch-double-as-float",
            E::F32Be,
            only(Variant::Double(8.0)),
        ),
        ("mismatch-int-as-text", E::Utf8, only(Variant::Int32(7))),
        (
            "array",
            E::F64Be,
            only(Variant::from((
                VariantScalarTypeId::Double,
                vec![1.0f64, 2.0],
            ))),
        ),
        (
            "datetime-as-bytes",
            E::Bytes,
            only(Variant::from(DateTime::from(t))),
        ),
        (
            "datetime-unconfigured",
            E::F64Be,
            only(Variant::from(DateTime::from(t))),
        ),
        ("timed-good", E::F64Be, at(t, 0, Variant::Double(1.5))),
        (
            "timed-uncertain",
            E::F64Be,
            at(t + 9_999, 0x4090_0000, Variant::Double(1.5)),
        ),
        (
            "timed-bad-null",
            E::F64Be,
            DataValue {
                status: Some(StatusCode::from(0x8005_0000)),
                ..DataValue::null()
            },
        ),
        (
            "timed-overflow",
            E::U64Be,
            at(t, 0x0000_0480, Variant::UInt64(3)),
        ),
        (
            "timed-overflow-unset-infotype",
            E::U64Be,
            at(t, 0x0000_0080, Variant::UInt64(4)),
        ),
        (
            "before-1970",
            E::F64Be,
            at(116_444_736_000_000_000 - 1, 0, Variant::Double(2.0)),
        ),
        ("null-time", E::F64Be, at(0, 0, Variant::Double(2.0))),
    ]
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[test]
fn sealed_readings_match_the_golden_recorded_before_the_move() {
    let ctx = ContextOwned::default();
    let received = Received {
        run: RunId::new(7),
        t_wall: TimestampMs::new(1_793_297_324_776),
        t_mono: MonoNs::new(42),
    };
    let mut out = String::new();
    for (name, configured, value) in corpus() {
        let channel = SourceChannel {
            device: DeviceId::new("opc-plc").unwrap(),
            adapter: "opcua".into(),
            address: ChannelAddress::new("nsu=http://microsoft.com/Opc/OpcPlc/;s=StepUp").unwrap(),
            encoding: configured,
        };
        let mapped = map_data_value(&value, &channel, received, &ctx.context()).unwrap();
        let r = &mapped.reading;
        let quality = r.source_quality.as_ref();
        out += &serde_json::json!({
            "case": name,
            "channel": r.channel.id().to_string(),
            "encoding": r.channel.encoding.name(),
            "payload": hex(r.payload.as_bytes()),
            "t_origin": r.t_origin.map(TimestampMs::get),
            "t_wall": r.t_wall.get(),
            "quality": quality.map(|q| q.class.code()),
            "status": quality.and_then(|q| q.native),
            "type_mismatch": mapped.type_mismatch,
            "overflow": mapped.server_overflow,
        })
        .to_string();
        out.push('\n');
    }
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/opcua-golden.jsonl");
    kyubi_clr::proof::golden(&path, &out).unwrap();
}

fn limits() -> kyubi_clr::Limits {
    serde_json::from_str(include_str!("../../../../config/translation/limits.json")).unwrap()
}

const NODE: &str = "nsu=http://microsoft.com/Opc/OpcPlc/;s=StepUp";

fn wires() -> Vec<kyubi_clr::profile::Wire> {
    use opcua::types::BinaryEncodable;
    let ctx = ContextOwned::default();
    corpus()
        .into_iter()
        .map(|(_, _, value)| kyubi_clr::profile::Wire {
            path: NODE.into(),
            bytes: value.encode_to_vec(&ctx.context()),
        })
        .collect()
}

#[tokio::test]
async fn the_language_calls_the_shared_translation_contract() {
    use kyubi_clr::{profile::Language, proof::Case};
    use kyubi_connectors::opcua::language::DataValueLanguage;
    use std::{io::Write, sync::Arc};
    let language = Arc::new(DataValueLanguage::new(limits()).unwrap());
    let source = SourceChannel {
        device: DeviceId::new("translation-reference").unwrap(),
        adapter: "opcua".into(),
        address: ChannelAddress::new(NODE).unwrap(),
        encoding: PayloadEncoding::F64Be,
    };
    // Every server value seals the same reading whether mapped directly or after a trip
    // through the language: decode, encode, decode.
    let ctx = ContextOwned::default();
    let received = Received {
        run: RunId::new(1),
        t_wall: TimestampMs::new(0),
        t_mono: MonoNs::new(0),
    };
    for wire in wires() {
        let model = language.decode(&wire).unwrap();
        let again = language.decode(&language.encode(&model).unwrap()).unwrap();
        assert_eq!(model.value.get(), again.value.get());
        assert_eq!(
            (model.time_ms, model.quality, model.status),
            (again.time_ms, again.quality, again.status)
        );
    }
    let case = Case::from_profile(language, wires(), source.clone(), limits()).unwrap();
    let store = kyubi_core::testing::InMemoryLogStore::new(kyubi_core::LogId::raw(
        kyubi_core::EdgeId::new("translation-reference").unwrap(),
    ));
    let mut file = tempfile::tempfile().unwrap();
    let measured = kyubi_clr::proof::contract(store, case, |wire| {
        // The reader's own step: decode from the server, map, and write the reading durably.
        use opcua::types::BinaryDecodable;
        let value = DataValue::decode(&mut wire.bytes.as_slice(), &ctx.context()).unwrap();
        let mapped = map_data_value(&value, &source, received, &ctx.context()).unwrap();
        file.write_all(mapped.reading.payload.as_bytes()).unwrap();
        file.sync_all().unwrap();
        Ok(())
    })
    .await
    .unwrap();
    let rating: toml::Value = toml::from_str(include_str!(
        "../../../../connectors/native-opcua/rating.toml"
    ))
    .unwrap();
    eprintln!(
        "opcua translation per message {:?} beside its rated {} values/s ({:?} per value)",
        measured.translation_per_message,
        rating["values_per_second"],
        std::time::Duration::from_secs(1)
            / u32::try_from(rating["values_per_second"].as_integer().unwrap()).unwrap()
    );
}

#[test]
fn hostile_wire_is_refused_and_never_a_crash() {
    use kyubi_clr::profile::{Language, Wire};
    use kyubi_connectors::opcua::language::DataValueLanguage;
    let mut small = limits();
    small.message_bytes = 64;
    let language = DataValueLanguage::new(small).unwrap();
    let good = wires().remove(0);
    let mut trailing = good.bytes.clone();
    trailing.push(0);
    let huge_string = {
        use opcua::types::BinaryEncodable;
        let ctx = ContextOwned::default();
        DataValue::value_only(Variant::String("x".repeat(1000).into()))
            .encode_to_vec(&ctx.context())
    };
    for (path, bytes) in [
        (NODE.to_owned(), vec![]),
        (NODE.to_owned(), vec![0xff; 40]),
        (NODE.to_owned(), trailing),
        (NODE.to_owned(), huge_string),
        (NODE.to_owned(), vec![0x01, 0x0c, 0xff, 0xff, 0xff, 0x7f]),
        ("ns=2;s=A".to_owned(), good.bytes.clone()),
        (
            "nsu=urn:x;s=A'; DROP TABLE readings;--".to_owned() + &"x".repeat(2000),
            good.bytes.clone(),
        ),
        ("../../etc/passwd".to_owned(), good.bytes.clone()),
        (String::new(), good.bytes.clone()),
    ] {
        assert!(
            language
                .decode(&Wire {
                    path: path.clone(),
                    bytes
                })
                .is_err(),
            "{path}"
        );
    }
    assert!(language.decode(&good).is_ok());
    let mut model = language.decode(&good).unwrap();
    model.value =
        serde_json::value::RawValue::from_string(r#"{"encoding":"json","value":{}}"#.into())
            .unwrap();
    assert!(language.encode(&model).is_err(), "OPC UA has no JSON value");
}
