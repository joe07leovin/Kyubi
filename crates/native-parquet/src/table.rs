//! The archive's three kinds of Parquet part: a profile table's typed rows (from the CLR
//! writer's [`TypedRow`]s, typed by the profile's `[native.parquet]`), the `_ledger` and `_raw`.
//! Each part is encoded with pinned writer properties, so the same rows make the same bytes.
use crate::Result;
use arrow_array::{
    Array, ArrayRef, BinaryArray, BooleanArray, FixedSizeBinaryArray, RecordBatch, StringArray,
    builder::{
        BinaryBuilder, BooleanBuilder, FixedSizeBinaryBuilder, Float32Builder, Float64Builder,
        Int8Builder, Int16Builder, Int32Builder, Int64Builder, ListBuilder, StringBuilder,
        StructBuilder, TimestampMillisecondBuilder, UInt8Builder, UInt16Builder, UInt32Builder,
        UInt64Builder,
    },
    cast::AsArray,
    types::{
        Float32Type, Float64Type, Int8Type, Int16Type, Int32Type, Int64Type,
        TimestampMillisecondType, UInt8Type, UInt16Type, UInt32Type, UInt64Type,
    },
};
use arrow_schema::{DataType, Field, Fields, Schema, TimeUnit};
use bytes::Bytes;
use kyubi_clr::output::{Cell, ColumnType, TypedRow};
use parquet::{
    arrow::{ArrowWriter, arrow_reader::ParquetRecordBatchReaderBuilder},
    file::{metadata::KeyValue, properties::WriterProperties},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, sync::Arc};

/// The file key that names a data part's canonical columns (name and column type, in profile
/// order): what `row_sha` is computed over, read the same way by the offline check.
pub(crate) const COLUMNS_KEY: &str = "kyubi.columns";
/// The file key that names the table a part holds.
pub(crate) const TABLE_KEY: &str = "kyubi.table";

/// How parts are written: package data (`connectors/native-parquet/archive.toml`).
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Encoding {
    created_by: String,
    /// The audit header holding the row's position.
    pub position: String,
    /// The audit header holding the row's sealed hash.
    pub hash: String,
    audit: BTreeMap<String, String>,
}

impl Encoding {
    pub fn shipped() -> Result<Self> {
        let text = kyubi_sink_process::data::text(
            "archive.toml",
            include_str!("../../../connectors/native-parquet/archive.toml"),
        )?;
        let encoding: Self = toml::from_str(&text)?;
        ensure!(
            encoding.audit.contains_key(&encoding.position)
                && encoding.audit.contains_key(&encoding.hash),
            "The archive's audit columns name no position or hash"
        );
        for word in encoding.audit.values() {
            arrow_type(word)?;
        }
        Ok(encoding)
    }

    fn properties(&self, kv: Vec<KeyValue>) -> WriterProperties {
        WriterProperties::builder()
            .set_created_by(self.created_by.clone())
            .set_key_value_metadata(Some(kv))
            .build()
    }

    /// The audit header `name` as its column name.
    pub fn column(name: &str) -> String {
        name.replace('-', "_")
    }

    pub fn write(&self, batch: &RecordBatch, kv: Vec<KeyValue>) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        let mut writer = ArrowWriter::try_new(&mut out, batch.schema(), Some(self.properties(kv)))?;
        writer.write(batch)?;
        writer.close()?;
        Ok(out)
    }

    /// The typed rows of one table as one batch, columns typed by `types` (the profile's
    /// `[native.parquet]`, by column type), the audit set after them, with the file keys that
    /// name its canonical columns and table.
    pub fn data_batch(
        &self,
        table: &str,
        rows: &[&TypedRow],
        types: &BTreeMap<String, DataType>,
    ) -> Result<(RecordBatch, Vec<KeyValue>)> {
        let first = rows.first().ok_or("An empty part")?;
        let canonical: Vec<(String, ColumnType)> = first
            .cells()
            .iter()
            .map(|c| (c.name().to_owned(), c.column_type()))
            .collect();
        let mut fields = Vec::new();
        let mut arrays: Vec<ArrayRef> = Vec::new();
        for (index, (name, column)) in canonical.iter().enumerate() {
            let ty = types
                .get(&type_name(*column)?)
                .ok_or("The format names no Parquet type for a column")?;
            let mut cells = Vec::with_capacity(rows.len());
            for row in rows {
                let cell = row.cells().get(index).ok_or("Rows of one table differ")?;
                ensure!(cell.name() == name, "Rows of one table differ");
                cells.push(cell.cell());
            }
            let array = array_of(ty, &cells)?;
            fields.push(Field::new(name, array.data_type().clone(), true));
            arrays.push(array);
        }
        for (header, word) in &self.audit {
            let ty = arrow_type(word)?;
            let mut cells = Vec::with_capacity(rows.len());
            for row in rows {
                let value = row
                    .audit()
                    .headers()
                    .into_iter()
                    .find(|(h, _)| h == header)
                    .map(|(_, v)| v)
                    .ok_or("The audit set names no such header")?;
                cells.push(text_as(&ty, value)?);
            }
            let array = array_of(&ty, &cells.iter().collect::<Vec<_>>())?;
            fields.push(Field::new(
                Self::column(header),
                array.data_type().clone(),
                false,
            ));
            arrays.push(array);
        }
        let batch = RecordBatch::try_new(Arc::new(Schema::new(fields)), arrays)?;
        let columns: Vec<(String, String)> = canonical
            .iter()
            .map(|(n, t)| Ok((n.clone(), type_name(*t)?)))
            .collect::<Result<_>>()?;
        Ok((
            batch,
            vec![
                KeyValue::new(COLUMNS_KEY.into(), serde_json::to_string(&columns)?),
                KeyValue::new(TABLE_KEY.into(), table.to_owned()),
            ],
        ))
    }

    pub fn ledger_batch(&self, rows: &[LedgerRow]) -> Result<(RecordBatch, Vec<KeyValue>)> {
        let mut position = UInt64Builder::new();
        let mut hash = FixedSizeBinaryBuilder::new(32);
        let mut prev = FixedSizeBinaryBuilder::new(32);
        let mut kind = UInt8Builder::new();
        let mut disposition = UInt8Builder::new();
        let mut table = StringBuilder::new();
        let mut why = StringBuilder::new();
        let mut format = StringBuilder::new();
        let loss_fields = Fields::from(vec![
            Field::new("field", DataType::Utf8, false),
            Field::new("why", DataType::Utf8, false),
        ]);
        let mut losses = ListBuilder::new(StructBuilder::new(
            loss_fields,
            vec![
                Box::new(StringBuilder::new()),
                Box::new(StringBuilder::new()),
            ],
        ));
        let mut row_sha = FixedSizeBinaryBuilder::new(32);
        for r in rows {
            position.append_value(r.position);
            hash.append_value(r.hash)?;
            prev.append_value(r.prev_hash)?;
            kind.append_value(r.kind);
            disposition.append_value(r.disposition as u8);
            table.append_option(r.table.as_deref());
            why.append_option(r.why.as_deref());
            format.append_value(&r.format);
            let items = losses.values();
            for (field, reason) in &r.losses {
                items
                    .field_builder::<StringBuilder>(0)
                    .ok_or("Loss builder")?
                    .append_value(field);
                items
                    .field_builder::<StringBuilder>(1)
                    .ok_or("Loss builder")?
                    .append_value(reason);
                items.append(true);
            }
            losses.append(true);
            match r.row_sha {
                Some(sha) => row_sha.append_value(sha)?,
                None => row_sha.append_null(),
            }
        }
        let arrays: Vec<(&str, ArrayRef, bool)> = vec![
            ("position", Arc::new(position.finish()), false),
            ("hash", Arc::new(hash.finish()), false),
            ("prev_hash", Arc::new(prev.finish()), false),
            ("kind", Arc::new(kind.finish()), false),
            ("disposition", Arc::new(disposition.finish()), false),
            ("table", Arc::new(table.finish()), true),
            ("why", Arc::new(why.finish()), true),
            ("format", Arc::new(format.finish()), false),
            ("losses", Arc::new(losses.finish()), true),
            ("row_sha", Arc::new(row_sha.finish()), true),
        ];
        self.own(crate::LEDGER, arrays)
    }

    pub fn raw_batch(&self, rows: &[RawRow]) -> Result<(RecordBatch, Vec<KeyValue>)> {
        let mut position = UInt64Builder::new();
        let mut hash = FixedSizeBinaryBuilder::new(32);
        let mut chunk = UInt16Builder::new();
        let mut bytes = BinaryBuilder::new();
        for r in rows {
            position.append_value(r.position);
            hash.append_value(r.hash)?;
            chunk.append_value(r.chunk);
            bytes.append_value(&r.bytes);
        }
        self.own(
            crate::RAW,
            vec![
                ("position", Arc::new(position.finish()), false),
                ("hash", Arc::new(hash.finish()), false),
                ("chunk", Arc::new(chunk.finish()), false),
                ("bytes", Arc::new(bytes.finish()), false),
            ],
        )
    }

    fn own(
        &self,
        table: &str,
        arrays: Vec<(&str, ArrayRef, bool)>,
    ) -> Result<(RecordBatch, Vec<KeyValue>)> {
        let fields: Vec<Field> = arrays
            .iter()
            .map(|(n, a, null)| Field::new(*n, a.data_type().clone(), *null))
            .collect();
        let batch = RecordBatch::try_new(
            Arc::new(Schema::new(fields)),
            arrays.into_iter().map(|(_, a, _)| a).collect(),
        )?;
        Ok((
            batch,
            vec![KeyValue::new(TABLE_KEY.into(), table.to_owned())],
        ))
    }
}

/// The Arrow type for a Parquet type as the profile and the package write it: a physical type
/// with an optional logical type, e.g. `INT32 (INTEGER(8, false))`,
/// `INT64 (TIMESTAMP(MILLIS, true))`, `BYTE_ARRAY (STRING)`. Parquet's own grammar, read here.
pub(crate) fn arrow_type(word: &str) -> Result<DataType> {
    let word = word.trim();
    let (physical, logical) = match word.split_once('(') {
        Some((p, rest)) => (
            p.trim(),
            Some(
                rest.trim()
                    .strip_suffix(')')
                    .ok_or("A Parquet type does not read")?
                    .trim(),
            ),
        ),
        None => (word, None),
    };
    let args = |l: &str, name: &str| -> Option<Vec<String>> {
        let inner = l
            .strip_prefix(name)?
            .trim()
            .strip_prefix('(')?
            .strip_suffix(')')?;
        Some(
            inner
                .split(',')
                .map(|a| a.trim().to_ascii_lowercase())
                .collect(),
        )
    };
    Ok(match (physical, logical) {
        ("BOOLEAN", None) => DataType::Boolean,
        ("INT32", None) => DataType::Int32,
        ("INT64", None) => DataType::Int64,
        ("FLOAT", None) => DataType::Float32,
        ("DOUBLE", None) => DataType::Float64,
        ("BYTE_ARRAY", None) => DataType::Binary,
        ("BYTE_ARRAY", Some("STRING")) => DataType::Utf8,
        ("INT32" | "INT64", Some(l)) if l.starts_with("INTEGER") => {
            let a = args(l, "INTEGER").ok_or("A Parquet integer type does not read")?;
            let bits: u8 = a.first().ok_or("Bits")?.parse()?;
            let signed = match a.get(1).map(String::as_str) {
                Some("true") => true,
                Some("false") => false,
                _ => return Err("A Parquet integer type names no sign".into()),
            };
            let fits = if physical == "INT32" {
                bits <= 32
            } else {
                bits == 64
            };
            ensure!(
                fits,
                "A Parquet integer type is wider than its physical type"
            );
            match (bits, signed) {
                (8, true) => DataType::Int8,
                (16, true) => DataType::Int16,
                (32, true) => DataType::Int32,
                (64, true) => DataType::Int64,
                (8, false) => DataType::UInt8,
                (16, false) => DataType::UInt16,
                (32, false) => DataType::UInt32,
                (64, false) => DataType::UInt64,
                _ => return Err("A Parquet integer type of another width".into()),
            }
        }
        ("INT64", Some(l)) if l.starts_with("TIMESTAMP") => {
            let a = args(l, "TIMESTAMP").ok_or("A Parquet time type does not read")?;
            ensure!(
                a.first().map(String::as_str) == Some("millis"),
                "Only millisecond Parquet times are written"
            );
            let utc = match a.get(1).map(String::as_str) {
                Some("true") => Some("UTC".into()),
                Some("false") => None,
                _ => return Err("A Parquet time type names no zone rule".into()),
            };
            DataType::Timestamp(TimeUnit::Millisecond, utc)
        }
        _ => return Err(format!("the Parquet type `{word}` is not one this output writes").into()),
    })
}

/// A column type's name as the profile writes it (its code in `row_sha`).
pub(crate) fn type_name(t: ColumnType) -> Result<String> {
    Ok(serde_json::to_value(t)?
        .as_str()
        .ok_or("A column type has no name")?
        .to_owned())
}

pub(crate) fn type_named(name: &str) -> Result<ColumnType> {
    Ok(serde_json::from_value(serde_json::Value::String(
        name.to_owned(),
    ))?)
}

/// Whether a column of type `t` is held exactly by Arrow type `ty`.
pub(crate) fn holds(ty: &DataType, t: ColumnType) -> bool {
    use ColumnType as C;
    use DataType as D;
    matches!(
        (t, ty),
        (C::Bool, D::Boolean)
            | (C::I8, D::Int8 | D::Int16 | D::Int32 | D::Int64)
            | (C::I16, D::Int16 | D::Int32 | D::Int64)
            | (C::I32, D::Int32 | D::Int64)
            | (C::I64, D::Int64)
            | (
                C::U8,
                D::UInt8 | D::UInt16 | D::UInt32 | D::UInt64 | D::Int16 | D::Int32 | D::Int64
            )
            | (
                C::U16,
                D::UInt16 | D::UInt32 | D::UInt64 | D::Int32 | D::Int64
            )
            | (C::U32, D::UInt32 | D::UInt64 | D::Int64)
            | (C::U64, D::UInt64)
            | (C::F32, D::Float32 | D::Float64)
            | (C::F64, D::Float64)
            | (C::Text, D::Utf8)
            | (C::Bytes, D::Binary)
            | (C::TimeMs, D::Timestamp(TimeUnit::Millisecond, _) | D::Int64)
    )
}

fn text_as(ty: &DataType, value: String) -> Result<Cell> {
    Ok(match ty {
        DataType::UInt64 => Cell::U64(value.parse()?),
        DataType::Int64 => Cell::I64(value.parse()?),
        DataType::Utf8 => Cell::Text(value),
        _ => return Err("An audit column of a type this output does not write".into()),
    })
}

fn signed(c: &Cell) -> Option<i128> {
    Some(match c {
        Cell::I8(x) => i128::from(*x),
        Cell::I16(x) => i128::from(*x),
        Cell::I32(x) => i128::from(*x),
        Cell::I64(x) | Cell::TimeMs(x) => i128::from(*x),
        Cell::U8(x) => i128::from(*x),
        Cell::U16(x) => i128::from(*x),
        Cell::U32(x) => i128::from(*x),
        Cell::U64(x) => i128::from(*x),
        _ => return None,
    })
}

macro_rules! ints {
    ($builder:ty, $t:ty, $cells:expr) => {{
        let mut b = <$builder>::with_capacity($cells.len());
        for c in $cells {
            match c {
                Cell::Null(_) => b.append_null(),
                other => b.append_value(
                    <$t>::try_from(signed(other).ok_or("A cell of another type")?)
                        .map_err(|_| "A cell outside its column's range")?,
                ),
            }
        }
        Arc::new(b.finish()) as ArrayRef
    }};
}

fn array_of(ty: &DataType, cells: &[&Cell]) -> Result<ArrayRef> {
    Ok(match ty {
        DataType::Boolean => {
            let mut b = BooleanBuilder::with_capacity(cells.len());
            for c in cells {
                match c {
                    Cell::Bool(x) => b.append_value(*x),
                    Cell::Null(_) => b.append_null(),
                    _ => return Err("A cell of another type".into()),
                }
            }
            Arc::new(b.finish())
        }
        DataType::Int8 => ints!(Int8Builder, i8, cells),
        DataType::Int16 => ints!(Int16Builder, i16, cells),
        DataType::Int32 => ints!(Int32Builder, i32, cells),
        DataType::Int64 => ints!(Int64Builder, i64, cells),
        DataType::UInt8 => ints!(UInt8Builder, u8, cells),
        DataType::UInt16 => ints!(UInt16Builder, u16, cells),
        DataType::UInt32 => ints!(UInt32Builder, u32, cells),
        DataType::UInt64 => ints!(UInt64Builder, u64, cells),
        DataType::Timestamp(TimeUnit::Millisecond, zone) => {
            let mut b = TimestampMillisecondBuilder::with_capacity(cells.len());
            for c in cells {
                match c {
                    Cell::TimeMs(x) | Cell::I64(x) => b.append_value(*x),
                    Cell::Null(_) => b.append_null(),
                    _ => return Err("A cell of another type".into()),
                }
            }
            Arc::new(b.finish().with_timezone_opt(zone.clone()))
        }
        DataType::Float32 => {
            let mut b = Float32Builder::with_capacity(cells.len());
            for c in cells {
                match c {
                    Cell::F32(x) => b.append_value(*x),
                    Cell::Null(_) => b.append_null(),
                    _ => return Err("A cell of another type".into()),
                }
            }
            Arc::new(b.finish())
        }
        DataType::Float64 => {
            let mut b = Float64Builder::with_capacity(cells.len());
            for c in cells {
                match c {
                    Cell::F64(x) => b.append_value(*x),
                    Cell::F32(x) => b.append_value(f64::from(*x)),
                    Cell::Null(_) => b.append_null(),
                    _ => return Err("A cell of another type".into()),
                }
            }
            Arc::new(b.finish())
        }
        DataType::Utf8 => {
            let mut b = StringBuilder::new();
            for c in cells {
                match c {
                    Cell::Text(x) => b.append_value(x),
                    Cell::Null(_) => b.append_null(),
                    _ => return Err("A cell of another type".into()),
                }
            }
            Arc::new(b.finish())
        }
        DataType::Binary => {
            let mut b = BinaryBuilder::new();
            for c in cells {
                match c {
                    Cell::Bytes(x) => b.append_value(x),
                    Cell::Null(_) => b.append_null(),
                    _ => return Err("A cell of another type".into()),
                }
            }
            Arc::new(b.finish())
        }
        _ => return Err("A Parquet type this output does not write".into()),
    })
}

fn lp(out: &mut Vec<u8>, bytes: &[u8]) {
    out.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
    out.extend_from_slice(bytes);
}

/// One cell's value bytes, by its column type: numbers and times fixed-width little-endian,
/// text as UTF-8, bytes as they are; none for no value.
fn value_bytes(cell: &Cell) -> Vec<u8> {
    match cell {
        Cell::Null(_) => Vec::new(),
        Cell::Bool(x) => vec![u8::from(*x)],
        Cell::I8(x) => x.to_le_bytes().to_vec(),
        Cell::I16(x) => x.to_le_bytes().to_vec(),
        Cell::I32(x) => x.to_le_bytes().to_vec(),
        Cell::I64(x) | Cell::TimeMs(x) => x.to_le_bytes().to_vec(),
        Cell::U8(x) => x.to_le_bytes().to_vec(),
        Cell::U16(x) => x.to_le_bytes().to_vec(),
        Cell::U32(x) => x.to_le_bytes().to_vec(),
        Cell::U64(x) => x.to_le_bytes().to_vec(),
        Cell::F32(x) => x.to_bits().to_le_bytes().to_vec(),
        Cell::F64(x) => x.to_bits().to_le_bytes().to_vec(),
        Cell::Text(x) => x.as_bytes().to_vec(),
        Cell::Bytes(x) => x.clone(),
    }
}

/// `row_sha`: sha256 over the table name, the position, then each cell in profile order as its
/// type name, a null flag and its value bytes, each length-prefixed (u64 little-endian).
/// Computed from the cells as written (after losses), so packing never changes it.
pub(crate) fn row_sha<'a>(
    table: &str,
    position: u64,
    cells: impl IntoIterator<Item = (ColumnType, &'a Cell)>,
) -> Result<[u8; 32]> {
    let mut out = Vec::new();
    lp(&mut out, table.as_bytes());
    out.extend_from_slice(&position.to_le_bytes());
    for (t, cell) in cells {
        lp(&mut out, type_name(t)?.as_bytes());
        out.push(u8::from(matches!(cell, Cell::Null(_))));
        lp(&mut out, &value_bytes(cell));
    }
    Ok(Sha256::digest(&out).into())
}

pub(crate) fn typed_row_sha(row: &TypedRow) -> Result<[u8; 32]> {
    row_sha(
        row.table(),
        row.audit().position(),
        row.cells().iter().map(|c| (c.column_type(), c.cell())),
    )
}

/// What became of one log position.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u8)]
pub(crate) enum Disposition {
    Written = 1,
    NotSent = 2,
    Refused = 3,
}

impl Disposition {
    fn of(code: u8) -> Result<Self> {
        Ok(match code {
            1 => Self::Written,
            2 => Self::NotSent,
            3 => Self::Refused,
            _ => return Err("A ledger row of an unknown disposition".into()),
        })
    }
}

/// One `_ledger` row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LedgerRow {
    pub position: u64,
    pub hash: [u8; 32],
    pub prev_hash: [u8; 32],
    pub kind: u8,
    pub disposition: Disposition,
    pub table: Option<String>,
    pub why: Option<String>,
    pub format: String,
    pub losses: Vec<(String, String)>,
    pub row_sha: Option<[u8; 32]>,
}

impl LedgerRow {
    /// Every column, in order, each self-delimiting: what the ledger digest is chained over.
    pub fn canonical(&self) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&self.position.to_le_bytes());
        out.extend_from_slice(&self.hash);
        out.extend_from_slice(&self.prev_hash);
        out.push(self.kind);
        out.push(self.disposition as u8);
        for text in [&self.table, &self.why] {
            match text {
                Some(t) => {
                    out.push(1);
                    lp(&mut out, t.as_bytes());
                }
                None => out.push(0),
            }
        }
        lp(&mut out, self.format.as_bytes());
        out.extend_from_slice(&(self.losses.len() as u64).to_le_bytes());
        for (field, why) in &self.losses {
            lp(&mut out, field.as_bytes());
            lp(&mut out, why.as_bytes());
        }
        match self.row_sha {
            Some(sha) => {
                out.push(1);
                out.extend_from_slice(&sha);
            }
            None => out.push(0),
        }
        out
    }
}

/// The ledger digest after one more row: `sha256(digest ‖ canonical(row))`, from 32 zero bytes.
pub(crate) fn chain(digest: [u8; 32], row: &LedgerRow) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(digest);
    h.update(row.canonical());
    h.finalize().into()
}

/// A chapter's link: its range, ledger digest and counts, chained to the previous link.
pub(crate) fn link(
    first: u64,
    last: u64,
    digest: [u8; 32],
    counts: [u64; 3],
    previous: Option<[u8; 32]>,
) -> [u8; 32] {
    let mut out = Vec::new();
    lp(&mut out, b"kyubi.parquet.chapter.v1");
    out.extend_from_slice(&first.to_le_bytes());
    out.extend_from_slice(&last.to_le_bytes());
    out.extend_from_slice(&digest);
    for c in counts {
        out.extend_from_slice(&c.to_le_bytes());
    }
    out.extend_from_slice(&previous.unwrap_or([0; 32]));
    Sha256::digest(&out).into()
}

/// One `_raw` row: a chunk of an envelope's sealed bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RawRow {
    pub position: u64,
    pub hash: [u8; 32],
    pub chunk: u16,
    pub bytes: Vec<u8>,
}

/// A part read back: its batches and file keys.
pub(crate) struct Decoded {
    pub batches: Vec<RecordBatch>,
    pub kv: BTreeMap<String, String>,
}

impl Decoded {
    pub fn read(bytes: Bytes, max_rows: usize) -> Result<Self> {
        let builder = ParquetRecordBatchReaderBuilder::try_new(bytes)?;
        let rows = builder.metadata().file_metadata().num_rows();
        ensure!(
            usize::try_from(rows).is_ok_and(|n| n <= max_rows),
            "An archive part holds more rows than a part may"
        );
        let kv = builder
            .metadata()
            .file_metadata()
            .key_value_metadata()
            .map(|kv| {
                kv.iter()
                    .filter(|k| k.key.starts_with("kyubi."))
                    .filter_map(|k| Some((k.key.clone(), k.value.clone()?)))
                    .collect()
            })
            .unwrap_or_default();
        let batches = builder
            .with_batch_size(max_rows.max(1))
            .build()?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self { batches, kv })
    }

    pub fn rows(&self) -> usize {
        self.batches.iter().map(RecordBatch::num_rows).sum()
    }

    fn column<'a>(batch: &'a RecordBatch, name: &str) -> Result<&'a ArrayRef> {
        batch
            .column_by_name(name)
            .ok_or_else(|| format!("an archive part has no `{name}` column").into())
    }

    pub fn ledger(&self) -> Result<Vec<LedgerRow>> {
        let mut out = Vec::with_capacity(self.rows());
        for b in &self.batches {
            let position = Self::column(b, "position")?
                .as_primitive_opt::<UInt64Type>()
                .ok_or("Ledger position")?;
            let hash = fixed(Self::column(b, "hash")?)?;
            let prev = fixed(Self::column(b, "prev_hash")?)?;
            let kind = Self::column(b, "kind")?
                .as_primitive_opt::<UInt8Type>()
                .ok_or("Ledger kind")?;
            let disposition = Self::column(b, "disposition")?
                .as_primitive_opt::<UInt8Type>()
                .ok_or("Ledger disposition")?;
            let table = text(Self::column(b, "table")?)?;
            let why = text(Self::column(b, "why")?)?;
            let format = text(Self::column(b, "format")?)?;
            let losses = Self::column(b, "losses")?
                .as_list_opt::<i32>()
                .ok_or("Ledger losses")?;
            let sha = fixed(Self::column(b, "row_sha")?)?;
            for i in 0..b.num_rows() {
                let items = losses.value(i);
                let items = items.as_struct_opt().ok_or("Ledger losses")?;
                let fields = text(items.column(0))?;
                let whys = text(items.column(1))?;
                out.push(LedgerRow {
                    position: position.value(i),
                    hash: hash.value(i).try_into()?,
                    prev_hash: prev.value(i).try_into()?,
                    kind: kind.value(i),
                    disposition: Disposition::of(disposition.value(i))?,
                    table: table.is_valid(i).then(|| table.value(i).to_owned()),
                    why: why.is_valid(i).then(|| why.value(i).to_owned()),
                    format: format.value(i).to_owned(),
                    losses: (0..items.len())
                        .map(|j| (fields.value(j).to_owned(), whys.value(j).to_owned()))
                        .collect(),
                    row_sha: if sha.is_valid(i) {
                        Some(sha.value(i).try_into()?)
                    } else {
                        None
                    },
                });
            }
        }
        Ok(out)
    }

    pub fn raw(&self) -> Result<Vec<RawRow>> {
        let mut out = Vec::with_capacity(self.rows());
        for b in &self.batches {
            let position = Self::column(b, "position")?
                .as_primitive_opt::<UInt64Type>()
                .ok_or("Raw position")?;
            let hash = fixed(Self::column(b, "hash")?)?;
            let chunk = Self::column(b, "chunk")?
                .as_primitive_opt::<UInt16Type>()
                .ok_or("Raw chunk")?;
            let bytes = binary(Self::column(b, "bytes")?)?;
            for i in 0..b.num_rows() {
                out.push(RawRow {
                    position: position.value(i),
                    hash: hash.value(i).try_into()?,
                    chunk: chunk.value(i),
                    bytes: bytes.value(i).to_vec(),
                });
            }
        }
        Ok(out)
    }

    /// Each data row's position, sealed hash (as the audit set writes it) and `row_sha`
    /// recomputed from its cells, read by the part's own column list.
    pub fn data(&self, encoding: &Encoding) -> Result<Vec<(u64, String, [u8; 32])>> {
        let table = self.kv.get(TABLE_KEY).ok_or("A data part names no table")?;
        let columns: Vec<(String, String)> = serde_json::from_str(
            self.kv
                .get(COLUMNS_KEY)
                .ok_or("A data part names no columns")?,
        )?;
        let columns: Vec<(String, ColumnType)> = columns
            .into_iter()
            .map(|(n, t)| Ok((n, type_named(&t)?)))
            .collect::<Result<_>>()?;
        let mut out = Vec::with_capacity(self.rows());
        for b in &self.batches {
            let position = Self::column(b, &Encoding::column(&encoding.position))?;
            let hash = text(Self::column(b, &Encoding::column(&encoding.hash))?)?;
            let arrays: Vec<&ArrayRef> = columns
                .iter()
                .map(|(n, _)| Self::column(b, n))
                .collect::<Result<_>>()?;
            for i in 0..b.num_rows() {
                let at = match cell_of(position, i, ColumnType::U64)? {
                    Cell::U64(p) => p,
                    _ => return Err("A data row without its position".into()),
                };
                let cells: Vec<Cell> = columns
                    .iter()
                    .zip(&arrays)
                    .map(|((_, t), a)| cell_of(a, i, *t))
                    .collect::<Result<_>>()?;
                let sha = row_sha(table, at, columns.iter().map(|(_, t)| *t).zip(cells.iter()))?;
                out.push((at, hash.value(i).to_owned(), sha));
            }
        }
        Ok(out)
    }
}

fn fixed(a: &ArrayRef) -> Result<&FixedSizeBinaryArray> {
    a.as_fixed_size_binary_opt()
        .filter(|f| f.value_length() == 32)
        .ok_or_else(|| "a 32-byte column of another type".into())
}
fn text(a: &ArrayRef) -> Result<&StringArray> {
    a.as_string_opt::<i32>()
        .ok_or_else(|| "a text column of another type".into())
}
fn binary(a: &ArrayRef) -> Result<&BinaryArray> {
    a.as_binary_opt::<i32>()
        .ok_or_else(|| "a bytes column of another type".into())
}

/// The value at `i` of `a` as a cell of column type `t`.
fn cell_of(a: &ArrayRef, i: usize, t: ColumnType) -> Result<Cell> {
    use ColumnType as C;
    if a.is_null(i) {
        return Ok(Cell::Null(t));
    }
    let int: Option<i128> = match a.data_type() {
        DataType::Int8 => a
            .as_primitive_opt::<Int8Type>()
            .map(|x| i128::from(x.value(i))),
        DataType::Int16 => a
            .as_primitive_opt::<Int16Type>()
            .map(|x| i128::from(x.value(i))),
        DataType::Int32 => a
            .as_primitive_opt::<Int32Type>()
            .map(|x| i128::from(x.value(i))),
        DataType::Int64 => a
            .as_primitive_opt::<Int64Type>()
            .map(|x| i128::from(x.value(i))),
        DataType::UInt8 => a
            .as_primitive_opt::<UInt8Type>()
            .map(|x| i128::from(x.value(i))),
        DataType::UInt16 => a
            .as_primitive_opt::<UInt16Type>()
            .map(|x| i128::from(x.value(i))),
        DataType::UInt32 => a
            .as_primitive_opt::<UInt32Type>()
            .map(|x| i128::from(x.value(i))),
        DataType::UInt64 => a
            .as_primitive_opt::<UInt64Type>()
            .map(|x| i128::from(x.value(i))),
        DataType::Timestamp(TimeUnit::Millisecond, _) => a
            .as_primitive_opt::<TimestampMillisecondType>()
            .map(|x| i128::from(x.value(i))),
        _ => None,
    };
    let range = || -> Box<dyn std::error::Error + Send + Sync> {
        "a stored value outside its column type".into()
    };
    let n = || int.ok_or_else(|| "a number column of another type".to_owned());
    Ok(match t {
        C::Bool => Cell::Bool(
            a.as_any()
                .downcast_ref::<BooleanArray>()
                .ok_or("a flag column of another type")?
                .value(i),
        ),
        C::I8 => Cell::I8(i8::try_from(n()?).map_err(|_| range())?),
        C::I16 => Cell::I16(i16::try_from(n()?).map_err(|_| range())?),
        C::I32 => Cell::I32(i32::try_from(n()?).map_err(|_| range())?),
        C::I64 => Cell::I64(i64::try_from(n()?).map_err(|_| range())?),
        C::TimeMs => Cell::TimeMs(i64::try_from(n()?).map_err(|_| range())?),
        C::U8 => Cell::U8(u8::try_from(n()?).map_err(|_| range())?),
        C::U16 => Cell::U16(u16::try_from(n()?).map_err(|_| range())?),
        C::U32 => Cell::U32(u32::try_from(n()?).map_err(|_| range())?),
        C::U64 => Cell::U64(u64::try_from(n()?).map_err(|_| range())?),
        C::F32 => Cell::F32(
            a.as_primitive_opt::<Float32Type>()
                .ok_or("a float column of another type")?
                .value(i),
        ),
        C::F64 => match a.data_type() {
            DataType::Float32 => Cell::F64(f64::from(
                a.as_primitive_opt::<Float32Type>()
                    .ok_or("a float column of another type")?
                    .value(i),
            )),
            _ => Cell::F64(
                a.as_primitive_opt::<Float64Type>()
                    .ok_or("a float column of another type")?
                    .value(i),
            ),
        },
        C::Text => Cell::Text(text(a)?.value(i).to_owned()),
        C::Bytes => Cell::Bytes(binary(a)?.value(i).to_vec()),
    })
}
