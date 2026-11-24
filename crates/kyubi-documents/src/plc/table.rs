//! Symbol tables as delimited text (Mitsubishi GX Works label and device-comment exports,
//! Omron Sysmac variable tables): a header row names the columns; each row after it is a
//! symbol with its type, address, comment and initial value. Linear in the text.
use super::{Out, Table};
use crate::Refused;

/// Split one row by `delimiter`, honouring double quotes ("a, b" stays one cell).
fn cells(row: &str, delimiter: char) -> Vec<String> {
    let mut out = Vec::new();
    let mut cell = String::new();
    let mut quoted = false;
    let mut chars = row.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                cell.push('"');
                chars.next();
            }
            '"' => quoted = !quoted,
            c if c == delimiter && !quoted => out.push(std::mem::take(&mut cell)),
            c => cell.push(c),
        }
    }
    out.push(cell);
    out.into_iter().map(|c| c.trim().to_owned()).collect()
}

fn column(header: &[String], names: &[String]) -> Option<usize> {
    header
        .iter()
        .position(|h| names.iter().any(|n| n.eq_ignore_ascii_case(h)))
}

/// The header: its line index, delimiter and cells, when the text is this table (within its
/// first lines).
pub(super) fn header(table: &Table, text: &str) -> Option<(usize, char, Vec<String>)> {
    for (i, line) in text.lines().take(8).enumerate() {
        for d in &table.delimiters {
            let d = match d.as_str() {
                "\\t" | "\t" => '\t',
                other => other.chars().next()?,
            };
            let row = cells(line, d);
            if row.len() < 2 || column(&row, &table.name).is_none() {
                continue;
            }
            if !table.marker.is_empty() && column(&row, &table.marker).is_none() {
                continue;
            }
            return Some((i, d, row));
        }
    }
    None
}

/// Read the table's symbols.
pub(super) fn read(table: &Table, text: &str, out: &mut Out<'_>) -> Result<(), Refused> {
    let Some((at, delimiter, head)) = header(table, text) else {
        return Ok(());
    };
    let name = column(&head, &table.name);
    let ty = column(&head, &table.type_);
    let address = column(&head, &table.address);
    let comment = column(&head, &table.comment);
    let initial = column(&head, &table.initial);
    for (i, line) in text.lines().enumerate().skip(at + 1) {
        let row = cells(line, delimiter);
        let get = |c: Option<usize>| c.and_then(|c| row.get(c)).map_or("", String::as_str);
        let symbol = get(name);
        if symbol.is_empty() {
            continue;
        }
        let line_no = u32::try_from(i + 1).unwrap_or(u32::MAX);
        let init = get(initial);
        out.symbol(
            symbol,
            get(ty),
            Some(get(address)),
            get(comment),
            (!init.is_empty()).then_some(init),
            false,
            line_no,
            "",
        )?;
    }
    Ok(())
}
