//! A workbook's sheets as plain cells, apart from the file they came in. Reading a workbook is
//! two steps: opening the file (a zip of XML parts: the untrusted, hostile-input part) gives
//! [`Sheets`]; the schema then reads the sheets. The first step can run in a confined process
//! (kyubi-sandbox) and hand back only [`Sheets::to_bytes`]; the second never sees the file.
use crate::MappingXlsxError;
use calamine::{
    CellErrorType, Data, ExcelDateTime, ExcelDateTimeType, Range, Reader, Xlsx,
    open_workbook_from_rs,
};
use serde_json::{Value, json};
use std::io::Cursor;

/// A workbook's sheets, in their order, each a range of cells.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Sheets {
    names: Vec<String>,
    ranges: Vec<Range<Data>>,
}

/// Where a reader takes its sheets from: an open workbook file, or sheets already read.
pub(crate) trait SheetSource {
    fn names(&self) -> Vec<String>;
    fn range(&mut self, name: &str) -> Result<Range<Data>, MappingXlsxError>;
}

impl<R: std::io::Read + std::io::Seek> SheetSource for Xlsx<R> {
    fn names(&self) -> Vec<String> {
        self.sheet_names()
    }
    fn range(&mut self, name: &str) -> Result<Range<Data>, MappingXlsxError> {
        Ok(self.worksheet_range(name)?)
    }
}

impl SheetSource for Sheets {
    fn names(&self) -> Vec<String> {
        self.names.clone()
    }
    fn range(&mut self, name: &str) -> Result<Range<Data>, MappingXlsxError> {
        self.names
            .iter()
            .position(|n| n == name)
            .and_then(|i| self.ranges.get(i).cloned())
            .ok_or_else(|| MappingXlsxError::NotWorkbook(format!("no sheet {name}")))
    }
}

fn cell(data: &Data) -> Value {
    match data {
        Data::Int(v) => json!({"i": v}),
        Data::Float(v) => json!({"f": v}),
        Data::String(v) => json!({"s": v}),
        Data::Bool(v) => json!({"b": v}),
        Data::DateTime(v) => json!({"d": v.as_f64(), "duration": v.is_duration()}),
        Data::DateTimeIso(v) => json!({"di": v}),
        Data::DurationIso(v) => json!({"du": v}),
        Data::Error(e) => json!({"e": e.to_string()}),
        Data::Empty => Value::Null,
    }
}

fn data(value: &Value) -> Option<Data> {
    let Some(object) = value.as_object() else {
        return value.is_null().then_some(Data::Empty);
    };
    let (key, v) = object.iter().next()?;
    Some(match key.as_str() {
        "i" => Data::Int(v.as_i64()?),
        "f" => Data::Float(v.as_f64()?),
        "s" => Data::String(v.as_str()?.to_owned()),
        "b" => Data::Bool(v.as_bool()?),
        "d" => {
            let kind = if object.get("duration").and_then(Value::as_bool)? {
                ExcelDateTimeType::TimeDelta
            } else {
                ExcelDateTimeType::DateTime
            };
            Data::DateTime(ExcelDateTime::new(v.as_f64()?, kind, false))
        }
        "di" => Data::DateTimeIso(v.as_str()?.to_owned()),
        "du" => Data::DurationIso(v.as_str()?.to_owned()),
        "e" => Data::Error(
            [
                CellErrorType::Div0,
                CellErrorType::NA,
                CellErrorType::Name,
                CellErrorType::Null,
                CellErrorType::Num,
                CellErrorType::Ref,
                CellErrorType::Value,
                CellErrorType::GettingData,
            ]
            .into_iter()
            .find(|e| Some(e.to_string().as_str()) == v.as_str())?,
        ),
        _ => return None,
    })
}

impl Sheets {
    /// Open a workbook file and read every sheet's cells. This is the step that parses the
    /// untrusted file.
    ///
    /// # Errors
    /// The bytes are not a workbook.
    pub fn open(bytes: &[u8]) -> Result<Self, MappingXlsxError> {
        let mut book: Xlsx<_> = open_workbook_from_rs(Cursor::new(bytes))
            .map_err(|e: calamine::XlsxError| MappingXlsxError::NotWorkbook(e.to_string()))?;
        let names = book.sheet_names();
        let mut ranges = Vec::with_capacity(names.len());
        for name in &names {
            ranges.push(book.worksheet_range(name)?);
        }
        Ok(Self { names, ranges })
    }

    /// The sheets as bytes (JSON), to cross a process boundary.
    pub fn to_bytes(&self) -> Vec<u8> {
        let sheets: Vec<Value> = self
            .names
            .iter()
            .zip(&self.ranges)
            .map(|(name, range)| {
                json!({
                    "name": name,
                    "start": range.start(),
                    "rows": range.rows().map(|r| r.iter().map(cell).collect::<Vec<_>>()).collect::<Vec<_>>(),
                })
            })
            .collect();
        serde_json::to_vec(&sheets).unwrap_or_default()
    }

    /// The sheets back from [`Sheets::to_bytes`]; anything else is refused.
    ///
    /// # Errors
    /// The bytes are not sheets.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, MappingXlsxError> {
        let bad = || MappingXlsxError::NotWorkbook("the parsed sheets are not valid".into());
        let sheets: Vec<Value> = serde_json::from_slice(bytes).map_err(|_| bad())?;
        let mut out = Self::default();
        for sheet in sheets {
            let name = sheet.get("name").and_then(Value::as_str).ok_or_else(bad)?;
            let rows = sheet
                .get("rows")
                .and_then(Value::as_array)
                .ok_or_else(bad)?;
            let start = match sheet.get("start") {
                Some(Value::Array(at)) => (
                    u32::try_from(at.first().and_then(Value::as_u64).ok_or_else(bad)?)
                        .map_err(|_| bad())?,
                    u32::try_from(at.get(1).and_then(Value::as_u64).ok_or_else(bad)?)
                        .map_err(|_| bad())?,
                ),
                _ => (0, 0),
            };
            let width = rows
                .iter()
                .map(|r| r.as_array().map_or(0, Vec::len))
                .max()
                .unwrap_or(0);
            let range = if rows.is_empty() || width == 0 {
                Range::default()
            } else {
                let end = (
                    start.0 + u32::try_from(rows.len() - 1).map_err(|_| bad())?,
                    start.1 + u32::try_from(width - 1).map_err(|_| bad())?,
                );
                let mut range = Range::new(start, end);
                for (r, row) in rows.iter().enumerate() {
                    for (c, v) in row.as_array().ok_or_else(bad)?.iter().enumerate() {
                        let at = (
                            start.0 + u32::try_from(r).map_err(|_| bad())?,
                            start.1 + u32::try_from(c).map_err(|_| bad())?,
                        );
                        range.set_value(at, data(v).ok_or_else(bad)?);
                    }
                }
                range
            };
            out.names.push(name.to_owned());
            out.ranges.push(range);
        }
        Ok(out)
    }
}
