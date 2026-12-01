//! The outbound CLR (hole 60): every sealed value reads back, every value kind is written by every
//! output form under its profile's rules, readings carry the context in force at their position,
//! context and fold records are written as what they are, any other record is refused, and the
//! audit set travels with each record.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use kyubi_adapter_contract::sample_reading::Sources;
use kyubi_clr::Error;
use kyubi_clr::output::{
    AddressPart, Addressing, Cell, ColumnType, Compiled, ContractRef, Escape, Formats,
    OutputRecord, Part, Parts, ReadContext, Refused, Role, Shape, encode_message, encode_metrics,
    encode_row, typed_from_sealed,
};
use kyubi_clr::seal::{Typed, seal};
use kyubi_context_contract::context_rows::{Definition, Snapshot, Thing};
use kyubi_core::*;

/// A load refused for exactly `why`.
#[track_caller]
fn refused<T: std::fmt::Debug>(result: Result<T, Error>, why: &str) {
    match result {
        Err(Error::Document(m)) if m == why => {}
        other => panic!("expected the document refused for {why:?}, got {other:?}"),
    }
}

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
        // The codec's own table, as the composition root injects it.
        .with_metric_datatypes(
            kyubi_sparkplug::DataType::value_kinds(),
            kyubi_sparkplug::DataType::property_kinds(),
        )
        .with_metric_codes(kyubi_sparkplug::DataType::codes())
}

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
    // A first record links to its log's genesis; the others' links are the chain's to check.
    Envelope::seal(SeqId::new(position).unwrap(), log().genesis(), record)
}

/// The reader of `log()` with no sample sources.
fn reader() -> ReadContext {
    ReadContext::new(log(), Sources::default())
}

/// The reader of `log()` with the shipped sample sources (the set the log view holds too).
fn samples() -> ReadContext {
    ReadContext::new(log(), Sources::shipped())
}

/// A reader whose context in force is `snapshot`, sealed at `position` of `log()`.
fn in_force(snapshot: &Snapshot, position: u64) -> ReadContext {
    let context = sealed_at(position, Record::of(snapshot).unwrap());
    let mut read = reader().with_snapshot(&log(), &context).unwrap();
    // In force once the log's next record links to it.
    read_with(&linked(&context, reading_record()), &mut read);
    read
}

/// The record after `before` in its chain.
fn linked(before: &Envelope, record: Record) -> Envelope {
    Envelope::seal(before.id().next().unwrap(), *before.hash(), record)
}

fn reading_record() -> Record {
    Record::RawPayload(raw(&Typed::F32(1.0), None, "fixture"))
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
    OutputRecord::from_envelope(envelope, contract(), read).unwrap()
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
        &mut reader(),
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
    Addressing {
        key: None,
        topic: Vec::new(),
        parts: None,
        each: None,
        escape: escape_of("native-mqtt"),
    }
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
    assert!(matches!(
        typed_from_sealed(PayloadEncoding::U64Be, &[1, 2, 3]),
        Err(Error::Wire("payload width does not match its encoding"))
    ));
    assert!(matches!(
        typed_from_sealed(PayloadEncoding::Bool, &[2]),
        Err(Error::Wire("a boolean payload is 0 or 1"))
    ));
    assert!(matches!(
        typed_from_sealed(PayloadEncoding::Utf8, &[0xff]),
        Err(Error::Wire("text payload is not UTF-8"))
    ));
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
    // The log by its name (what consumers key on) and by its genesis (which log of that name).
    assert_eq!(headers[0], ("kyubi-log", log().to_string()));
    assert_eq!(
        headers[1],
        ("kyubi-log-genesis", log().genesis().to_string())
    );
    assert_ne!(headers[0].1, headers[1].1);
    assert_eq!(headers[2], ("kyubi-position", "7".to_owned()));
    assert_eq!(headers[4], ("kyubi-format", "readable-json@2".to_owned()));
    assert_eq!(headers[5], ("kyubi-contract", "test-db@3".to_owned()));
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
    refused(
        formats().load(keep.as_bytes()),
        "JSON carries no non-finite numbers",
    );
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
    refused(
        formats().load(hex.as_bytes()),
        "a row value column's kind does not fit its type",
    );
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
    refused(
        formats().load(raw_text.as_bytes()),
        "a row value column's kind does not fit its type",
    );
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
    refused(
        formats().load(wrong.as_bytes()),
        "a metric datatype name is not one the codec writes",
    );
    // Without the codec's names nothing is taken on trust.
    let bare = Formats::new(&settings(), &root().join("context/languages")).unwrap();
    refused(
        bare.load(text.as_bytes()),
        "a metric datatype name is not one the codec writes",
    );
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
        "[[field]]\nname = \"origin_site\"\npart = \"site\"",
    );
    refused(
        formats().load(no_value.as_bytes()),
        "properties need the value metric they belong to",
    );
    // The specification has no bytes property.
    refused(
        formats().load(with("[[field]]\nname = \"evidence\"\npart = \"evidence\"\n").as_bytes()),
        "a metric property carries a kind the codec's properties cannot",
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
    refused(
        formats_with(&settings(), none.path()).load(text.as_bytes()),
        "the metric language has no numeric quality rule",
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
    let mut read = in_force(&snapshot, 1);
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
    let set = read_with(&sealed(Record::of(&snapshot).unwrap()), &mut reader());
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
    // No context at all: every context field, and the unit the reading lacks, is a recorded
    // loss, with why.
    let none = reading_at(2, &Typed::F32(1.0), &mut reader());
    let l = losses(&none);
    assert_eq!(l.len(), 5, "{l:?}");
    assert!(l.contains(&("readable.unit".into(), "no context is in force")));
    assert!(l.iter().all(|(_, why)| *why == "no context is in force"));
    // Read in log order: a context record sealed at 3 is in force from 4 on.
    let mut read = reader();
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
    let mut later = in_force(&snapshot("rev-9", "Now"), 50);
    let old = reading_at(6, &Typed::F32(1.0), &mut later);
    assert!(body(&old)["context"]["label"].is_null());
    let l = losses(&old);
    assert_eq!(l.len(), 5, "{l:?}");
    assert!(
        l.iter()
            .all(|(_, why)| *why == "the context in force at this position is not known")
    );
    // A point the context does not hold, and a reference that is not set: each said.
    let mut other = snapshot("rev-3", "Level");
    other.things[1].id = "someone-else".into();
    let mut read = in_force(&other, 1);
    let l = losses(&reading_at(2, &Typed::F32(1.0), &mut read));
    assert!(
        l.iter()
            .all(|(_, why)| *why == "the point is not in the context in force")
    );
    // Context comes only from sealed context records, and one whose reference is not set is
    // refused when it is sealed: it never reaches a reader.
    let mut unset = snapshot("rev-3", "Level");
    unset.things[1].fields.insert("asset".into(), None);
    assert!(matches!(
        Record::of(&unset),
        Err(DecodeError::InvalidValue(ValueError::RefusedByOwner { .. }))
    ));
    // The unit fallback is a context part like the others: a point without one is a loss.
    let mut no_unit = snapshot("rev-3", "Level");
    no_unit.things[1].fields.insert("unit".into(), None);
    let mut read = in_force(&no_unit, 1);
    let r = reading_at(2, &Typed::F32(1.0), &mut read);
    assert!(body(&r)["readable"]["unit"].is_null());
    assert_eq!(
        losses(&r),
        [(
            "readable.unit".to_owned(),
            "the context attribute is not set"
        )]
    );
}

#[test]
fn context_is_given_only_by_a_context_record_of_this_log_at_its_sealed_position() {
    let context = |position: u64| sealed_at(position, Record::of(&snapshot("r", "L")).unwrap());
    let wire = |r: Result<ReadContext, Error>| match r {
        Err(Error::Wire(why)) => why,
        other => panic!("expected a refusal, got {other:?}"),
    };
    // From another log: by the log named, or by a first record linked to another genesis.
    let other = LogId::raw(EdgeId::new("site-b").unwrap());
    assert_eq!(
        wire(reader().with_snapshot(&other, &context(3))),
        "the context record is from another log"
    );
    let foreign = Envelope::seal(
        SeqId::FIRST,
        other.genesis(),
        Record::of(&snapshot("r", "L")).unwrap(),
    );
    assert_eq!(
        wire(reader().with_snapshot(&log(), &foreign)),
        "the context record is from another log"
    );
    // A record that is not a context record gives no context.
    let reading = sealed_at(
        3,
        Record::RawPayload(raw(&Typed::Bool(true), None, "fixture")),
    );
    assert_eq!(
        wire(reader().with_snapshot(&log(), &reading)),
        "the record is not a context record"
    );
    // A position claimed out of order (at or before the context in force) is refused.
    let held = in_force(&snapshot("r", "L"), 5);
    assert_eq!(
        wire(held.clone().with_snapshot(&log(), &context(3))),
        "a context at or after this position is already in force"
    );
    assert_eq!(
        wire(held.clone().with_snapshot(&log(), &context(5))),
        "a context at or after this position is already in force"
    );
    // The position is the record's own: in force after it, not at it.
    let r = reading_at(5, &Typed::F32(1.0), &mut held.clone());
    assert!(body(&r)["context"]["label"].is_null());
    let r = reading_at(6, &Typed::F32(1.0), &mut held.clone());
    assert_eq!(body(&r)["context"]["label"], "L");
}

#[test]
fn a_given_context_is_in_force_only_when_the_log_links_to_it_and_never_blocks_the_log() {
    let context = || Record::of(&snapshot("r", "L")).unwrap();
    let why = |r: &OutputRecord| {
        encode_message(r, &profile("readable-json"), &no_address())
            .unwrap()
            .losses()
            .iter()
            .map(|l| l.reason)
            .collect::<std::collections::BTreeSet<_>>()
    };
    let unlinked = "the context given to the reader does not link to its log";
    // This log: a reading at 1, a reading at 2, a reading at 3.
    let a1 = sealed_at(1, reading_record());
    let a2 = linked(&a1, reading_record());
    let a3 = linked(&a2, reading_record());
    // The log's own context record at 2, given: in force once its next record links to it,
    // or once it is read itself.
    let real = linked(&a1, context());
    let mut read = reader().with_snapshot(&log(), &real).unwrap();
    let next = read_with(&linked(&real, reading_record()), &mut read);
    assert_eq!(body(&next)["context"]["label"], "L");
    let mut read = reader().with_snapshot(&log(), &real).unwrap();
    read_with(&real, &mut read);
    assert_eq!(
        body(&read_with(&linked(&real, reading_record()), &mut read))["context"]["label"],
        "L"
    );
    // A context record from another site's log at the same position, a hand-sealed context
    // record linked to this log's record 1, and a forged high position: none links to the
    // log's record 3, so none is ever in force and the readings say why.
    let other = LogId::raw(EdgeId::new("site-b").unwrap());
    let b1 = Envelope::seal(SeqId::FIRST, other.genesis(), reading_record());
    let foreign = linked(&b1, context());
    let forged = linked(&a1, context());
    let high = sealed_at(1_000_000, context());
    for given in [&foreign, &forged, &high] {
        let mut read = reader().with_snapshot(&log(), given).unwrap();
        let r = read_with(&a3, &mut read);
        assert!(body(&r)["context"]["label"].is_null());
        assert_eq!(why(&r), [unlinked].into(), "{given:?}");
    }
    // A forged high position blocks nothing: the log's own context record after it is in
    // force, read or given.
    let mut read = reader().with_snapshot(&log(), &high).unwrap();
    read_with(&a2, &mut read);
    let c3 = linked(&a2, context());
    read_with(&c3, &mut read);
    let r = read_with(&linked(&c3, reading_record()), &mut read);
    assert_eq!(body(&r)["context"]["label"], "L");
    let mut read = reader().with_snapshot(&log(), &high).unwrap();
    read_with(&a2, &mut read);
    let mut read = read.with_snapshot(&log(), &c3).unwrap();
    let r = read_with(&linked(&c3, reading_record()), &mut read);
    assert_eq!(body(&r)["context"]["label"], "L");
}

#[test]
fn context_paths_are_checked_against_the_context_model_when_a_profile_loads() {
    let text = profile_text("readable-json");
    let unknown = text.replace("path = \"asset.kind\"", "path = \"asset.colour\"");
    let not_in_model = "a context path is not in the context model";
    refused(formats().load(unknown.as_bytes()), not_in_model);
    let not_a_reference = text.replace("path = \"asset.kind\"", "path = \"label.kind\"");
    refused(formats().load(not_a_reference.as_bytes()), not_in_model);
    let unit = text.replace("unit = \"unit\"", "unit = \"units\"");
    refused(formats().load(unit.as_bytes()), not_in_model);
    // No context model: a profile that writes context does not load; one that does not, does.
    let bare = Formats::new(&settings(), &root().join("context/languages")).unwrap();
    refused(bare.load(text.as_bytes()), not_in_model);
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
    let r = read_with(&sealed(check), &mut reader());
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
    let r = read_with(&sealed(Record::of(&receipt).unwrap()), &mut reader());
    assert_eq!(r.message_count(), 42);
    assert_eq!(r.value(), Some(&Typed::F64(3.0)));
    assert_eq!(body(&r)["readable"]["messages"], 42);
}

#[test]
fn a_message_carries_its_addressing_values_and_a_missing_part_is_refused() {
    let addressing = Addressing {
        key: Some(AddressPart::record(Part::PointId)),
        topic: vec![
            AddressPart::record(Part::Site),
            AddressPart::record(Part::Point),
        ],
        parts: None,
        each: None,
        escape: escape_of("native-mqtt"),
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
        key: Some(AddressPart::record(Part::Unit)),
        topic: Vec::new(),
        parts: None,
        each: None,
        escape: escape_of("native-mqtt"),
    };
    assert!(matches!(
        encode_message(
            &record(&Typed::Bool(true)),
            &profile("readable-json"),
            &unit
        ),
        Err(Refused::Address("addressing part"))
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
    let mut read = samples();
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
        topic: vec![AddressPart::record(Part::SampleKey)],
        parts: None,
        each: None,
        escape: escape_of("native-mqtt"),
    };
    let m = encode_message(&r, &profile("readable-json"), &addressing).unwrap();
    assert_eq!(m.topic(), ["a%2Fb%2Bc%23d%25e%00".to_owned()]);
}

#[test]
fn a_sample_is_read_only_from_a_sample_source_and_keeps_its_key_status_and_quality_rules() {
    let doc = r#"{"key":"EX/Line1/Temp","value":21.5,"unit":"°C","time_ms":900,"quality":1,"status":["no_birth_seen"],"topic":"t"}"#;
    let sample = Typed::Json(doc.into());
    let envelope = sealed(Record::RawPayload(raw(&sample, None, "native-mqtt-in")));
    let mut read = samples();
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
    refused(
        formats().load(two.as_bytes()),
        "a row has at most one time column",
    );
    let untabled = text.replace("[tables]", "[not_tables]");
    refused(
        formats().load(untabled.as_bytes()),
        "write profile does not read",
    );
    let no_context_table = text.replace("context = \"context_sets\"\n", "");
    refused(
        formats().load(no_context_table.as_bytes()),
        "a row profile names its readings table, and a context, gaps or labels table when it writes those rows",
    );
    // Label rows: their own table, keyed by the measure, its language and the label's number;
    // only a labels table names a key, and a label row's own parts are never a reading's.
    let no_labels_table = text.replace("labels = \"labels\"\n", "");
    refused(
        formats().load(no_labels_table.as_bytes()),
        "a row profile names its readings table, and a context, gaps or labels table when it writes those rows",
    );
    let unkeyed = text.replace(
        "name = \"sequence\"\npart = \"label_sequence\"\ntype = \"u64\"\nkey = true",
        "name = \"sequence\"\npart = \"label_sequence\"\ntype = \"u64\"",
    );
    assert_ne!(unkeyed, text);
    let keyed_reading = text.replace(
        "name = \"measure_label\"\npart = \"measure_label\"\ntype = \"text\"\n[[field]]",
        "name = \"measure_label\"\npart = \"measure_label\"\ntype = \"text\"\nkey = true\n[[field]]",
    );
    assert_ne!(keyed_reading, text);
    for keyed in [unkeyed, keyed_reading] {
        refused(
            formats().load(keyed.as_bytes()),
            "a labels table is keyed by the measure, its language and the label's number, and only a labels table names a key",
        );
    }
    let label_part_in_reading = text.replace(
        "name = \"measure_label_source\"\npart = \"measure_label_source\"",
        "name = \"measure_label_source\"\npart = \"label_sequence\"",
    );
    assert_ne!(label_part_in_reading, text);
    refused(
        formats().load(label_part_in_reading.as_bytes()),
        "a field writes only its own record's parts (a reading's, a context set's or a gap's)",
    );
}

fn small_settings(max_record_bytes: usize) -> String {
    format!(
        "[limits]\nmax_fields = 64\nmax_depth = 4\nmax_profile_bytes = 65536\nmax_canonical_bytes = 262144\nmax_record_bytes = {max_record_bytes}\nmax_language_bytes = 65536\n"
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
    refused(
        load(&format!(
            "{}{}",
            head.replace("\"hex\"", "\"raw\""),
            field("a")
        )),
        "JSON carries no raw bytes",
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
    refused(
        formats().load(escape.as_bytes()),
        "a language name is a plain name",
    );
}

#[test]
fn the_key_and_topic_count_in_the_record_bound() {
    let languages = root().join("context/languages");
    let text = profile_text("readable-json");
    let sample = Typed::Json(format!(
        r#"{{"key":"{}","value":1,"topic":"t"}}"#,
        "k".repeat(400)
    ));
    let mut read = samples();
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
        key: Some(AddressPart::record(part)),
        topic: Vec::new(),
        parts: None,
        each: None,
        escape: escape_of("native-mqtt"),
    };
    assert!(matches!(
        encode_message(&r, &bound, &by_key(Part::SampleKey)),
        Err(Refused::TooLarge(..))
    ));
    let by_topic = Addressing {
        key: None,
        topic: vec![AddressPart::record(Part::SampleKey)],
        parts: None,
        each: None,
        escape: escape_of("native-mqtt"),
    };
    assert!(matches!(
        encode_message(&r, &bound, &by_topic),
        Err(Refused::TooLarge(..))
    ));
}

/// The hostile values every transport's escaping is proved against.
const HOSTILE: [&str; 8] = ["ns=2;s=x", "ä", "/", "+", "#", "?", " ", ".."];

/// A transport package's shipped addressing (`connectors/<package>/addressing.toml`): its
/// escape rule is its own data, never a rule the CLR holds.
fn shipped_addressing(package: &str) -> kyubi_clr::writer::ShapeAddressing {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../connectors")
        .join(package)
        .join("addressing.toml");
    toml::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn escape_of(package: &str) -> Escape {
    shipped_addressing(package).readings.escape
}

#[test]
fn each_transport_keeps_its_own_rule_as_data_and_refuses_what_it_cannot_hold() {
    let (mqtt, rest, kafka) = (
        escape_of("native-mqtt"),
        escape_of("native-webhook"),
        escape_of("native-kafka"),
    );
    // A topic level: every byte outside the unreserved set as %XX, as these topics always were;
    // never refused (`..` is a legal level, unchanged).
    let levels: Vec<String> = HOSTILE.iter().map(|v| mqtt.apply(v).unwrap()).collect();
    assert_eq!(
        levels,
        [
            "ns%3D2%3Bs%3Dx",
            "%C3%A4",
            "%2F",
            "%2B",
            "%23",
            "%3F",
            "%20",
            ".."
        ]
    );
    assert_eq!(mqtt.apply("Tank-1_a.b~c").unwrap(), "Tank-1_a.b~c");
    // A path segment: the same, and dot-segments and the empty segment are refused.
    for (value, escaped) in HOSTILE.iter().zip(&levels).take(7) {
        assert_eq!(rest.apply(value).as_ref(), Ok(escaped), "{value}");
    }
    let cannot_be = Refused::Escape("a value this transport's parts cannot be");
    for value in ["..", ".", ""] {
        assert_eq!(rest.apply(value), Err(cannot_be.clone()));
    }
    // A name with no escape: its legal set only, nothing rewritten; anything else refused.
    for value in &HOSTILE[..7] {
        assert_eq!(
            kafka.apply(value),
            Err(Refused::Escape(
                "a character this transport's parts cannot hold"
            )),
            "{value}"
        );
    }
    for value in ["..", ".", ""] {
        assert_eq!(kafka.apply(value), Err(cannot_be.clone()));
    }
    assert_eq!(kafka.apply("site-a.tank_1").as_deref(), Ok("site-a.tank_1"));
    assert_eq!(
        kafka.apply(&"a".repeat(250)),
        Err(Refused::Escape("a part over this transport's bound"))
    );
    assert_eq!(kafka.apply(&"a".repeat(249)).map(|n| n.len()), Ok(249));
}

#[test]
fn an_escape_is_data_checked_when_it_loads() {
    let load = |text: &str| toml::from_str::<Addressing>(text).map_err(|e| e.message().to_owned());
    for bad in [
        "escape = { keep = \"a-z\", other = \"percent\", max_bytes = 0 }\n",
        "escape = { keep = \"z-a\", other = \"percent\" }\n",
        "escape = { keep = \"ä\", other = \"percent\" }\n",
        "escape = { keep = \"a\", other = \"slug\" }\n",
        "escape = { keep = \"a\" }\n",
        "[[topic]]\npart = \"site\"\n",
    ] {
        assert!(load(bad).is_err(), "{bad}");
    }
    let one = load("escape = { keep = \"a-c\", other = \"refuse\" }\n").unwrap();
    assert_eq!(one.escape.apply("abc").as_deref(), Ok("abc"));
    assert!(one.escape.apply("abcd").is_err());
}

#[test]
fn the_transports_addressing_names_its_escape_and_an_unrepresentable_part_is_refused() {
    let sample = |key: &str| {
        Typed::Json(format!(
            r#"{{"key":{},"value":1,"topic":"t"}}"#,
            serde_json::to_string(key).unwrap()
        ))
    };
    let r = |key: &str| {
        read_with(
            &sealed(Record::RawPayload(raw(
                &sample(key),
                None,
                "native-mqtt-in",
            ))),
            &mut samples(),
        )
    };
    let by = |escape: Escape, parts: Option<Parts>| Addressing {
        key: None,
        topic: vec![AddressPart::record(Part::SampleKey)],
        parts,
        each: None,
        escape,
    };
    let json = profile("readable-json");
    let topic = |key: &str, escape: Escape| {
        encode_message(&r(key), &json, &by(escape, None)).map(|m| m.topic()[0].clone())
    };
    let cannot_be = Refused::Escape("a value this transport's parts cannot be");
    assert_eq!(topic("a b?", escape_of("native-mqtt")).unwrap(), "a%20b%3F");
    assert_eq!(
        topic("a b?", escape_of("native-webhook")).unwrap(),
        "a%20b%3F"
    );
    assert_eq!(topic("..", escape_of("native-webhook")), Err(cannot_be));
    // MQTT's context levels are written as they always were (raw), but a wildcard or NUL, which
    // no topic name holds, is refused whatever the rule keeps.
    let context = shipped_addressing("native-mqtt").context;
    assert_eq!(context.each.as_deref(), Some("asset"));
    assert_eq!(
        topic("Tank 1/ä%~", context.escape.clone()).unwrap(),
        "Tank 1/ä%~"
    );
    for wild in ["tank/+", "#", "a\u{0}b"] {
        assert_eq!(
            context.escape.apply(wild),
            Err(Refused::Escape(
                "a character this transport's parts can never hold"
            )),
            "{wild:?}"
        );
    }
    // A rule that keeps a character it refuses, or a per-thing set naming no type, never loads.
    assert!(
        toml::from_str::<Addressing>(
            "escape = { keep = \"a-z\", other = \"keep\", refuse_chars = \"a\" }\n"
        )
        .is_err()
    );
    assert!(
        toml::from_str::<Addressing>(
            "each = \"\"\nescape = { keep = \"a-z\", other = \"keep\" }\n"
        )
        .is_err()
    );
    let kafka = shipped_addressing("native-kafka").readings;
    assert_eq!(
        topic("tank.level", kafka.escape.clone()).unwrap(),
        "tank.level"
    );
    assert_eq!(
        topic("tank/level", kafka.escape.clone()),
        Err(Refused::Escape(
            "a character this transport's parts cannot hold"
        ))
    );
    // A transport that takes one part (its own `parts`): a second part is refused, and so is
    // none; when the addressing loads, and again for one built in code.
    let one = Refused::Escape("the addressing names a number of parts its transport does not take");
    let mut two = by(kafka.escape.clone(), kafka.parts);
    two.topic.push(AddressPart::record(Part::Site));
    assert_eq!(
        encode_message(&r("tank"), &json, &two).map(|m| m.topic().to_vec()),
        Err(one.clone())
    );
    let mut none = by(kafka.escape.clone(), kafka.parts);
    none.topic.clear();
    assert_eq!(
        encode_message(&r("tank"), &json, &none).map(|m| m.topic().to_vec()),
        Err(one.clone())
    );
    let rule = "parts = { min = 1, max = 1 }\nescape = { keep = \"a-z.\", other = \"refuse\" }\n";
    for parts in [
        "",
        "[[topic]]\npart = \"site\"\n[[topic]]\npart = \"point\"\n",
    ] {
        let e = toml::from_str::<Addressing>(&format!("{rule}{parts}")).unwrap_err();
        assert!(e.message().contains(&one.to_string()), "{e}");
    }
    // A topic from the transport's own setting is bound once, at open, under the same rule.
    let setting: Addressing =
        toml::from_str(&format!("{rule}[[topic]]\nsetting = \"topic\"\n")).unwrap();
    let bound = setting.bind(|_| Some("plant.readings".into())).unwrap();
    assert_eq!(
        encode_message(&r("tank"), &json, &bound).map(|m| m.topic().to_vec()),
        Ok(vec!["plant.readings".to_owned()])
    );
    assert_eq!(
        setting.bind(|_| Some("plant/readings".into())),
        Err(Refused::Escape(
            "a character this transport's parts cannot hold"
        ))
    );
    assert_eq!(setting.bind(|_| None), Err(Refused::Address("setting")));
    assert_eq!(
        encode_message(&r("tank"), &json, &setting).map(|m| m.topic().to_vec()),
        Err(Refused::Address("unbound setting"))
    );
    // The rule is the transport's data, and it has to name one.
    let missing = toml::from_str::<Addressing>("[[topic]]\npart = \"site\"\n").unwrap_err();
    assert!(missing.message().contains("escape"), "{missing}");
}
#[test]
fn each_sparkplug_datatype_fits_its_kind_as_written_and_bytes_follow_the_bytes_rule() {
    let text = profile_text("sparkplug-b");
    let swap = |from: &str, to: &str| {
        assert!(text.contains(from), "{from}");
        text.replace(from, to)
    };
    // A key that is no value kind, and a datatype that does not carry its kind.
    refused(
        formats().load(
            swap(
                "time = \"DateTime\"",
                "time = \"DateTime\"\nlabel = \"String\"",
            )
            .as_bytes(),
        ),
        "a metric datatype key is not a value kind or time",
    );
    let misfit = "a metric datatype does not carry its kind as the profile writes it";
    for (from, to) in [
        ("bool = \"Boolean\"", "bool = \"Int8\""),
        ("i8 = \"Int8\"", "i8 = \"Boolean\""),
        ("i64 = \"Int64\"", "i64 = \"DateTime\""),
        ("i16 = \"Int16\"", "i16 = \"Int32\""),
        ("time = \"DateTime\"", "time = \"Int64\""),
    ] {
        refused(formats().load(swap(from, to).as_bytes()), misfit);
    }
    // Never a Template: the codec writes no value as one.
    refused(
        formats().load(swap("i16 = \"Int16\"", "i16 = \"Template\"").as_bytes()),
        "a metric datatype name is not one the codec writes",
    );
    refused(
        formats().load(swap("int32 = \"Int32\"", "int32 = \"Int16\"").as_bytes()),
        "the quality property's datatype carries no Int32",
    );
    // Raw bytes are a Bytes metric; hex or base64 bytes are a String metric.
    refused(
        formats().load(swap("bytes = \"Bytes\"", "bytes = \"String\"").as_bytes()),
        misfit,
    );
    let base64 = swap("bytes = \"raw\"", "bytes = \"base64\"");
    refused(formats().load(base64.as_bytes()), misfit);
    let string = formats()
        .load(
            base64
                .replace("bytes = \"Bytes\"", "bytes = \"String\"")
                .as_bytes(),
        )
        .unwrap();
    let m = encode_metrics(&record(&Typed::Bytes(vec![0, 255])), &string).unwrap();
    assert_eq!(
        (m.metrics()[0].datatype(), m.metrics()[0].value()),
        (Some("String"), &Cell::Text("AP8=".into()))
    );
    refused(
        formats().load(swap("bytes = \"raw\"", "bytes = \"refuse\"").as_bytes()),
        "refused bytes name no metric datatype",
    );
}

#[test]
fn influx_rows_take_the_reading_time_and_bound_the_context_set_to_the_string_field_limit() {
    let influx = profile("influx-row");
    let time = |r: &kyubi_clr::output::TypedRow| {
        let t: Vec<_> = r
            .cells()
            .iter()
            .filter(|c| c.role() == Role::Time)
            .collect();
        assert_eq!(t.len(), 1);
        (t[0].name().to_owned(), t[0].cell().clone())
    };
    // The device clock, else the receipt clock.
    let row = encode_row(&record(&Typed::F64(1.0)), &influx).unwrap();
    assert_eq!(time(&row), ("time_ms".to_owned(), Cell::TimeMs(1000)));
    let mut no_clock = raw(&Typed::F64(1.0), None, "fixture");
    no_clock.t_origin = None;
    let r = read_with(&sealed(Record::RawPayload(no_clock)), &mut reader());
    assert_eq!(
        time(&encode_row(&r, &influx).unwrap()),
        ("time_ms".to_owned(), Cell::TimeMs(2000))
    );
    // A context set within 64 KB is written; over it, no value and a recorded loss, never cut.
    let set = |label: &str| {
        read_with(
            &sealed(Record::of(&snapshot("rev", label)).unwrap()),
            &mut reader(),
        )
    };
    let cell = |r: &kyubi_clr::output::TypedRow| {
        r.cells()
            .iter()
            .find(|c| c.name() == "context_set")
            .unwrap()
            .cell()
            .clone()
    };
    let small = encode_row(&set("Level"), &influx).unwrap();
    assert!(matches!(cell(&small), Cell::Text(_)));
    assert!(small.losses().is_empty());
    let big = encode_row(&set(&"x".repeat(70_000)), &influx).unwrap();
    assert_eq!(cell(&big), Cell::Null(ColumnType::Text));
    assert_eq!(big.losses()[0].field, "context_set");
    // The bound is a row text or bytes column's only.
    let text = profile_text("influx-row");
    refused(
        formats().load(
            text.replace("max_bytes = 65536", "max_bytes = 0")
                .as_bytes(),
        ),
        "only a row text or bytes column names a non-zero max_bytes",
    );
}

/// One InfluxDB line of `r` under influx-row, read back by the line protocol's own reader.
fn influx_line(r: &OutputRecord) -> (String, kyubi_clr::influx_line::Line) {
    let row = encode_row(r, &profile("influx-row")).unwrap();
    let text = kyubi_clr::influx_line::write(&row).unwrap();
    assert!(text.ends_with('\n'), "{text}");
    let line = kyubi_clr::influx_line::parse(text.strip_suffix('\n').unwrap())
        .unwrap()
        .unwrap();
    (text, line)
}

fn influx_field<'a>(
    line: &'a kyubi_clr::influx_line::Line,
    name: &str,
) -> Option<&'a kyubi_clr::influx_line::Value> {
    line.fields
        .iter()
        .find(|(n, _)| n == name)
        .map(|(_, v)| v.as_ref().unwrap())
}

#[test]
fn an_influx_row_is_one_line_its_wire_reads_back_with_the_audit_set() {
    let (_, line) = influx_line(&record(&Typed::F64(2.5)));
    assert_eq!(line.measurement, "readings");
    assert_eq!(line.tags["point"], "tank/level");
    assert_eq!(line.tags["point_id"], point_id());
    assert_eq!(line.tags["contract"], "test-db");
    // The sealed record identifies the point: a replay is the same point, two records never one.
    assert_eq!(line.tags["kyubi-position"], "7");
    assert_eq!(line.tags["kyubi-log-genesis"], log().genesis().to_string());
    let hash = sealed(Record::RawPayload(raw(
        &Typed::F64(2.5),
        Some(QualityClass::Good),
        "fixture",
    )))
    .hash()
    .to_string();
    assert_eq!(influx_field(&line, "kyubi-hash").unwrap().value, hash);
    assert_eq!(
        influx_field(&line, "kyubi-format").unwrap().value,
        "influx-row@3"
    );
    assert_eq!(
        influx_field(&line, "kyubi-log").unwrap().value,
        log().to_string()
    );
    assert_eq!(
        influx_field(&line, "kyubi-contract").unwrap().value,
        "test-db@3"
    );
    assert_eq!(influx_field(&line, "value_f64").unwrap().value, 2.5);
    assert_eq!(influx_field(&line, "quality").unwrap().kind, "i64");
    // The reading's time (the device clock) is the line's, in milliseconds; a null cell is not
    // written (line protocol has no null).
    assert_eq!(line.timestamp, Some(1000));
    assert!(influx_field(&line, "value_i64").is_none());
    assert!(!line.duplicated());
}

#[test]
fn every_value_kind_is_one_influx_field_of_its_own_type_and_reads_back_exactly() {
    let want: Vec<(Typed, &str, &str)> = vec![
        (Typed::Bool(true), "value_bool", "bool"),
        (Typed::I8(i8::MIN), "value_i64", "i64"),
        (Typed::U8(u8::MAX), "value_i64", "i64"),
        (Typed::I32(i32::MIN), "value_i64", "i64"),
        (Typed::U32(u32::MAX), "value_i64", "i64"),
        (Typed::I64(i64::MIN), "value_i64", "i64"),
        (Typed::U64(u64::MAX), "value_u64", "u64"),
        (Typed::F32(1.5), "value_f64", "f64"),
        (Typed::F64(-1e300), "value_f64", "f64"),
        (Typed::F64(f64::MIN_POSITIVE), "value_f64", "f64"),
        (
            Typed::Utf8("a \"q\" \\ , = \n\u{1F6E2}".into()),
            "value_text",
            "string",
        ),
        (Typed::Json(r#"{"a":1}"#.into()), "value_text", "string"),
        (Typed::Bytes(vec![0, 255, 7]), "value_bytes", "string"),
    ];
    for (value, field, kind) in want {
        let (text, line) = influx_line(&record(&value));
        let got = influx_field(&line, field).unwrap_or_else(|| panic!("{value:?}: {text}"));
        assert_eq!(got.kind, kind, "{value:?}");
        let exact = match &value {
            Typed::Bool(b) => serde_json::json!(b),
            Typed::I8(x) => serde_json::json!(x),
            Typed::U8(x) => serde_json::json!(x),
            Typed::I32(x) => serde_json::json!(x),
            Typed::U32(x) => serde_json::json!(x),
            Typed::I64(x) => serde_json::json!(x),
            Typed::U64(x) => serde_json::json!(x),
            Typed::F32(x) => serde_json::json!(f64::from(*x)),
            Typed::F64(x) => serde_json::json!(x),
            Typed::Utf8(s) | Typed::Json(s) => serde_json::json!(s),
            Typed::Bytes(_) => serde_json::json!("AP8H"),
            other => panic!("{other:?}"),
        };
        assert_eq!(got.value, exact, "{value:?}: {text}");
    }
    // NaN has no line protocol form: no value field and a recorded loss, never a refused write.
    let row = encode_row(&record(&Typed::F64(f64::NAN)), &profile("influx-row")).unwrap();
    assert!(row.losses().iter().any(|l| l.field == "value_f64"));
    let line = kyubi_clr::influx_line::write(&row).unwrap();
    assert!(!line.contains("value_f64"), "{line}");
}

#[test]
fn what_line_protocol_cannot_carry_is_refused_never_rewritten() {
    // A tag (the point's address) ending in a backslash or holding a line break, where the
    // address takes it at all.
    let mut refused_once = false;
    for address in ["tank\\", "tank\nlevel"] {
        let Ok(address) = ChannelAddress::new(address) else {
            continue;
        };
        let mut reading = raw(&Typed::F64(1.0), None, "fixture");
        reading.channel.address = address;
        let r = read_with(&sealed(Record::RawPayload(reading)), &mut reader());
        let row = encode_row(&r, &profile("influx-row")).unwrap();
        assert!(matches!(
            kyubi_clr::influx_line::write(&row),
            Err(Refused::Wire(_))
        ));
        refused_once = true;
    }
    assert!(refused_once, "no address reached the line writer");
    // Escaped names and tags read back exactly.
    let mut reading = raw(&Typed::F64(1.0), None, "fixture");
    reading.channel.address = ChannelAddress::new("tank 1,a=b").unwrap();
    let r = read_with(&sealed(Record::RawPayload(reading)), &mut reader());
    let (_, line) = influx_line(&r);
    assert_eq!(line.tags["point"], "tank 1,a=b");
    // A profile naming a cell like an audit entry would shadow the record's identity.
    let text = profile_text("influx-row").replace("name = \"unit\"", "name = \"kyubi-hash\"");
    let shadow = formats().load(text.as_bytes()).unwrap();
    let row = encode_row(&record(&Typed::F64(1.0)), &shadow).unwrap();
    assert_eq!(
        kyubi_clr::influx_line::write(&row),
        Err(Refused::Wire("a cell named like an audit entry"))
    );
}

#[test]
fn influx_writes_gaps_and_context_sets_and_declares_every_other_kind_not_sent() {
    let influx = profile("influx-row");
    let gap = read_with(
        &sealed(Record::DataGap(DataGap {
            channel: channel(PayloadEncoding::F32Be, "fixture").id(),
            last_seen: TimestampMs::new(500),
            detected_at: TimestampMs::new(900),
            cause: GapCause::Disconnected,
            lost: None,
        })),
        &mut reader(),
    );
    let (_, line) = influx_line(&gap);
    assert_eq!(line.measurement, "gaps");
    assert_eq!(line.timestamp, Some(900));
    assert_eq!(line.tags["point_id"], point_id());
    assert_eq!(influx_field(&line, "gap_from_ms").unwrap().value, 500);
    assert!(influx_field(&line, "gap_lost").is_none());
    let set = read_with(
        &sealed(Record::of(&snapshot("rev", "Level")).unwrap()),
        &mut reader(),
    );
    let (_, line) = influx_line(&set);
    assert_eq!(line.measurement, "context_sets");
    assert_eq!(influx_field(&line, "context_set").unwrap().kind, "string");
    let check = read_with(
        &sealed(Record::CheckResult {
            subject: RecordRef {
                log: log(),
                seq: SeqId::FIRST,
            },
            check: CheckId::new("range").unwrap(),
            outcome: CheckOutcome::Pass,
        }),
        &mut reader(),
    );
    assert!(matches!(
        influx.disposition(&check),
        kyubi_clr::output::Disposition::NotSent(_)
    ));
}

#[test]
fn sql_and_file_rows_write_gaps_to_their_own_table_and_declare_every_other_kind_not_sent() {
    // The same declarations as InfluxDB's: a gap is a row of the `gaps` table, every other kind
    // is named with why, so no record is confirmed with neither a row nor a declaration.
    let declared = |name: &str| profile(name).profile().not_sent.clone();
    for name in ["readable-row", "sql-row"] {
        let rows = profile(name);
        assert_eq!(declared(name), declared("influx-row"), "{name}");
        let gap = read_with(
            &sealed(Record::DataGap(DataGap {
                channel: channel(PayloadEncoding::F32Be, "fixture").id(),
                last_seen: TimestampMs::new(500),
                detected_at: TimestampMs::new(900),
                cause: GapCause::Disconnected,
                lost: Some(Lost {
                    values: 7,
                    first: TimestampMs::new(600),
                    last: TimestampMs::new(800),
                }),
            })),
            &mut reader(),
        );
        let row = encode_row(&gap, &rows).unwrap();
        assert_eq!(row.table(), "gaps", "{name}");
        let cell = |field: &str| {
            row.cells()
                .iter()
                .find(|c| c.name() == field)
                .map(|c| c.cell().clone())
        };
        assert_eq!(cell("gap_from_ms"), Some(Cell::TimeMs(500)), "{name}");
        assert_eq!(cell("gap_detected_ms"), Some(Cell::TimeMs(900)), "{name}");
        assert_eq!(cell("gap_lost"), Some(Cell::U64(7)), "{name}");
        assert_eq!(cell("point_id"), Some(Cell::Text(point_id())), "{name}");
        let check = read_with(
            &sealed(Record::CheckResult {
                subject: RecordRef {
                    log: log(),
                    seq: SeqId::FIRST,
                },
                check: CheckId::new("range").unwrap(),
                outcome: CheckOutcome::Pass,
            }),
            &mut reader(),
        );
        assert!(
            matches!(
                rows.disposition(&check),
                kyubi_clr::output::Disposition::NotSent(_)
            ),
            "{name}"
        );
    }
}

#[test]
fn every_row_profile_names_each_targets_type_for_every_column_and_no_integer_is_cut() {
    // Types that hold every u8 and every u64 exactly, per target (the targets' own documents).
    let holds_u8 = [
        "smallint",
        "TINYINT UNSIGNED",
        "SMALLINT",
        "INT32 (INTEGER(8, false))",
    ];
    let holds_u64 = [
        "numeric(20,0)",
        "BIGINT UNSIGNED",
        "DECIMAL(20,0)",
        "INT64 (INTEGER(64, false))",
        "unsigned",
    ];
    // Text types that hold every character, 4-byte UTF-8 included (MySQL's and MariaDB's utf8
    // is 3-byte utf8mb3, so their text names utf8mb4).
    let holds_text = [
        "text",
        "BYTE_ARRAY (STRING)",
        "LONGTEXT CHARACTER SET utf8mb4",
        "NVARCHAR(MAX)",
        "string",
    ];
    let targets: [(&str, &[&str]); 3] = [
        ("readable-row", &["parquet", "postgresql"]),
        ("sql-row", &["mariadb", "mysql", "sqlserver"]),
        ("influx-row", &["influxdb"]),
    ];
    for (name, names) in targets {
        let p = profile(name);
        let named: Vec<&str> = p.profile().native.keys().map(String::as_str).collect();
        assert_eq!(named, names, "{name}");
        for target in names {
            for f in p.profile().fields.iter().chain(&p.profile().context_fields) {
                let t = f.column_type.unwrap();
                let native = p
                    .native(target, t)
                    .unwrap_or_else(|| panic!("{name} {target} {t:?}"));
                match t {
                    ColumnType::U8 => assert!(holds_u8.contains(&native), "{target} {native}"),
                    ColumnType::U64 => assert!(holds_u64.contains(&native), "{target} {native}"),
                    ColumnType::Text => assert!(holds_text.contains(&native), "{target} {native}"),
                    _ => {}
                }
            }
        }
        // A 4-byte character (an emoji) is written as it is, to a type that holds it.
        let row = encode_row(&record(&Typed::Utf8("tank \u{1F6E2}".into())), &p).unwrap();
        let text = row
            .cells()
            .iter()
            .find(|c| c.name() == "value_text")
            .unwrap();
        assert_eq!(text.cell(), &Cell::Text("tank \u{1F6E2}".into()), "{name}");
        assert!(
            row.losses().iter().all(|l| l.field != "value_text"),
            "{name}"
        );
    }
    assert_eq!(
        profile("readable-row").native("postgresql", ColumnType::U8),
        Some("smallint")
    );
    assert_eq!(
        profile("sql-row").native("sqlserver", ColumnType::U64),
        Some("DECIMAL(20,0)")
    );
    // A target without a type for a declared column type does not load; nor a JSON native.
    let text = profile_text("readable-row");
    refused(
        formats().load(text.replace("u64 = \"numeric(20,0)\"\n", "").as_bytes()),
        "a target names no native type for a column type the profile declares",
    );
    refused(
        formats().load(
            text.replace("u8 = \"smallint\"", "u7 = \"smallint\"")
                .as_bytes(),
        ),
        "a native type is named for no column type",
    );
    let json = format!(
        "{}\n[native.x]\ntext = \"text\"\n",
        profile_text("readable-json")
    );
    refused(
        formats().load(json.as_bytes()),
        "only a row profile names native column types",
    );
}

#[test]
fn text_holding_nul_is_a_recorded_loss_where_the_target_text_cannot_hold_it() {
    let nul = Typed::Utf8("a\0b".into());
    let text = |row: &kyubi_clr::output::TypedRow| {
        row.cells()
            .iter()
            .find(|c| c.name() == "value_text")
            .unwrap()
            .cell()
            .clone()
    };
    // PostgreSQL text refuses NUL: no value and a recorded loss, never a failed insert.
    let row = encode_row(&record(&nul), &profile("readable-row")).unwrap();
    assert_eq!(text(&row), Cell::Null(ColumnType::Text));
    let lost: Vec<_> = row
        .losses()
        .iter()
        .filter(|l| l.field == "value_text")
        .map(|l| l.reason)
        .collect();
    assert_eq!(lost, ["the text holds NUL, which the target's text cannot"]);
    // Text without NUL is kept, and a profile that keeps NUL writes it as it is.
    let row = encode_row(&record(&Typed::Utf8("ab".into())), &profile("readable-row")).unwrap();
    assert_eq!(text(&row), Cell::Text("ab".into()));
    let row = encode_row(&record(&nul), &profile("sql-row")).unwrap();
    assert_eq!(text(&row), Cell::Text("a\0b".into()));
}

/// `snapshot` holding `extra` more points (and their pump) beside the reading's own: a plant
/// model the size of a large contract.
fn snapshot_of(extra: usize) -> Snapshot {
    let mut s = snapshot("v1", "Level");
    for n in 0..extra {
        s.things.push(Thing {
            entity: "point".into(),
            id: format!("extra-point-{n}"),
            fields: BTreeMap::from([
                ("asset".into(), Some("pump-1".into())),
                ("label".into(), Some(format!("Extra {n}"))),
                ("measure".into(), Some("level".into())),
                ("unit".into(), Some("m".into())),
            ]),
        });
    }
    s
}

/// What each family writes of `count` readings read under `snapshot`, and the least time over
/// `runs` runs it took.
fn written_under(
    snapshot: &Snapshot,
    profile: &Compiled,
    count: u64,
    runs: usize,
) -> (Vec<String>, std::time::Duration) {
    let mut best = std::time::Duration::MAX;
    let mut out = Vec::new();
    for _ in 0..runs {
        let mut read = in_force(snapshot, 1);
        out.clear();
        let started = std::time::Instant::now();
        for position in 3..3 + count {
            let r = reading_at(position, &Typed::F32(2.5), &mut read);
            out.push(match profile.profile().family {
                kyubi_clr::output::Family::Json => {
                    let m = encode_message(&r, profile, &no_address()).unwrap();
                    String::from_utf8(m.bytes().to_vec()).unwrap()
                }
                kyubi_clr::output::Family::Row => {
                    format!("{:?}", encode_row(&r, profile).unwrap().cells())
                }
                kyubi_clr::output::Family::Metrics => {
                    format!("{:?}", encode_metrics(&r, profile).unwrap().metrics())
                }
            });
        }
        best = best.min(started.elapsed());
    }
    (out, best)
}

/// Per record, what the writer costs does not grow with the plant model a contract maps: a
/// reading read under a context of 20,000 points is written exactly as under one of 10, in about
/// the same time, for every family (a lookup, never a walk over the model). Each record's
/// context is resolved through the index built once per context set.
#[test]
fn per_record_cost_is_independent_of_the_contract_size() {
    let (small, large) = (snapshot_of(10), snapshot_of(20_000));
    for name in ["readable-json", "readable-row", "influx-row", "sparkplug-b"] {
        let p = profile(name);
        let (a, small_time) = written_under(&small, &p, 400, 7);
        let (b, large_time) = written_under(&large, &p, 400, 7);
        assert_eq!(
            a, b,
            "{name}: the same record writes the same under any model size"
        );
        // Measured from 2,000 times the model: a walk over it would be thousands of times slower.
        assert!(
            large_time < small_time * 4,
            "{name}: {large_time:?} per 400 records under 20,000 points, {small_time:?} under 10"
        );
    }
}
