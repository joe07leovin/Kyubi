//! Collection choices are independent of mapping answers; legacy books omit these sheets.
use crate::{MappingXlsxError, cell_text};
use calamine::{Data, Reader, Xlsx};
use kyubi_context::mapping_rules::RawMappingRow;
use rust_xlsxwriter::{Color, DataValidation, Format, Workbook};
use std::collections::BTreeSet;
use std::io::{Read, Seek};
const COLLECTION: &str = "Collection";
const CONTEXT: &str = "Workspace context";
/// One independent collection decision, keyed by immutable source identity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CollectionChoice {
    /// Configured connection ID.
    pub device: String,
    /// Canonical source address.
    pub address: String,
    /// Collect this source; unrelated to mapping Yes/No.
    pub enabled: bool,
}
/// Workspace context carried beside the existing mapping workbook.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceBook {
    /// Opening collection/configuration digest.
    pub collection_base: String,
    /// Exact retained draft digest at export, preventing Excel/TUI lost updates.
    pub draft_digest: String,
    /// Opaque composition context, chunked across cells without truncation.
    pub context: String,
    /// Explicit visible choices; never inferred from mapping approval.
    pub collection: Vec<CollectionChoice>,
}
fn error(s: impl Into<String>) -> MappingXlsxError {
    MappingXlsxError::Workspace(s.into())
}
fn validate(book: &WorkspaceBook, rows: &[RawMappingRow]) -> Result<(), MappingXlsxError> {
    for d in [&book.collection_base, &book.draft_digest] {
        if d.len() != 64 || !d.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(error("invalid workspace base; re-export"));
        }
    }
    if book.context.is_empty() {
        return Err(error("missing workspace context"));
    }
    let mut seen = BTreeSet::new();
    for c in &book.collection {
        if !seen.insert((c.device.clone(), c.address.clone())) {
            return Err(error("duplicate collection source"));
        }
    }
    let expected = rows
        .iter()
        .map(|r| (r.device.clone(), r.address.clone()))
        .collect::<BTreeSet<_>>();
    if seen != expected {
        return Err(error(
            "Collection must contain exactly the exported sources; use Collect? rather than adding/removing rows",
        ));
    }
    Ok(())
}
pub(crate) fn write(
    workbook: &mut Workbook,
    book: &WorkspaceBook,
    rows: &[RawMappingRow],
) -> Result<(), MappingXlsxError> {
    validate(book, rows)?;
    let header = Format::new()
        .set_bold()
        .set_background_color(Color::RGB(0xDCE6F1));
    let sheet = workbook.add_worksheet();
    sheet.set_name(COLLECTION)?;
    for (c, label) in ["Device", "Source address", "Collect?"].iter().enumerate() {
        sheet.write_string_with_format(0, c as u16, *label, &header)?;
    }
    sheet.set_column_width(0, 22.)?;
    sheet.set_column_width(1, 75.)?;
    sheet.set_column_width(2, 14.)?;
    sheet.set_freeze_panes(1, 2)?;
    for (i, c) in book.collection.iter().enumerate() {
        let r = u32::try_from(i + 1).map_err(|_| error("too many collection rows"))?;
        sheet.write_string(r, 0, &c.device)?;
        sheet.write_string(r, 1, &c.address)?;
        sheet.write_string(r, 2, if c.enabled { "Yes" } else { "No" })?;
    }
    if !book.collection.is_empty() {
        let last = book.collection.len() as u32;
        sheet.autofilter(0, 0, last, 2)?;
        let check = DataValidation::new()
            .allow_list_strings(&["Yes", "No"])?
            .ignore_blank(false);
        sheet.add_data_validation(1, 2, last, 2, &check)?;
    }
    let sheet = workbook.add_worksheet();
    sheet.set_name(CONTEXT)?;
    sheet.set_hidden(true);
    for (r, (k, v)) in [
        ("version", "1"),
        ("collection_base", book.collection_base.as_str()),
        ("draft_digest", book.draft_digest.as_str()),
    ]
    .iter()
    .enumerate()
    {
        sheet.write_string(r as u32, 0, *k)?;
        sheet.write_string(r as u32, 1, *v)?;
    }
    let mut chunk = String::new();
    let mut row = 3;
    for (i, c) in book.context.chars().enumerate() {
        if i > 0 && i % 8000 == 0 {
            sheet.write_number(row, 0, f64::from(row - 3))?;
            sheet.write_string(row, 1, &chunk)?;
            row += 1;
            chunk.clear();
        }
        chunk.push(c);
    }
    if !chunk.is_empty() {
        sheet.write_number(row, 0, f64::from(row - 3))?;
        sheet.write_string(row, 1, &chunk)?;
    }
    Ok(())
}
pub(crate) fn read<R: Read + Seek>(
    workbook: &mut Xlsx<R>,
    rows: &[RawMappingRow],
) -> Result<Option<WorkspaceBook>, MappingXlsxError> {
    let names = workbook.sheet_names();
    let c = names
        .iter()
        .find(|n| n.eq_ignore_ascii_case(COLLECTION))
        .cloned();
    let m = names
        .iter()
        .find(|n| n.eq_ignore_ascii_case(CONTEXT))
        .cloned();
    let (c, m) = match (c, m) {
        (None, None) => return Ok(None),
        (Some(c), Some(m)) => (c, m),
        _ => return Err(error("workspace sheets are incomplete")),
    };
    let range = workbook.worksheet_range(&m)?;
    let meta = range.rows().collect::<Vec<_>>();
    let field = |r: usize, key: &str| -> Result<String, MappingXlsxError> {
        let row = meta
            .get(r)
            .ok_or_else(|| error("missing workspace context"))?;
        if row.first().map(cell_text).as_deref() != Some(key) {
            return Err(error("malformed workspace context"));
        }
        Ok(row.get(1).map(cell_text).unwrap_or_default())
    };
    if field(0, "version")? != "1" {
        return Err(error("unsupported workspace workbook version"));
    }
    let mut context = String::new();
    for (i, row) in meta.iter().skip(3).enumerate() {
        if row.first().map(cell_text).unwrap_or_default() != i.to_string() {
            return Err(error("context chunks missing or reordered"));
        }
        context.push_str(
            &row.get(1)
                .map(|cell| match cell {
                    Data::String(text) => text.clone(),
                    other => cell_text(other),
                })
                .unwrap_or_default(),
        );
    }
    let range = workbook.worksheet_range(&c)?;
    let mut records = range.rows();
    let header = records
        .next()
        .ok_or_else(|| error("empty Collection sheet"))?;
    if header.iter().map(cell_text).collect::<Vec<_>>() != ["Device", "Source address", "Collect?"]
    {
        return Err(error("Collection headers changed"));
    }
    let mut choices = Vec::new();
    for row in records {
        if row.iter().all(|c| matches!(c, Data::Empty)) {
            continue;
        }
        let cell = |i| row.get(i).map(cell_text).unwrap_or_default();
        let enabled = match cell(2).trim() {
            "Yes" => true,
            "No" => false,
            _ => {
                return Err(error(
                    "Collect? must be explicitly Yes or No; blank never enables a source",
                ));
            }
        };
        choices.push(CollectionChoice {
            device: cell(0),
            address: cell(1),
            enabled,
        });
    }
    let result = WorkspaceBook {
        collection_base: field(1, "collection_base")?,
        draft_digest: field(2, "draft_digest")?,
        context,
        collection: choices,
    };
    validate(&result, rows)?;
    Ok(Some(result))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reader_refuses_blank_flags_and_broken_context_even_if_excel_validation_is_bypassed() {
        let rows = vec![RawMappingRow {
            device: "plc".into(),
            address: "i=85".into(),
            ..Default::default()
        }];
        let book = WorkspaceBook {
            collection_base: "a".repeat(64),
            draft_digest: "b".repeat(64),
            context: "context".into(),
            collection: vec![CollectionChoice {
                device: "plc".into(),
                address: "i=85".into(),
                enabled: true,
            }],
        };
        for kind in 0..4 {
            let mut workbook = Workbook::new();
            write(&mut workbook, &book, &rows).unwrap();
            match kind {
                0 => {
                    workbook
                        .worksheet_from_name(COLLECTION)
                        .unwrap()
                        .write_blank(1, 2, &Format::default())
                        .unwrap();
                }
                1 => {
                    workbook
                        .worksheet_from_name(COLLECTION)
                        .unwrap()
                        .write_string(1, 2, "Not sure")
                        .unwrap();
                }
                2 => {
                    workbook
                        .worksheet_from_name(CONTEXT)
                        .unwrap()
                        .write_number(3, 0, 9.)
                        .unwrap();
                }
                _ => {
                    workbook
                        .worksheet_from_name(COLLECTION)
                        .unwrap()
                        .write_string(2, 0, "plc")
                        .unwrap()
                        .write_string(2, 1, "i=85")
                        .unwrap()
                        .write_string(2, 2, "No")
                        .unwrap();
                }
            }
            let bytes = workbook.save_to_buffer().unwrap();
            let mut reader: Xlsx<_> =
                calamine::open_workbook_from_rs(std::io::Cursor::new(bytes)).unwrap();
            assert!(read(&mut reader, &rows).is_err(), "case {kind}");
        }
    }
}
