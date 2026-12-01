//! The Arrow encoding of typed rows. It reads the CLR writer's [`TypedRow`] cells and nothing
//! else: no envelope, record or reading is opened here (the architecture guard holds that), so
//! what a column holds and how it is typed is the profile's, and this file only gives each
//! declared column type its Arrow type.
use std::{
    collections::{BTreeMap, btree_map::Entry},
    num::NonZeroUsize,
    sync::Arc,
};

use arrow_array::{
    ArrayRef, BinaryArray, BooleanArray, Float32Array, Float64Array, Int8Array, Int16Array,
    Int32Array, Int64Array, RecordBatch, StringArray, TimestampMillisecondArray, UInt8Array,
    UInt16Array, UInt32Array, UInt64Array,
};
use arrow_schema::{DataType, Field, Schema, SchemaRef, TimeUnit};
use kyubi_clr::output::{Cell, ColumnType, Compiled, TypedRow};
use parquet::{arrow::ArrowWriter, file::properties::WriterProperties};

use crate::{Destination, ExportError};

/// The open file of each table that has rows so far, by table name: rows are held until a row
/// group's worth (`batch_rows`) is buffered, so memory is bounded by the batch, never the range.
pub(crate) struct Tables<W: std::io::Write + Send> {
    profile: Compiled,
    batch_rows: NonZeroUsize,
    open: BTreeMap<String, Table<W>>,
}

/// One table's file: its columns, its Parquet writer, the rows not yet written and how many
/// were.
struct Table<W: std::io::Write + Send> {
    columns: Columns,
    writer: ArrowWriter<W>,
    pending: Vec<TypedRow>,
    rows: u64,
}

impl<W: std::io::Write + Send> Tables<W> {
    pub(crate) fn new(profile: Compiled, batch_rows: NonZeroUsize) -> Self {
        Self {
            profile,
            batch_rows,
            open: BTreeMap::new(),
        }
    }

    /// Each of `rows` to its table's file, made by `destination` when the table's first row
    /// comes.
    ///
    /// # Errors
    /// A table's columns cannot be written as Parquet, a row does not fit its table, or a file
    /// cannot be made or written.
    pub(crate) fn push<D: Destination<File = W>>(
        &mut self,
        rows: impl IntoIterator<Item = TypedRow>,
        destination: &mut D,
    ) -> Result<(), ExportError> {
        for row in rows {
            let table = match self.open.entry(row.table().to_owned()) {
                Entry::Occupied(table) => table.into_mut(),
                Entry::Vacant(vacant) => {
                    let columns = Columns::of(&row, &self.profile)?;
                    let properties = WriterProperties::builder()
                        .set_max_row_group_row_count(Some(self.batch_rows.get()))
                        .build();
                    let writer = ArrowWriter::try_new(
                        destination.create(row.table())?,
                        columns.schema(),
                        Some(properties),
                    )?;
                    vacant.insert(Table {
                        columns,
                        writer,
                        pending: Vec::with_capacity(self.batch_rows.get()),
                        rows: 0,
                    })
                }
            };
            if !table.columns.fits(&row) {
                return Err(ExportError::Encoding(format!(
                    "the row of {} at position {} has other columns than the table's first row",
                    row.table(),
                    row.audit().position()
                )));
            }
            table.pending.push(row);
            if table.pending.len() >= self.batch_rows.get() {
                table.flush()?;
            }
        }
        Ok(())
    }

    /// Every file complete, in table-name order, handed to `destination`; each table with
    /// how many rows it holds.
    ///
    /// # Errors
    /// A file cannot be written or finished.
    pub(crate) fn finish<D: Destination<File = W>>(
        self,
        destination: &mut D,
    ) -> Result<Vec<(String, u64)>, ExportError> {
        let mut written = Vec::with_capacity(self.open.len());
        for (name, mut table) in self.open {
            table.flush()?;
            destination.finish(&name, table.writer.into_inner()?)?;
            written.push((name, table.rows));
        }
        Ok(written)
    }
}

impl<W: std::io::Write + Send> Table<W> {
    fn flush(&mut self) -> Result<(), ExportError> {
        if self.pending.is_empty() {
            return Ok(());
        }
        self.writer.write(&self.columns.batch(&self.pending)?)?;
        self.rows += u64::try_from(self.pending.len()).unwrap_or(u64::MAX);
        self.pending.clear();
        Ok(())
    }
}

/// The target a profile's `[native.<target>]` table names Parquet's column types under.
const TARGET: &str = "parquet";

/// The audit header holding the record's position: written as a number, the others as text.
const POSITION: &str = "kyubi-position";
/// The time zone of a time column (whole milliseconds, adjusted to UTC).
const UTC: &str = "+00:00";

/// An Arrow type for a declared column type, with the Parquet type the profile must name for it
/// (`[native.parquet]`): a profile that names another is refused when a table opens, so the
/// profile and this encoder cannot drift apart.
fn arrow_type(column: ColumnType) -> (DataType, &'static str) {
    match column {
        ColumnType::Bool => (DataType::Boolean, "BOOLEAN"),
        ColumnType::I8 => (DataType::Int8, "INT32 (INTEGER(8, true))"),
        ColumnType::I16 => (DataType::Int16, "INT32 (INTEGER(16, true))"),
        ColumnType::I32 => (DataType::Int32, "INT32"),
        ColumnType::I64 => (DataType::Int64, "INT64"),
        ColumnType::U8 => (DataType::UInt8, "INT32 (INTEGER(8, false))"),
        ColumnType::U16 => (DataType::UInt16, "INT32 (INTEGER(16, false))"),
        ColumnType::U32 => (DataType::UInt32, "INT32 (INTEGER(32, false))"),
        ColumnType::U64 => (DataType::UInt64, "INT64 (INTEGER(64, false))"),
        ColumnType::F32 => (DataType::Float32, "FLOAT"),
        ColumnType::F64 => (DataType::Float64, "DOUBLE"),
        ColumnType::Text => (DataType::Utf8, "BYTE_ARRAY (STRING)"),
        ColumnType::Bytes => (DataType::Binary, "BYTE_ARRAY"),
        ColumnType::TimeMs => (
            DataType::Timestamp(TimeUnit::Millisecond, Some(UTC.into())),
            "INT64 (TIMESTAMP(MILLIS, true))",
        ),
    }
}

/// The columns of one table: the audit set, then the profile's cells in profile order.
pub(crate) struct Columns {
    audit: Vec<String>,
    cells: Vec<(String, ColumnType)>,
    schema: SchemaRef,
}

impl Columns {
    /// The columns `row` has, each typed as `profile` declares for Parquet.
    ///
    /// # Errors
    /// The profile names no Parquet type for a column type, or names one this encoder does not
    /// write; a column name is used twice.
    pub(crate) fn of(row: &TypedRow, profile: &Compiled) -> Result<Self, ExportError> {
        let audit: Vec<String> = row
            .audit()
            .headers()
            .into_iter()
            .map(|(name, _)| name.replace('-', "_"))
            .collect();
        let cells: Vec<(String, ColumnType)> = row
            .cells()
            .iter()
            .map(|c| (c.name().to_owned(), c.column_type()))
            .collect();
        let mut fields = Vec::with_capacity(audit.len() + cells.len());
        for (header, name) in row.audit().headers().into_iter().zip(&audit) {
            let kind = if header.0 == POSITION {
                DataType::UInt64
            } else {
                DataType::Utf8
            };
            fields.push(Field::new(name, kind, false));
        }
        for (name, column) in &cells {
            let (kind, native) = arrow_type(*column);
            match profile.native(TARGET, *column) {
                Some(declared) if declared == native => {}
                Some(declared) => {
                    return Err(ExportError::Profile(format!(
                        "{} writes {column:?} columns as `{declared}`, this export writes `{native}`",
                        profile.cite()
                    )));
                }
                None => {
                    return Err(ExportError::Profile(format!(
                        "{} names no Parquet type for {column:?} columns",
                        profile.cite()
                    )));
                }
            }
            fields.push(Field::new(name, kind, true));
        }
        let mut seen = std::collections::BTreeSet::new();
        if let Some(twice) = fields.iter().find(|f| !seen.insert(f.name().as_str())) {
            return Err(ExportError::Profile(format!(
                "{} names the column `{}` twice for table {}",
                profile.cite(),
                twice.name(),
                row.table()
            )));
        }
        Ok(Self {
            audit,
            cells,
            schema: Arc::new(Schema::new(fields)),
        })
    }

    pub(crate) fn schema(&self) -> SchemaRef {
        Arc::clone(&self.schema)
    }

    /// Whether `row` has exactly these columns, in this order, of these types: the profile fixes
    /// them for every record of a table, so another is a fault, never a reshaped file.
    pub(crate) fn fits(&self, row: &TypedRow) -> bool {
        row.cells().len() == self.cells.len()
            && row
                .cells()
                .iter()
                .zip(&self.cells)
                .all(|(cell, (name, column))| cell.name() == name && cell.column_type() == *column)
            && row.audit().headers().len() == self.audit.len()
    }

    /// `rows` (each of this table) as one record batch.
    ///
    /// # Errors
    /// A row does not fit the columns, or holds a cell of another type than its column.
    pub(crate) fn batch(&self, rows: &[TypedRow]) -> Result<RecordBatch, ExportError> {
        if rows.is_empty() {
            return Ok(RecordBatch::new_empty(self.schema()));
        }
        let mut arrays: Vec<ArrayRef> = Vec::with_capacity(self.schema.fields().len());
        let headers: Vec<_> = rows.iter().map(|r| r.audit().headers()).collect();
        for n in 0..self.audit.len() {
            if self.schema.field(n).data_type() == &DataType::UInt64 {
                arrays.push(Arc::new(UInt64Array::from_iter_values(
                    rows.iter().map(|r| r.audit().position()),
                )));
            } else {
                arrays.push(Arc::new(StringArray::from_iter_values(
                    headers.iter().map(|h| h[n].1.as_str()),
                )));
            }
        }
        for (index, (name, column)) in self.cells.iter().enumerate() {
            arrays.push(array(*column, index, rows).map_err(|row| {
                ExportError::Encoding(format!(
                    "the row of {} at position {} holds no {column:?} cell for `{name}`",
                    rows[row].table(),
                    rows[row].audit().position()
                ))
            })?);
        }
        Ok(RecordBatch::try_new(self.schema(), arrays)?)
    }
}

/// The array of column `index` of `rows` as `column`: the row that holds a cell of another type
/// is the error.
fn array(column: ColumnType, index: usize, rows: &[TypedRow]) -> Result<ArrayRef, usize> {
    // The cell of each row as `Some(value)`, or none for a typed null.
    macro_rules! cells {
        ($variant:ident, $v:ident => $take:expr) => {{
            let mut out = Vec::with_capacity(rows.len());
            for (n, row) in rows.iter().enumerate() {
                out.push(match row.cells().get(index).map(|c| c.cell()) {
                    Some(Cell::$variant($v)) => Some($take),
                    Some(Cell::Null(_)) => None,
                    _ => return Err(n),
                });
            }
            out
        }};
    }
    Ok(match column {
        ColumnType::Bool => Arc::new(BooleanArray::from(cells!(Bool, v => *v))),
        ColumnType::I8 => Arc::new(Int8Array::from(cells!(I8, v => *v))),
        ColumnType::I16 => Arc::new(Int16Array::from(cells!(I16, v => *v))),
        ColumnType::I32 => Arc::new(Int32Array::from(cells!(I32, v => *v))),
        ColumnType::I64 => Arc::new(Int64Array::from(cells!(I64, v => *v))),
        ColumnType::U8 => Arc::new(UInt8Array::from(cells!(U8, v => *v))),
        ColumnType::U16 => Arc::new(UInt16Array::from(cells!(U16, v => *v))),
        ColumnType::U32 => Arc::new(UInt32Array::from(cells!(U32, v => *v))),
        ColumnType::U64 => Arc::new(UInt64Array::from(cells!(U64, v => *v))),
        ColumnType::F32 => Arc::new(Float32Array::from(cells!(F32, v => *v))),
        ColumnType::F64 => Arc::new(Float64Array::from(cells!(F64, v => *v))),
        ColumnType::Text => Arc::new(StringArray::from_iter(cells!(Text, v => v.as_str()))),
        ColumnType::Bytes => Arc::new(BinaryArray::from_iter(cells!(Bytes, v => v.as_slice()))),
        ColumnType::TimeMs => Arc::new(
            TimestampMillisecondArray::from(cells!(TimeMs, v => *v)).with_timezone(UTC),
        ),
    })
}
