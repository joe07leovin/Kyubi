//! Workbooks (.xlsx, .xls, .ods) as tables: each sheet's rows as tab-separated text, so the
//! table readers (register maps) read them like CSV. calamine (pure Rust) opens them; sheets,
//! rows and cells are bounded by the document settings. The screen role runs this in a
//! confined child, never in the engine.
use crate::{Refused, Settings, refused};
use calamine::{Data, Reader};
use std::io::Cursor;

/// Whether bytes look like a workbook (a zip container, or the old binary format).
pub fn is_workbook(bytes: &[u8]) -> bool {
    bytes.starts_with(b"PK\x03\x04") || bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0])
}

fn cell(d: &Data) -> String {
    let text = match d {
        Data::Empty => String::new(),
        Data::String(s) => s.clone(),
        Data::Int(i) => i.to_string(),
        Data::Float(f) if f.fract() == 0.0 && f.abs() < 1e15 => format!("{f:.0}"),
        Data::Float(f) => f.to_string(),
        Data::Bool(b) => b.to_string(),
        other => other.to_string(),
    };
    // A cell never spans rows or columns of the text form.
    text.replace(['\t', '\n', '\r'], " ")
}

/// Each sheet's name and rows as tab-separated text.
///
/// # Errors
/// Not a workbook, or more sheets, rows or cells than the settings allow.
pub fn sheets(bytes: &[u8], settings: &Settings) -> Result<Vec<(String, String)>, Refused> {
    if bytes.len() > settings.document_bytes {
        return Err(refused("the workbook is larger than document_bytes"));
    }
    let mut book = calamine::open_workbook_auto_from_rs(Cursor::new(bytes.to_vec()))
        .map_err(|e| refused(format!("not a readable workbook: {e}")))?;
    let names = book.sheet_names();
    if names.len() > settings.sheets {
        return Err(refused("the workbook has more sheets than sheets allows"));
    }
    let mut out = Vec::new();
    let mut cells = 0usize;
    for name in names {
        let range = book
            .worksheet_range(&name)
            .map_err(|e| refused(format!("sheet {name}: {e}")))?;
        if range.height() > settings.lines {
            return Err(refused(format!(
                "sheet {name} has more rows than lines allows"
            )));
        }
        cells = cells.saturating_add(range.height().saturating_mul(range.width()));
        if cells > settings.xml_nodes {
            return Err(refused(
                "the workbook holds more cells than xml_nodes allows",
            ));
        }
        let text: Vec<String> = range
            .rows()
            .map(|r| r.iter().map(cell).collect::<Vec<_>>().join("\t"))
            .collect();
        out.push((name, text.join("\n")));
    }
    Ok(out)
}

/// The register findings of a workbook's sheets: each finding's place names its sheet and row.
///
/// # Errors
/// As [`sheets`], or more rows than findings allows.
pub fn registers(bytes: &[u8], settings: &Settings) -> Result<Vec<crate::Finding>, Refused> {
    let mut out = Vec::new();
    for (name, text) in sheets(bytes, settings)? {
        let left = settings.findings.saturating_sub(out.len());
        for mut f in crate::registers::read(&text, 0, "registers", left)? {
            f.place = format!("sheet {name}, {}", f.place);
            out.push(f);
        }
    }
    Ok(out)
}

/// The task name of a confined workbook read (the sandboxed child of the program).
pub const CONFINED_TASK: &str = "read-register-workbook";

/// What the confined child is handed: the site's bounds, then the workbook.
pub fn confined_input(settings: &Settings, bytes: &[u8]) -> Vec<u8> {
    let bounds = serde_json::to_vec(settings).unwrap_or_default();
    let mut out = Vec::with_capacity(4 + bounds.len() + bytes.len());
    out.extend_from_slice(
        &u32::try_from(bounds.len())
            .unwrap_or(u32::MAX)
            .to_be_bytes(),
    );
    out.extend_from_slice(&bounds);
    out.extend_from_slice(bytes);
    out
}

/// The confined child's work: the workbook's register findings, as JSON rows.
///
/// # Errors
/// The input is not [`confined_input`], or the workbook is refused (the reason).
pub fn confined_read(input: &[u8]) -> Result<Vec<u8>, String> {
    let len = input
        .get(..4)
        .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize)
        .ok_or("no bounds")?;
    let end = 4usize.checked_add(len).ok_or("no bounds")?;
    let settings: Settings =
        serde_json::from_slice(input.get(4..end).ok_or("no bounds")?).map_err(|e| e.to_string())?;
    let found = registers(input.get(end..).unwrap_or(&[]), &settings).map_err(|e| e.0)?;
    let rows: Vec<(&str, &str, &str, u32, &str)> = found
        .iter()
        .map(|f| {
            (
                f.kind.as_str(),
                f.subject.as_str(),
                f.value.as_str(),
                f.page,
                f.place.as_str(),
            )
        })
        .collect();
    serde_json::to_vec(&rows).map_err(|e| e.to_string())
}

/// The findings a confined child answered.
///
/// # Errors
/// The answer is not findings.
pub fn confined_findings(answer: &[u8]) -> Result<Vec<crate::Finding>, Refused> {
    let rows: Vec<(String, String, String, u32, String)> = serde_json::from_slice(answer)
        .map_err(|_| refused("the confined reader answered nothing readable"))?;
    Ok(rows
        .into_iter()
        .map(|(kind, subject, value, page, place)| crate::Finding {
            item: None,
            other_item: None,
            status: None,
            frame: None,
            position: None,
            relation: None,
            name: None,
            kind,
            subject,
            value,
            page,
            place,
            sure: crate::Sure::Medium,
            how: "registers".into(),
        })
        .collect())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn book(rows: &[&[&str]]) -> Vec<u8> {
        let mut workbook = rust_xlsxwriter::Workbook::new();
        let sheet = workbook.add_worksheet().set_name("EXAMPLE map").unwrap();
        for (r, row) in rows.iter().enumerate() {
            for (c, text) in row.iter().enumerate() {
                let (r, c) = (u32::try_from(r).unwrap(), u16::try_from(c).unwrap());
                match text.parse::<f64>() {
                    Ok(n) => sheet.write_number(r, c, n).unwrap(),
                    Err(_) => sheet.write_string(r, c, *text).unwrap(),
                };
            }
        }
        workbook.save_to_buffer().unwrap()
    }

    #[test]
    fn an_excel_register_list_reads_like_its_csv() {
        let bytes = book(&[
            &["Register", "Description", "Data type", "Unit", "Scale"],
            &["30001", "Voltage L1-N", "FLOAT32", "V", ""],
            &["40003", "Motor current", "UINT16", "A", "0.1"],
        ]);
        assert!(is_workbook(&bytes));
        let s = Settings::shipped().unwrap();
        let f = registers(&bytes, &s).unwrap();
        let shown: Vec<(&str, &str, &str)> = f
            .iter()
            .map(|f| (f.subject.as_str(), f.value.as_str(), f.place.as_str()))
            .collect();
        assert_eq!(
            shown,
            [
                (
                    "Voltage L1-N",
                    "input/0/float32 unit V",
                    "sheet EXAMPLE map, row 2"
                ),
                (
                    "Motor current",
                    "holding/2/uint16 scale 0.1 unit A",
                    "sheet EXAMPLE map, row 3"
                ),
            ]
        );
        // Through the confined child's protocol, the same findings.
        let answer = confined_read(&confined_input(&s, &bytes)).unwrap();
        let back = confined_findings(&answer).unwrap();
        assert_eq!(
            back.iter().map(|f| &f.value).collect::<Vec<_>>(),
            f.iter().map(|f| &f.value).collect::<Vec<_>>()
        );
    }

    #[test]
    fn hostile_workbooks_are_refused_with_a_reason() {
        let s = Settings::shipped().unwrap();
        assert!(
            sheets(b"PK\x03\x04 not a zip", &s)
                .unwrap_err()
                .0
                .contains("not a readable workbook")
        );
        let mut few = s.clone();
        few.lines = 1;
        let bytes = book(&[&["Register", "Name"], &["40001", "A"], &["40002", "B"]]);
        assert!(sheets(&bytes, &few).unwrap_err().0.contains("rows"));
        let mut tiny = s.clone();
        tiny.sheets = 0;
        assert!(sheets(&bytes, &tiny).unwrap_err().0.contains("sheets"));
        assert!(confined_read(b"\x00").is_err());
    }
}
