//! The export through the CLR writer: one file per table with rows, every column type to its
//! Arrow type, the profile's Parquet types held, the complete range or nothing, the same bytes
//! each time, bounded row groups over a long range, and text the target cannot hold a recorded
//! loss.
#![allow(clippy::unwrap_used)]

use std::{collections::BTreeMap, num::NonZeroUsize, ops::Range};

use arrow_array::{
    Array, BinaryArray, Int8Array, RecordBatch, StringArray, TimestampMillisecondArray, UInt64Array,
};
use arrow_schema::{DataType, TimeUnit};
use kyubi_clr::{
    seal::Typed,
    writer::{Writer, matrix, shipped_formats, shipped_profile},
};
use kyubi_core::{
    DataGap, DeviceId, Envelope, GapCause, Hash32, LogStore, MonoNs, Payload, PayloadEncoding,
    RawReading, Record, RunId, SeqId, TimestampMs,
    source_position::SourcePosition,
    testing::{InMemoryLogStore, sample_log},
};
use parquet::arrow::arrow_reader::ParquetRecordBatchReaderBuilder;

use crate::{Destination, ExportError, Exported, shipped_format, write_range, write_range_with};

/// Files kept in memory, each once it is finished.
#[derive(Default)]
struct Memory {
    created: Vec<String>,
    files: BTreeMap<String, Vec<u8>>,
}

impl Destination for Memory {
    type File = Vec<u8>;
    fn create(&mut self, table: &str) -> std::io::Result<Vec<u8>> {
        self.created.push(table.to_owned());
        Ok(Vec::new())
    }
    fn finish(&mut self, table: &str, file: Vec<u8>) -> std::io::Result<()> {
        self.files.insert(table.to_owned(), file);
        Ok(())
    }
}

/// No kind stays in force (the range is read from its own records only).
fn no_record_in_force(_: &kyubi_core::Kind) -> bool {
    false
}

fn rows(n: usize) -> NonZeroUsize {
    NonZeroUsize::new(n).unwrap()
}

/// `records` sealed in the sample log, with the range that holds them all.
async fn sealed(records: Vec<Record>) -> (InMemoryLogStore, Range<SeqId>) {
    let mut store = InMemoryLogStore::new(sample_log());
    let sealed = store.append(records).await.unwrap();
    let end = sealed.last().unwrap().id().next().unwrap();
    (store, SeqId::FIRST..end)
}

fn records(envelopes: &[Envelope]) -> Vec<Record> {
    envelopes.iter().map(|e| e.record().clone()).collect()
}

fn gap() -> Record {
    let time = TimestampMs::new(1_000);
    Record::DataGap(DataGap {
        channel: fixture_channel().id(),
        cause: GapCause::Disconnected,
        last_seen: time,
        detected_at: time,
        lost: None,
    })
}

fn fixture_channel() -> kyubi_core::SourceChannel {
    kyubi_core::SourceChannel {
        device: DeviceId::new("fixture").unwrap(),
        adapter: "fixture".into(),
        address: kyubi_core::ChannelAddress::new("temperature").unwrap(),
        encoding: PayloadEncoding::I64Be,
    }
}

fn read(bytes: &[u8]) -> Vec<RecordBatch> {
    ParquetRecordBatchReaderBuilder::try_new(bytes::Bytes::from(bytes.to_vec()))
        .unwrap()
        .build()
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

fn column<'a, T: 'static>(batch: &'a RecordBatch, name: &str) -> &'a T {
    batch
        .column_by_name(name)
        .unwrap_or_else(|| panic!("no column {name}"))
        .as_any()
        .downcast_ref::<T>()
        .unwrap_or_else(|| panic!("column {name} is of another type"))
}

async fn export(records: Vec<Record>, batch_rows: usize) -> (Exported, Memory) {
    let (store, range) = sealed(records).await;
    let mut memory = Memory::default();
    let exported = write_range(
        &store,
        range,
        rows(batch_rows),
        &shipped_format("readable-row").unwrap(),
        &no_record_in_force,
        &mut memory,
    )
    .await
    .unwrap();
    (exported, memory)
}

#[tokio::test]
async fn each_table_with_rows_is_one_file_of_the_profile_columns() {
    let mut log = records(&matrix::readings_in_context(&[
        Typed::I64(i64::MIN),
        Typed::F64(1.5),
    ]));
    log.push(gap());
    let (exported, memory) = export(log, 1).await;
    assert_eq!(
        exported.tables,
        [
            ("context_sets".to_owned(), 1),
            ("gaps".to_owned(), 1),
            ("readings".to_owned(), 2),
        ]
    );
    assert_eq!(
        memory.files.keys().collect::<Vec<_>>(),
        ["context_sets", "gaps", "readings"]
    );
    let readings = read(&memory.files["readings"]);
    let schema = readings[0].schema();
    for (name, kind) in [
        ("kyubi_position", DataType::UInt64),
        ("kyubi_hash", DataType::Utf8),
        ("kyubi_format", DataType::Utf8),
        ("value_i64", DataType::Int64),
        ("value_u64", DataType::UInt64),
        ("value_f64", DataType::Float64),
        ("quality", DataType::UInt8),
        (
            "source_time_ms",
            DataType::Timestamp(TimeUnit::Millisecond, Some("+00:00".into())),
        ),
    ] {
        assert_eq!(schema.field_with_name(name).unwrap().data_type(), &kind);
    }
    let positions: Vec<u64> = readings
        .iter()
        .flat_map(|b| column::<UInt64Array>(b, "kyubi_position").values().to_vec())
        .collect();
    assert_eq!(positions, [2, 3]);
    let format = column::<StringArray>(&readings[0], "kyubi_format").value(0);
    assert_eq!(format, shipped_format("readable-row").unwrap());
    let gaps = read(&memory.files["gaps"]);
    assert_eq!(
        column::<UInt64Array>(&gaps[0], "kyubi_position").value(0),
        4
    );
}

/// A row profile with one column of every column type, each taking its own value kind.
const EVERY_TYPE: &str = r#"
id = "every-type"
version = 1
label = "Every type"
family = "row"

[values]
large_integers = "number"
safe_integer_bits = 53
bytes = "raw"
json = "text"
non_finite = "keep"

[tables]
readings = "readings"

[native.parquet]
bool = "BOOLEAN"
i8 = "INT32 (INTEGER(8, true))"
i16 = "INT32 (INTEGER(16, true))"
i32 = "INT32"
i64 = "INT64"
u8 = "INT32 (INTEGER(8, false))"
u16 = "INT32 (INTEGER(16, false))"
u32 = "INT32 (INTEGER(32, false))"
u64 = "INT64 (INTEGER(64, false))"
f32 = "FLOAT"
f64 = "DOUBLE"
text = "BYTE_ARRAY (STRING)"
bytes = "BYTE_ARRAY"
time_ms = "INT64 (TIMESTAMP(MILLIS, true))"

[[field]]
name = "point_id"
part = "point_id"
type = "text"
role = "tag"
[[field]]
name = "v_bool"
part = "value"
type = "bool"
kinds = ["bool"]
[[field]]
name = "v_i8"
part = "value"
type = "i8"
kinds = ["i8"]
[[field]]
name = "v_i16"
part = "value"
type = "i16"
kinds = ["i16"]
[[field]]
name = "v_i32"
part = "value"
type = "i32"
kinds = ["i32"]
[[field]]
name = "v_i64"
part = "value"
type = "i64"
kinds = ["i64"]
[[field]]
name = "v_u8"
part = "value"
type = "u8"
kinds = ["u8"]
[[field]]
name = "v_u16"
part = "value"
type = "u16"
kinds = ["u16"]
[[field]]
name = "v_u32"
part = "value"
type = "u32"
kinds = ["u32"]
[[field]]
name = "v_u64"
part = "value"
type = "u64"
kinds = ["u64"]
[[field]]
name = "v_f32"
part = "value"
type = "f32"
kinds = ["f32"]
[[field]]
name = "v_f64"
part = "value"
type = "f64"
kinds = ["f64"]
[[field]]
name = "v_text"
part = "value"
type = "text"
kinds = ["text", "json"]
[[field]]
name = "v_bytes"
part = "value"
type = "bytes"
kinds = ["bytes"]
[[field]]
name = "time"
part = "source_time"
type = "time_ms"
role = "time"
"#;

#[tokio::test]
async fn every_column_type_round_trips_to_its_arrow_type() {
    let values = [
        Typed::Bool(true),
        Typed::I8(i8::MIN),
        Typed::I16(i16::MIN),
        Typed::I32(i32::MIN),
        Typed::I64(i64::MIN),
        Typed::U8(u8::MAX),
        Typed::U16(u16::MAX),
        Typed::U32(u32::MAX),
        Typed::U64(u64::MAX),
        Typed::F32(f32::NEG_INFINITY),
        Typed::F64(f64::MAX),
        Typed::Utf8("text".into()),
        Typed::Bytes(vec![0, 255]),
    ];
    let (store, range) = sealed(records(&matrix::readings(&sample_log(), &values))).await;
    let writer = Writer::load(&shipped_formats().unwrap(), EVERY_TYPE).unwrap();
    let mut memory = Memory::default();
    // One row group, so the file reads back as one batch.
    write_range_with(
        &store,
        range,
        rows(values.len()),
        writer,
        &no_record_in_force,
        &mut memory,
    )
    .await
    .unwrap();
    let batches = read(&memory.files["readings"]);
    let schema = batches[0].schema();
    for (name, kind) in [
        ("v_bool", DataType::Boolean),
        ("v_i8", DataType::Int8),
        ("v_i16", DataType::Int16),
        ("v_i32", DataType::Int32),
        ("v_i64", DataType::Int64),
        ("v_u8", DataType::UInt8),
        ("v_u16", DataType::UInt16),
        ("v_u32", DataType::UInt32),
        ("v_u64", DataType::UInt64),
        ("v_f32", DataType::Float32),
        ("v_f64", DataType::Float64),
        ("v_text", DataType::Utf8),
        ("v_bytes", DataType::Binary),
        (
            "time",
            DataType::Timestamp(TimeUnit::Millisecond, Some("+00:00".into())),
        ),
    ] {
        assert_eq!(
            schema.field_with_name(name).unwrap().data_type(),
            &kind,
            "{name}"
        );
    }
    assert_eq!(batches.len(), 1);
    let all = &batches[0];
    // Each value in its own column, exactly; the others of its row stay null.
    assert_eq!(column::<Int8Array>(all, "v_i8").value(1), i8::MIN);
    assert_eq!(
        column::<Int8Array>(all, "v_i8").null_count(),
        values.len() - 1
    );
    assert_eq!(column::<UInt64Array>(all, "v_u64").value(8), u64::MAX);
    assert_eq!(column::<StringArray>(all, "v_text").value(11), "text");
    assert_eq!(column::<BinaryArray>(all, "v_bytes").value(12), [0, 255]);
    let time = column::<TimestampMillisecondArray>(all, "time");
    assert_eq!(time.value(0), 1_700_000_000_000);
    assert_eq!(time.null_count(), 0);
}

#[tokio::test]
async fn a_profile_naming_another_parquet_type_is_refused() {
    let shipped = shipped_profile("readable-row").unwrap();
    let text = shipped.replace("u64 = \"INT64 (INTEGER(64, false))\"", "u64 = \"INT64\"");
    assert_ne!(text, shipped, "the fixture changes the profile");
    let writer = Writer::load(&shipped_formats().unwrap(), &text).unwrap();
    let (store, range) = sealed(records(&matrix::readings(&sample_log(), &[Typed::U64(1)]))).await;
    let mut memory = Memory::default();
    let result = write_range_with(
        &store,
        range,
        rows(1),
        writer,
        &no_record_in_force,
        &mut memory,
    )
    .await;
    assert!(
        matches!(&result, Err(ExportError::Profile(why)) if why.contains("INT64")),
        "{result:?}"
    );
    assert!(memory.files.is_empty());
}

#[tokio::test]
async fn a_refused_record_fails_the_whole_export() {
    let mut log = records(&matrix::readings(&sample_log(), &[Typed::I64(1)]));
    // A reading whose payload is not its encoding: three bytes for an eight-byte integer.
    let mut channel = fixture_channel();
    channel.encoding = PayloadEncoding::I64Be;
    log.push(Record::RawPayload(RawReading {
        channel,
        payload: Payload::from(vec![1, 2, 3]),
        run: RunId::new(1),
        t_wall: TimestampMs::new(1),
        t_mono: MonoNs::new(0),
        t_origin: None,
        source_id: None,
        source_quality: None,
        late: None,
    }));
    log.extend(records(&matrix::readings(&sample_log(), &[Typed::I64(2)])));
    let (store, range) = sealed(log).await;
    let mut memory = Memory::default();
    let result = write_range(
        &store,
        range,
        rows(1),
        &shipped_format("readable-row").unwrap(),
        &no_record_in_force,
        &mut memory,
    )
    .await;
    assert!(
        matches!(&result, Err(ExportError::Refused { at, .. }) if *at == SeqId::new(2).unwrap()),
        "{result:?}"
    );
    // The file begun for the first record is never finished: nothing to publish.
    assert!(memory.files.is_empty());
}

#[tokio::test]
async fn records_the_format_does_not_send_are_skipped() {
    let mut log = vec![Record::SourcePosition(SourcePosition {
        device: DeviceId::new("fixture").unwrap(),
        origin: Hash32::from_bytes([7; 32]),
        token: "bookmark".into(),
        at: TimestampMs::new(1),
    })];
    log.extend(records(&matrix::readings(&sample_log(), &[Typed::I64(1)])));
    let (exported, memory) = export(log, 8).await;
    assert_eq!(exported.not_sent, 1);
    assert_eq!(exported.tables, [("readings".to_owned(), 1)]);
    assert_eq!(memory.created, ["readings"]);
}

#[tokio::test]
async fn the_same_range_exports_the_same_bytes() {
    let mut log = records(&matrix::readings_in_context(&[
        Typed::F32(f32::NAN),
        Typed::Utf8("x".into()),
        Typed::Bytes(vec![1]),
    ]));
    log.push(gap());
    let (_, one) = export(log.clone(), 2).await;
    let (_, two) = export(log, 2).await;
    assert_eq!(one.files.len(), 3);
    assert_eq!(one.files, two.files);
}

#[tokio::test]
async fn a_long_range_is_written_in_bounded_row_groups() {
    let count = 10_000_usize;
    let batch = 64;
    let values: Vec<Typed> = (0..count)
        .map(|n| Typed::I64(i64::try_from(n).unwrap()))
        .collect();
    let (exported, memory) =
        export(records(&matrix::readings(&sample_log(), &values)), batch).await;
    assert_eq!(
        exported.tables,
        [("readings".to_owned(), u64::try_from(count).unwrap())]
    );
    let builder = ParquetRecordBatchReaderBuilder::try_new(bytes::Bytes::from(
        memory.files["readings"].clone(),
    ))
    .unwrap();
    let groups = builder.metadata().row_groups();
    assert_eq!(groups.len(), count.div_ceil(batch));
    assert!(
        groups
            .iter()
            .all(|g| usize::try_from(g.num_rows()).unwrap() <= batch)
    );
}

#[tokio::test]
async fn text_holding_nul_is_a_recorded_loss_not_a_failure() {
    // The same readings with and without NUL: the one value the target's text cannot hold is
    // one more value written as no value (the other losses are the fixture's missing context).
    let clean = [Typed::Utf8("ab".into()), Typed::Utf8("ok".into())];
    let (without, _) = export(records(&matrix::readings(&sample_log(), &clean)), 8).await;
    let values = [Typed::Utf8("a\0b".into()), Typed::Utf8("ok".into())];
    let (exported, memory) = export(records(&matrix::readings(&sample_log(), &values)), 8).await;
    let counted = |e: &Exported| e.lost.as_ref().map_or(0, |l| l.values);
    assert_eq!(counted(&exported), counted(&without) + 1);
    let readings = read(&memory.files["readings"]);
    let text = column::<StringArray>(&readings[0], "value_text");
    assert!(text.is_null(0));
    assert_eq!(text.value(1), "ok");
}

#[tokio::test]
async fn an_empty_range_is_refused() {
    let (store, _) = sealed(records(&matrix::readings(&sample_log(), &[Typed::I64(1)]))).await;
    let mut memory = Memory::default();
    let result = write_range(
        &store,
        SeqId::FIRST..SeqId::FIRST,
        rows(1),
        &shipped_format("readable-row").unwrap(),
        &no_record_in_force,
        &mut memory,
    )
    .await;
    assert!(matches!(result, Err(ExportError::Empty)), "{result:?}");
}

/// A range that starts after a context set resolves its readings against that set, as if the
/// log had been read from its start: the context set in force is found before the range, and
/// with no kind in force the same readings have no context (a recorded loss).
#[tokio::test]
async fn a_range_reads_against_the_context_in_force_where_it_starts() {
    let log = records(&matrix::readings_in_context(&[
        Typed::I64(1),
        Typed::I64(2),
    ]));
    let (store, range) = sealed(log).await;
    // From the first reading on: the context set is before the range.
    let start = range.start.next().unwrap();
    let in_force = |kind: &kyubi_core::Kind| {
        <kyubi_context_contract::context_rows::Snapshot as kyubi_core::RecordKind>::is(kind)
    };
    let machine = |in_force: &dyn Fn(&kyubi_core::Kind) -> bool| {
        let store = &store;
        let range = start..range.end;
        async move {
            let mut memory = Memory::default();
            let exported = write_range(
                store,
                range,
                rows(8),
                &shipped_format("readable-row").unwrap(),
                in_force,
                &mut memory,
            )
            .await
            .unwrap();
            let readings = read(&memory.files["readings"]);
            let column = column::<StringArray>(&readings[0], "machine");
            (
                (0..column.len())
                    .map(|n| (!column.is_null(n)).then(|| column.value(n).to_owned()))
                    .collect::<Vec<_>>(),
                exported.lost.is_some(),
            )
        }
    };
    let (resolved, lost) = machine(&in_force).await;
    assert_eq!(resolved.len(), 2);
    assert!(resolved.iter().all(Option::is_some), "{resolved:?}");
    assert!(!lost);
    let (unresolved, lost) = machine(&no_record_in_force).await;
    assert!(unresolved.iter().all(Option::is_none), "{unresolved:?}");
    assert!(
        lost,
        "a context path that does not resolve is a recorded loss"
    );
}
