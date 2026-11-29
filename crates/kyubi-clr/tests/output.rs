//! The outbound CLR (hole 60): every sealed value reads back, every value kind is written by every
//! output form under its profile's rules, readings carry the context in force at their position,
//! context and fold records are written as what they are, any other record is refused, and the
//! audit set travels with each record.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use kyubi_clr::output::{
    AddressPart, Addressing, Cell, ColumnType, Compiled, ContractRef, Formats, OutputRecord, Part,
    ReadContext, Refused, Role, Shape, encode_message, encode_metrics, encode_row,
    typed_from_sealed,
};
use kyubi_clr::seal::{Typed, seal};
use kyubi_context_contract::context_rows::{Definition, Snapshot, Thing};
use kyubi_core::*;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn settings() -> String {
    std::fs::read_to_string(root().join("config/output-formats.toml")).unwrap()
}

/// The shipped packs' context model (context/schema/common.toml shapes).
fn model() -> BTreeMap<String, Definition> {
    #[derive(serde::Deserialize)]
    struct Pack {
        shape: BTreeMap<String, Definition>,
    }
    let text = std::fs::read_to_string(root().join("context/schema/common.toml")).unwrap();
    toml::from_str::<Pack>(&text).unwrap().shape
}

fn formats_with(settings: &str, languages: &Path) -> Formats {
    Formats::new(settings, languages)
        .unwrap()
        .with_context_model(model())
        .with_sparkplug_datatypes(CODEC_DATATYPES)
}

/// The names the Sparkplug codec writes, as the composition root injects them
/// (`kyubi_sparkplug::DataType::names`; kyubi-sparkplug's own tests prove the
/// shipped profile loads under the codec's own list).
const CODEC_DATATYPES: [&str; 15] = [
    "Int8", "Int16", "Int32", "Int64", "UInt8", "UInt16", "UInt32", "UInt64", "Float", "Double",
    "Boolean", "String", "DateTime", "Bytes", "Template",
];

fn formats() -> Formats {
    formats_with(&settings(), &root().join("context/languages"))
}

fn profile_text(name: &str) -> String {
    std::fs::read_to_string(root().join("context/formats").join(format!("{name}.toml"))).unwrap()
}

fn profile(name: &str) -> Compiled {
    formats().load(profile_text(name).as_bytes()).unwrap()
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

fn channel(encoding: PayloadEncoding, adapter: &str) -> SourceChannel {
    SourceChannel {
        device: DeviceId::new("plc-1").unwrap(),
        adapter: adapter.into(),
        address: ChannelAddress::new("tank/level").unwrap(),
        encoding,
    }
}

fn raw(value: &Typed, quality: Option<QualityClass>, adapter: &str) -> RawReading {
    let (encoding, payload) = seal(value);
    RawReading {
        channel: channel(encoding, adapter),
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
    }
}

fn sealed_at(position: u64, record: Record) -> Envelope {
    Envelope::seal(
        SeqId::new(position).unwrap(),
        Hash32::from_bytes([0; 32]),
        record,
    )
}

fn sealed(record: Record) -> Envelope {
    sealed_at(7, record)
}

fn log() -> LogId {
    LogId::raw(EdgeId::new("site-a").unwrap())
}

fn contract() -> ContractRef {
    ContractRef {
        name: "test-db".into(),
        version: 3,
    }
}

fn read_with(envelope: &Envelope, read: &mut ReadContext) -> OutputRecord {
    OutputRecord::from_envelope(&log(), envelope, contract(), read).unwrap()
}

fn reading_at(position: u64, value: &Typed, read: &mut ReadContext) -> OutputRecord {
    read_with(
        &sealed_at(position, Record::RawPayload(raw(value, None, "fixture"))),
        read,
    )
}

fn record(value: &Typed) -> OutputRecord {
    read_with(
        &sealed(Record::RawPayload(raw(
            value,
            Some(QualityClass::Good),
            "fixture",
        ))),
        &mut ReadContext::new(),
    )
}

fn point_id() -> String {
    channel(PayloadEncoding::F32Be, "fixture").id().to_string()
}

fn site() -> String {
    sealed(Record::RawPayload(raw(&Typed::Bool(true), None, "fixture")))
        .site(&log())
        .unwrap()
        .to_string()
}

fn no_address() -> Addressing {
    Addressing::default()
}

fn json_body(value: &Typed) -> serde_json::Value {
    let m = encode_message(&record(value), &profile("readable-json"), &no_address()).unwrap();
    serde_json::from_slice(m.bytes()).unwrap()
}

fn body(r: &OutputRecord) -> serde_json::Value {
    let m = encode_message(r, &profile("readable-json"), &no_address()).unwrap();
    serde_json::from_slice(m.bytes()).unwrap()
}

/// A confirmed context: the reading's point (label `label`, unit `m`) on pump P-101.
fn snapshot(version: &str, label: &str) -> Snapshot {
    let mut snapshot = Snapshot::new(version.into(), 500);
    snapshot.schema = BTreeMap::from([
        (
            "asset".into(),
            Definition {
                attributes: BTreeMap::from([
                    ("label".into(), "text".into()),
                    ("kind".into(), "text".into()),
                ]),
                ..Definition::default()
            },
        ),
        (
            "point".into(),
            Definition {
                attributes: BTreeMap::from([
                    ("asset".into(), "short_text".into()),
                    ("label".into(), "text".into()),
                    ("measure".into(), "text".into()),
                    ("unit".into(), "text".into()),
                ]),
                references: BTreeMap::from([("asset".into(), "asset".into())]),
                ..Definition::default()
            },
        ),
    ]);
    snapshot.things = vec![
        Thing {
            entity: "asset".into(),
            id: "pump-1".into(),
            fields: BTreeMap::from([
                ("label".into(), Some("P-101".into())),
                ("kind".into(), Some("pump".into())),
            ]),
        },
        Thing {
            entity: "point".into(),
            id: point_id(),
            fields: BTreeMap::from([
                ("asset".into(), Some("pump-1".into())),
                ("label".into(), Some(label.into())),
                ("measure".into(), Some("level".into())),
                ("unit".into(), Some("m".into())),
            ]),
        },
    ];
    snapshot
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
fn the_json_message_is_byte_exact_in_profile_order_with_its_escapes() {
    let text = "a\"\\\u{1}\n";
    let m = encode_message(
        &record(&Typed::Utf8(text.into())),
        &profile("readable-json"),
        &no_address(),
    )
    .unwrap();
    let expected = format!(
        concat!(
            r#"{{"readable":{{"point":"tank/level","point_id":"{id}","device":"plc-1","#,
            r#""value":"a\"\\\u0001\n","value_kind":"text","quality":1,"unit":null,"#,
            r#""time":1000,"messages":1}},"#,
            r#""context":{{"label":null,"measure":null,"machine":null,"machine_kind":null}},"#,
            r#""site":"{site}","position":7,"contract":"test-db","contract_version":3}}"#
        ),
        id = point_id(),
        site = site()
    );
    assert_eq!(std::str::from_utf8(m.bytes()).unwrap(), expected);
    assert_eq!(m.content_type(), "application/json");
    let headers = m.audit().headers();
    assert_eq!(headers[1], ("kyubi-position", "7".to_owned()));
    assert_eq!(headers[3], ("kyubi-format", "readable-json@1".to_owned()));
    assert_eq!(headers[4], ("kyubi-contract", "test-db@3".to_owned()));
}

#[test]
fn the_json_message_writes_every_kind_exactly_by_its_rules() {
    let value = |v: Typed| json_body(&v)["readable"]["value"].clone();
    use serde_json::json;
    assert_eq!(value(Typed::Bool(true)), json!(true));
    assert_eq!(value(Typed::I8(i8::MIN)), json!(-128));
    assert_eq!(value(Typed::U8(u8::MAX)), json!(255));
    assert_eq!(value(Typed::I16(-2)), json!(-2));
    assert_eq!(value(Typed::U16(2)), json!(2));
    assert_eq!(value(Typed::I32(i32::MIN)), json!(i32::MIN));
    assert_eq!(value(Typed::U32(u32::MAX)), json!(u32::MAX));
    // Beyond 2^53 is text; within it a number.
    assert_eq!(value(Typed::I64(i64::MIN)), json!(i64::MIN.to_string()));
    assert_eq!(value(Typed::U64(u64::MAX)), json!(u64::MAX.to_string()));
    assert_eq!(value(Typed::U64(1 << 53)), json!(1u64 << 53));
    assert_eq!(value(Typed::F64(-0.25)), json!(-0.25));
    assert_eq!(value(Typed::Utf8("x".into())), json!("x"));
    assert_eq!(
        value(Typed::Json(r#"{"a":[1,2]}"#.into())),
        json!({"a": [1, 2]})
    );
    assert_eq!(value(Typed::Bytes(vec![0, 39, 92, 255])), json!("ACdc/w=="));
    // An embedded JSON value follows the large-integer rule too.
    assert_eq!(
        value(Typed::Json(format!(r#"{{"n":{}}}"#, u64::MAX))),
        json!({"n": u64::MAX.to_string()})
    );
}

#[test]
fn embedded_json_keeps_its_key_order_repeated_keys_and_every_digit() {
    let doc = r#"{"b":1,"a":2,"a":-3,"big":123456789012345678901234567890,"f":1.5e300,"s":"9007199254740993 \"x\"","l":[-9007199254740993, 9007199254740992]}"#;
    let m = encode_message(
        &record(&Typed::Json(doc.into())),
        &profile("readable-json"),
        &no_address(),
    )
    .unwrap();
    let body = std::str::from_utf8(m.bytes()).unwrap();
    let expected = r#""value":{"b":1,"a":2,"a":-3,"big":"123456789012345678901234567890","f":1.5e300,"s":"9007199254740993 \"x\"","l":["-9007199254740993", 9007199254740992]},"#;
    assert!(body.contains(expected), "{body}");
}

#[test]
fn an_f32_is_written_in_its_own_shortest_form() {
    let m = encode_message(
        &record(&Typed::F32(0.1)),
        &profile("readable-json"),
        &no_address(),
    )
    .unwrap();
    let body = std::str::from_utf8(m.bytes()).unwrap();
    assert!(body.contains(r#""value":0.1,"#), "{body}");
    assert!(!body.contains("0.10000000149011612"), "{body}");
}

#[test]
fn a_non_finite_number_is_no_value_in_json_and_recorded_as_a_loss_but_kept_where_it_is_carried() {
    let json = profile("readable-json");
    for v in [Typed::F64(f64::NAN), Typed::F32(f32::INFINITY)] {
        let m = encode_message(&record(&v), &json, &no_address()).unwrap();
        let body: serde_json::Value = serde_json::from_slice(m.bytes()).unwrap();
        assert!(body["readable"]["value"].is_null());
        let value: Vec<_> = m
            .losses()
            .iter()
            .filter(|l| l.field == "readable.value")
            .collect();
        assert_eq!(value.len(), 1, "{:?}", m.losses());
    }
    let row = encode_row(
        &record(&Typed::F64(f64::INFINITY)),
        &profile("readable-row"),
    )
    .unwrap();
    let f = row
        .cells()
        .iter()
        .find(|c| c.name() == "value_f64")
        .unwrap();
    assert_eq!(f.cell(), &Cell::F64(f64::INFINITY));
    assert!(row.losses().iter().all(|l| l.field != "value_f64"));
    let sp = encode_metrics(&record(&Typed::F32(f32::NAN)), &profile("sparkplug-b")).unwrap();
    assert!(matches!(sp.metrics()[0].value(), Cell::F32(x) if x.is_nan()));
    // A JSON profile cannot keep them.
    let keep =
        profile_text("readable-json").replace("non_finite = \"no_value\"", "non_finite = \"keep\"");
    assert!(formats().load(keep.as_bytes()).is_err());
}

#[test]
fn each_sql_target_writes_its_own_profile() {
    let cell = |row: &kyubi_clr::output::TypedRow, n: &str| {
        row.cells().iter().find(|c| c.name() == n).unwrap().clone()
    };
    // MySQL, MariaDB, SQL Server and InfluxDB hold no NaN: no value, recorded.
    for name in ["sql-row", "influx-row"] {
        let row = encode_row(&record(&Typed::F64(f64::NAN)), &profile(name)).unwrap();
        assert_eq!(
            cell(&row, "value_f64").cell(),
            &Cell::Null(ColumnType::F64),
            "{name}"
        );
        assert!(
            row.losses().iter().any(|l| l.field == "value_f64"),
            "{name}"
        );
    }
    // InfluxDB has no bytes and no 8-bit type: bytes are base64 text, every column is wider.
    let influx = profile("influx-row");
    let row = encode_row(&record(&Typed::Bytes(vec![0, 255])), &influx).unwrap();
    assert_eq!(cell(&row, "value_bytes").cell(), &Cell::Text("AP8=".into()));
    assert_eq!(cell(&row, "quality").cell(), &Cell::I64(1));
    assert!(row.cells().iter().all(|c| !matches!(
        c.column_type(),
        ColumnType::Bytes | ColumnType::U8 | ColumnType::I8
    )));
    // PostgreSQL and Parquet keep the raw bytes.
    let row = encode_row(
        &record(&Typed::Bytes(vec![0, 255])),
        &profile("readable-row"),
    )
    .unwrap();
    assert_eq!(cell(&row, "value_bytes").cell(), &Cell::Bytes(vec![0, 255]));
}

#[test]
fn every_row_column_has_a_fixed_type_and_role_and_the_value_goes_to_its_kind_column() {
    let row = profile("readable-row");
    let cells = |v: &Typed| encode_row(&record(v), &row).unwrap();
    let a = cells(&Typed::U64(u64::MAX));
    let b = cells(&Typed::I8(-1));
    // The same columns, of the same declared types, for every record.
    let shape = |r: &kyubi_clr::output::TypedRow| {
        r.cells()
            .iter()
            .map(|c| (c.name().to_owned(), c.column_type(), c.role()))
            .collect::<Vec<_>>()
    };
    assert_eq!(shape(&a), shape(&b));
    let get = |r: &kyubi_clr::output::TypedRow, n: &str| {
        r.cells()
            .iter()
            .find(|c| c.name() == n)
            .unwrap()
            .cell()
            .clone()
    };
    assert_eq!(get(&a, "value_u64"), Cell::U64(u64::MAX));
    assert_eq!(get(&a, "value_i64"), Cell::Null(ColumnType::I64));
    assert_eq!(get(&b, "value_i64"), Cell::I64(-1));
    assert_eq!(get(&b, "value_u64"), Cell::Null(ColumnType::U64));
    assert_eq!(get(&cells(&Typed::U32(7)), "value_i64"), Cell::I64(7));
    assert_eq!(get(&cells(&Typed::F32(1.5)), "value_f64"), Cell::F64(1.5));
    assert_eq!(
        get(&cells(&Typed::Json("[1]".into())), "value_text"),
        Cell::Text("[1]".into())
    );
    assert_eq!(
        get(&cells(&Typed::Bytes(vec![0, 255])), "value_bytes"),
        Cell::Bytes(vec![0, 255])
    );
    assert_eq!(get(&a, "source_time_ms"), Cell::TimeMs(1000));
    let roles: BTreeMap<_, _> = a
        .cells()
        .iter()
        .map(|c| (c.name().to_owned(), c.role()))
        .collect();
    assert_eq!(roles["point"], Role::Tag);
    assert_eq!(roles["source_time_ms"], Role::Time);
    assert_eq!(roles["value_f64"], Role::Field);
    // The row says its shape and table.
    assert_eq!((a.shape(), a.table()), (Shape::Reading, "readings"));
}

#[test]
fn a_bytes_column_is_declared_as_the_bytes_rule_writes_it() {
    let text = profile_text("readable-row");
    // Hex bytes into a bytes column: refused at load, never at the first record.
    let hex = text.replace("bytes = \"raw\"", "bytes = \"hex\"");
    assert!(formats().load(hex.as_bytes()).is_err());
    let declared = hex.replace(
        "name = \"value_bytes\"\npart = \"value\"\ntype = \"bytes\"",
        "name = \"value_bytes\"\npart = \"value\"\ntype = \"text\"",
    );
    let row = encode_row(
        &record(&Typed::Bytes(vec![0, 255])),
        &formats().load(declared.as_bytes()).unwrap(),
    )
    .unwrap();
    assert!(
        row.cells()
            .iter()
            .any(|c| c.cell() == &Cell::Text("00ff".into()))
    );
    // Raw bytes need a bytes column.
    let raw_text = text.replace(
        "name = \"value_bytes\"\npart = \"value\"\ntype = \"bytes\"",
        "name = \"value_bytes\"\npart = \"value\"\ntype = \"text\"",
    );
    assert!(formats().load(raw_text.as_bytes()).is_err());
}

#[test]
fn sparkplug_metrics_carry_datatype_names_source_time_null_and_the_language_quality() {
    let sp = profile("sparkplug-b");
    let list = encode_metrics(&record(&Typed::F64(2.5)), &sp).unwrap();
    assert_eq!(list.metrics().len(), 1, "only the value field is a metric");
    let m = &list.metrics()[0];
    assert_eq!((m.datatype(), m.value()), (Some("Double"), &Cell::F64(2.5)));
    assert_eq!(m.timestamp_ms(), Some(1000));
    assert!(!m.is_null());
    assert_eq!(m.properties()[0].name(), "Quality");
    assert_eq!(m.properties()[0].datatype(), "Int32");
    assert_eq!(m.properties()[0].value(), &Cell::I32(192));
    assert_eq!(
        encode_metrics(&record(&Typed::U64(u64::MAX)), &sp)
            .unwrap()
            .metrics()[0]
            .datatype(),
        Some("UInt64")
    );
    // Bytes go out as bytes under the Bytes datatype.
    let b = encode_metrics(&record(&Typed::Bytes(vec![1, 2])), &sp).unwrap();
    assert_eq!(
        (b.metrics()[0].datatype(), b.metrics()[0].value()),
        (Some("Bytes"), &Cell::Bytes(vec![1, 2]))
    );
    // The session gives aliases; nothing else changes.
    let aliased = list.aliased(|name| (name == "value").then_some(9));
    assert_eq!(aliased.metrics()[0].alias(), Some(9));
}

#[test]
fn a_sparkplug_profile_names_only_datatypes_the_codec_writes_and_refuses_what_it_cannot_carry() {
    let text = profile_text("sparkplug-b");
    // `time = "DateTime"` loads because the codec writes DateTime; an unknown name does not.
    assert!(formats().load(text.as_bytes()).is_ok());
    let wrong = text.replace("time = \"DateTime\"", "time = \"Datetime\"");
    assert!(formats().load(wrong.as_bytes()).is_err());
    // Without the codec's names nothing is taken on trust.
    let bare = Formats::new(&settings(), &root().join("context/languages")).unwrap();
    assert!(bare.load(text.as_bytes()).is_err());
    let with = |field: &str| format!("{text}\n{field}");
    // The value is a metric, never a property.
    let value_property = text.replace("role = \"metric\"", "role = \"property\"");
    assert!(matches!(
        formats().load(value_property.as_bytes()),
        Err(kyubi_clr::Error::Document(
            "the value is a metric, never a property"
        ))
    ));
    // A property belongs to the value metric: none without it.
    let no_value = text.replace(
        "[[field]]\nname = \"value\"\npart = \"value\"\nrole = \"metric\"",
        "[[field]]\nname = \"site\"\npart = \"site\"",
    );
    assert!(formats().load(no_value.as_bytes()).is_err());
    // The specification has no bytes property.
    assert!(
        formats()
            .load(with("[[field]]\nname = \"evidence\"\npart = \"evidence\"\n").as_bytes())
            .is_err()
    );
    // A property of its own natural type travels with the value metric.
    let site = formats()
        .load(with("[[field]]\nname = \"position\"\npart = \"position\"\n").as_bytes())
        .unwrap();
    let m = encode_metrics(&record(&Typed::Bool(true)), &site).unwrap();
    let p = m.metrics()[0].properties().last().unwrap();
    assert_eq!((p.name(), p.datatype()), ("position", "UInt64"));
}

fn languages_with(table: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("sparkplug-b.json"),
        format!(r#"{{"quality":[{{"property":"Q","table":{table}}}]}}"#),
    )
    .unwrap();
    dir
}

#[test]
fn a_sparkplug_profile_takes_its_quality_codes_from_the_language_only_and_its_fingerprint_covers_them()
 {
    let text = profile_text("sparkplug-b");
    // A language without a numeric quality rule is refused.
    let none = tempfile::tempdir().unwrap();
    std::fs::write(none.path().join("sparkplug-b.json"), r#"{"quality":[]}"#).unwrap();
    assert!(
        formats_with(&settings(), none.path())
            .load(text.as_bytes())
            .is_err()
    );
    let one = languages_with(r#"{"1":1,"2":2,"3":3}"#);
    let c = formats_with(&settings(), one.path())
        .load(text.as_bytes())
        .unwrap();
    let m = encode_metrics(&record(&Typed::Bool(true)), &c).unwrap();
    assert_eq!(m.metrics()[0].properties()[0].name(), "Q");
    assert_eq!(m.metrics()[0].properties()[0].value(), &Cell::I32(1));
    // The same profile over another table means something else: another fingerprint.
    let other = languages_with(r#"{"9":1,"2":2,"3":3}"#);
    let d = formats_with(&settings(), other.path())
        .load(text.as_bytes())
        .unwrap();
    assert_ne!(c.digest(), d.digest());
    let again = languages_with(r#"{"1":1,"2":2,"3":3}"#);
    let e = formats_with(&settings(), again.path())
        .load(text.as_bytes())
        .unwrap();
    assert_eq!(c.digest(), e.digest());
}

#[test]
fn readings_carry_their_confirmed_context_and_a_context_record_is_written_as_its_set() {
    let snapshot = snapshot("rev-4", "Level");
    let mut read = ReadContext::new().with_snapshot(&snapshot, 1);
    let reading = reading_at(7, &Typed::F32(1.0), &mut read);
    let json = profile("readable-json");
    let message = encode_message(&reading, &json, &no_address()).unwrap();
    let body: serde_json::Value = serde_json::from_slice(message.bytes()).unwrap();
    assert_eq!(
        body["context"],
        serde_json::json!({"label": "Level", "measure": "level", "machine": "P-101", "machine_kind": "pump"})
    );
    assert!(message.losses().is_empty(), "{:?}", message.losses());
    // A reading with no unit of its own takes its point's unit from the context.
    assert_eq!(body["readable"]["unit"], "m");
    // The context record itself: its set, never nulls.
    let set = read_with(
        &sealed(Record::of(&snapshot).unwrap()),
        &mut ReadContext::new(),
    );
    assert_eq!(set.shape(), Some(Shape::Context));
    let body: serde_json::Value =
        serde_json::from_slice(encode_message(&set, &json, &no_address()).unwrap().bytes())
            .unwrap();
    assert_eq!(body["context"]["version"], "rev-4");
    assert_eq!(body["context"]["valid_from"], 500);
    assert_eq!(body["context"]["things"], 2);
    assert_eq!(body["context"]["set"]["things"][0]["id"], "pump-1");
    assert!(body.get("readable").is_none());
    let row = encode_row(&set, &profile("readable-row")).unwrap();
    assert_eq!(row.cells()[0].cell(), &Cell::Text("rev-4".into()));
    assert_eq!((row.shape(), row.table()), (Shape::Context, "context_sets"));
    // A profile without context fields refuses a context record: a recorded loss, not nulls.
    assert_eq!(
        encode_metrics(&set, &profile("sparkplug-b")).unwrap_err(),
        Refused::Kind("context")
    );
}

#[test]
fn a_reading_resolves_against_the_context_in_force_at_its_position_and_never_a_silent_null() {
    let json = profile("readable-json");
    let losses = |r: &OutputRecord| {
        encode_message(r, &json, &no_address())
            .unwrap()
            .losses()
            .iter()
            .map(|l| (l.field.clone(), l.reason))
            .collect::<Vec<_>>()
    };
    // No context at all: every context field is a recorded loss, with why.
    let none = reading_at(2, &Typed::F32(1.0), &mut ReadContext::new());
    let l = losses(&none);
    assert_eq!(l.len(), 4, "{l:?}");
    assert!(l.iter().all(|(_, why)| *why == "no context is in force"));
    // Read in log order: a context record sealed at 3 is in force from 4 on.
    let mut read = ReadContext::new();
    let before = reading_at(2, &Typed::F32(1.0), &mut read);
    read_with(
        &sealed_at(3, Record::of(&snapshot("rev-1", "Level")).unwrap()),
        &mut read,
    );
    let after = reading_at(4, &Typed::F32(1.0), &mut read);
    assert!(body(&before)["context"]["label"].is_null());
    assert_eq!(body(&after)["context"]["label"], "Level");
    // A newer context record replaces it; an older one read later does not.
    read_with(
        &sealed_at(5, Record::of(&snapshot("rev-2", "Tank level")).unwrap()),
        &mut read,
    );
    read_with(
        &sealed_at(4, Record::of(&snapshot("rev-0", "Old")).unwrap()),
        &mut read,
    );
    assert_eq!(
        body(&reading_at(6, &Typed::F32(1.0), &mut read))["context"]["label"],
        "Tank level"
    );
    // The record read before the new set keeps the set in force at its position.
    assert_eq!(body(&after)["context"]["label"], "Level");
    // A replay of an old position never takes a later (read-time) context.
    let mut later = ReadContext::new().with_snapshot(&snapshot("rev-9", "Now"), 50);
    let old = reading_at(6, &Typed::F32(1.0), &mut later);
    assert!(body(&old)["context"]["label"].is_null());
    let l = losses(&old);
    assert_eq!(l.len(), 4, "{l:?}");
    assert!(
        l.iter()
            .all(|(_, why)| *why == "the context in force at this position is not known")
    );
    // A point the context does not hold, and a reference that is not set: each said.
    let mut other = snapshot("rev-3", "Level");
    other.things[1].id = "someone-else".into();
    let mut read = ReadContext::new().with_snapshot(&other, 1);
    let l = losses(&reading_at(2, &Typed::F32(1.0), &mut read));
    assert!(
        l.iter()
            .all(|(_, why)| *why == "the point is not in the context in force")
    );
    let mut unset = snapshot("rev-3", "Level");
    unset.things[1].fields.insert("asset".into(), None);
    let mut read = ReadContext::new().with_snapshot(&unset, 1);
    let l = losses(&reading_at(2, &Typed::F32(1.0), &mut read));
    assert!(l.contains(&(
        "context.machine".into(),
        "a reference on the context path is not set"
    )));
    assert!(!l.iter().any(|(f, _)| f == "context.label"));
}

#[test]
fn context_paths_are_checked_against_the_context_model_when_a_profile_loads() {
    let text = profile_text("readable-json");
    let unknown = text.replace("path = \"asset.kind\"", "path = \"asset.colour\"");
    assert!(formats().load(unknown.as_bytes()).is_err());
    let not_a_reference = text.replace("path = \"asset.kind\"", "path = \"label.kind\"");
    assert!(formats().load(not_a_reference.as_bytes()).is_err());
    let unit = text.replace("unit = \"unit\"", "unit = \"units\"");
    assert!(formats().load(unit.as_bytes()).is_err());
    // No context model: a profile that writes context does not load; one that does not, does.
    let bare = Formats::new(&settings(), &root().join("context/languages")).unwrap();
    assert!(bare.load(text.as_bytes()).is_err());
    assert!(
        bare.load(
            "id = \"x\"\nversion = 1\nlabel = \"x\"\nfamily = \"json\"\ncontent_type = \"a/b\"\n[values]\nlarge_integers = \"number\"\nsafe_integer_bits = 53\nbytes = \"hex\"\njson = \"text\"\nnon_finite = \"no_value\"\n[[field]]\nname = \"site\"\npart = \"site\"\n"
                .as_bytes()
        )
        .is_ok()
    );
}

#[test]
fn a_record_that_is_neither_a_reading_nor_a_context_set_is_refused_as_a_loss() {
    let check = Record::CheckResult {
        subject: RecordRef {
            log: log(),
            seq: SeqId::FIRST,
        },
        check: CheckId::new("range").unwrap(),
        outcome: CheckOutcome::Pass,
    };
    let r = read_with(&sealed(check), &mut ReadContext::new());
    assert_eq!(r.shape(), None);
    let refused = Refused::Kind("record");
    assert_eq!(
        encode_message(&r, &profile("readable-json"), &no_address()).unwrap_err(),
        refused
    );
    assert_eq!(
        encode_row(&r, &profile("readable-row")).unwrap_err(),
        refused
    );
    assert_eq!(
        encode_metrics(&r, &profile("sparkplug-b")).unwrap_err(),
        refused
    );
}

#[test]
fn a_fold_receipt_keeps_its_message_count() {
    let last = raw(&Typed::F64(3.0), Some(QualityClass::Good), "fixture");
    let receipt = kyubi_observation_contract::testing::receipt(last, 42);
    let r = read_with(
        &sealed(Record::of(&receipt).unwrap()),
        &mut ReadContext::new(),
    );
    assert_eq!(r.message_count(), 42);
    assert_eq!(r.value(), Some(&Typed::F64(3.0)));
    assert_eq!(body(&r)["readable"]["messages"], 42);
}

#[test]
fn a_message_carries_its_addressing_values_and_a_missing_part_is_refused() {
    let addressing = Addressing {
        key: Some(AddressPart {
            part: Part::PointId,
            path: None,
        }),
        topic: vec![
            AddressPart {
                part: Part::Site,
                path: None,
            },
            AddressPart {
                part: Part::Point,
                path: None,
            },
        ],
    };
    let m = encode_message(
        &record(&Typed::Bool(true)),
        &profile("readable-json"),
        &addressing,
    )
    .unwrap();
    assert_eq!(m.key(), Some(point_id().as_str()));
    // A topic part stays one level: separators and wildcards are escaped.
    assert_eq!(m.topic(), [site(), "tank%2Flevel".to_owned()]);
    let unit = Addressing {
        key: Some(AddressPart {
            part: Part::Unit,
            path: None,
        }),
        topic: Vec::new(),
    };
    assert!(matches!(
        encode_message(
            &record(&Typed::Bool(true)),
            &profile("readable-json"),
            &unit
        ),
        Err(Refused::Address(_))
    ));
}

#[test]
fn a_topic_part_escapes_every_wildcard_and_separator() {
    let sample = |key: &str| {
        Typed::Json(format!(
            r#"{{"key":{},"value":1,"topic":"t"}}"#,
            serde_json::to_string(key).unwrap()
        ))
    };
    let sources =
        std::fs::read_to_string(root().join("context/formats/sample-sources.toml")).unwrap();
    let mut read = ReadContext::new().with_sample_sources(&sources).unwrap();
    let r = read_with(
        &sealed(Record::RawPayload(raw(
            &sample("a/b+c#d%e\0"),
            None,
            "native-mqtt-in",
        ))),
        &mut read,
    );
    let addressing = Addressing {
        key: None,
        topic: vec![AddressPart {
            part: Part::SampleKey,
            path: None,
        }],
    };
    let m = encode_message(&r, &profile("readable-json"), &addressing).unwrap();
    assert_eq!(m.topic(), ["a%2Fb%2Bc%23d%25e%00".to_owned()]);
}

#[test]
fn a_sample_is_read_only_from_a_sample_source_and_keeps_its_key_status_and_quality_rules() {
    let doc = r#"{"key":"EX/Line1/Temp","value":21.5,"unit":"°C","time_ms":900,"quality":1,"status":["no_birth_seen"],"topic":"t"}"#;
    let sample = Typed::Json(doc.into());
    let envelope = sealed(Record::RawPayload(raw(&sample, None, "native-mqtt-in")));
    let sources =
        std::fs::read_to_string(root().join("context/formats/sample-sources.toml")).unwrap();
    let mut read = ReadContext::new().with_sample_sources(&sources).unwrap();
    let r = read_with(&envelope, &mut read);
    assert_eq!(r.value(), Some(&Typed::F64(21.5)));
    assert_eq!(r.unit(), Some("°C"));
    assert_eq!(r.sample_key(), Some("EX/Line1/Temp"));
    assert_eq!(r.status(), ["no_birth_seen".to_owned()]);
    // Read before its birth: at most uncertain, though the document said good.
    assert_eq!(r.quality(), Some(QualityClass::Uncertain.code()));
    // The source clock wins over the sample's own stamp when both exist.
    assert_eq!(r.source_time_ms(), Some(1000));
    // The same document from a source that is not a sample source stays a JSON value.
    let other = read_with(
        &sealed(Record::RawPayload(raw(&sample, None, "fixture"))),
        &mut read,
    );
    assert_eq!(other.value(), Some(&sample));
    // A quality that is no class is a recorded loss, never a guess.
    let bad = Typed::Json(r#"{"key":"k","value":1,"quality":0,"topic":"t"}"#.into());
    let r = read_with(
        &sealed(Record::RawPayload(raw(&bad, None, "native-mqtt-in"))),
        &mut read,
    );
    assert_eq!(r.quality(), None);
    let m = encode_message(&r, &profile("readable-json"), &no_address()).unwrap();
    assert_eq!(m.losses()[0].field, "readable.quality");
}

#[test]
fn the_fingerprint_is_the_canonical_form_without_the_label() {
    let a = profile("readable-json");
    let text = profile_text("readable-json");
    // Comments, line endings and the label do not change the fingerprint.
    let same = formats()
        .load(
            format!("# a comment\r\n{}", text.replace('\n', "\r\n"))
                .replace("label = \"Readable JSON\"", "label = \"Renamed\"")
                .as_bytes(),
        )
        .unwrap();
    assert_eq!(a.digest(), same.digest());
    let changed = formats()
        .load(
            text.replace("large_integers = \"text\"", "large_integers = \"number\"")
                .as_bytes(),
        )
        .unwrap();
    assert_ne!(a.digest(), changed.digest());
}

#[test]
fn a_row_has_one_time_column_per_shape_and_names_its_tables() {
    let text = profile_text("readable-row");
    let two = text.replace(
        "name = \"things\"\npart = \"context_things\"\ntype = \"u64\"",
        "name = \"things\"\npart = \"context_valid_from\"\ntype = \"time_ms\"\nrole = \"time\"",
    );
    assert_ne!(two, text);
    assert!(formats().load(two.as_bytes()).is_err());
    let untabled = text.replace("[tables]", "[not_tables]");
    assert!(formats().load(untabled.as_bytes()).is_err());
    let no_context_table = text.replace("context = \"context_sets\"\n", "");
    assert!(formats().load(no_context_table.as_bytes()).is_err());
}

fn small_settings(max_record_bytes: usize) -> String {
    format!(
        "[limits]\nmax_fields = 64\nmax_depth = 4\nmax_profile_bytes = 65536\nmax_record_bytes = {max_record_bytes}\nmax_language_bytes = 65536\n"
    )
}

#[test]
fn hostile_profiles_and_oversized_records_are_refused_within_their_bounds() {
    let languages = root().join("context/languages");
    let limited = formats_with(&small_settings(65_536), &languages);
    let load = |text: &str| limited.load(text.as_bytes());
    let head = "id = \"x\"
version = 1
label = \"x\"
family = \"json\"
content_type = \"application/json\"
[values]
large_integers = \"text\"
safe_integer_bits = 53
bytes = \"hex\"
json = \"text\"
non_finite = \"no_value\"
";
    let field = |name: &str| format!("[[field]]\nname = \"{name}\"\npart = \"site\"\n");
    // The head with one field is valid: each refusal below is for its own reason.
    assert!(load(&format!("{head}{}", field("a"))).is_ok());
    let many: String = (0..65).map(|i| field(&format!("f{i}"))).collect();
    assert!(matches!(
        load(&format!("{head}{many}")),
        Err(kyubi_clr::Error::Budget("write profile fields"))
    ));
    assert!(matches!(
        load(&format!("{head}{}", field("a.b.c.d.e"))),
        Err(kyubi_clr::Error::Budget("write profile nesting"))
    ));
    assert!(matches!(
        load(&format!("{head}{}{}", field("a"), field("a.b"))),
        Err(kyubi_clr::Error::Collision(_))
    ));
    // One object's fields are listed together: output order is the profile's.
    assert!(matches!(
        load(&format!(
            "{head}{}{}{}",
            field("a.x"),
            field("b"),
            field("a.y")
        )),
        Err(kyubi_clr::Error::Collision(_))
    ));
    // Raw bytes and kept non-finite numbers cannot go into JSON.
    assert!(
        load(&format!(
            "{}{}",
            head.replace("\"hex\"", "\"raw\""),
            field("a")
        ))
        .is_err()
    );
    let small = formats_with(&small_settings(64), &languages);
    let json = small
        .load(profile_text("readable-json").as_bytes())
        .unwrap();
    assert!(matches!(
        encode_message(&record(&Typed::Utf8("x".repeat(100))), &json, &no_address()),
        Err(Refused::TooLarge(_, 64))
    ));
    // The bound holds for rows and metrics too.
    let row = small.load(profile_text("readable-row").as_bytes()).unwrap();
    assert!(matches!(
        encode_row(&record(&Typed::Utf8("x".repeat(100))), &row),
        Err(Refused::TooLarge(_, 64))
    ));
    let sp = small.load(profile_text("sparkplug-b").as_bytes()).unwrap();
    assert!(matches!(
        encode_metrics(&record(&Typed::Bytes(vec![0; 100])), &sp),
        Err(Refused::TooLarge(_, 64))
    ));
    // A language is a plain name: no paths.
    let escape = profile_text("sparkplug-b").replace("\"sparkplug-b\"", "\"../x\"");
    assert!(formats().load(escape.as_bytes()).is_err());
}

#[test]
fn the_key_and_topic_count_in_the_record_bound() {
    let languages = root().join("context/languages");
    let text = profile_text("readable-json");
    let sample = Typed::Json(format!(
        r#"{{"key":"{}","value":1,"topic":"t"}}"#,
        "k".repeat(400)
    ));
    let sources =
        std::fs::read_to_string(root().join("context/formats/sample-sources.toml")).unwrap();
    let mut read = ReadContext::new().with_sample_sources(&sources).unwrap();
    let r = read_with(
        &sealed(Record::RawPayload(raw(&sample, None, "native-mqtt-in"))),
        &mut read,
    );
    let body = encode_message(&r, &profile("readable-json"), &no_address())
        .unwrap()
        .bytes()
        .len();
    let bound = formats_with(&small_settings(body + 100), &languages)
        .load(text.as_bytes())
        .unwrap();
    // The body alone fits.
    assert!(encode_message(&r, &bound, &no_address()).is_ok());
    let by_key = |part: Part| Addressing {
        key: Some(AddressPart { part, path: None }),
        topic: Vec::new(),
    };
    assert!(matches!(
        encode_message(&r, &bound, &by_key(Part::SampleKey)),
        Err(Refused::TooLarge(..))
    ));
    let by_topic = Addressing {
        key: None,
        topic: vec![AddressPart {
            part: Part::SampleKey,
            path: None,
        }],
    };
    assert!(matches!(
        encode_message(&r, &bound, &by_topic),
        Err(Refused::TooLarge(..))
    ));
}
