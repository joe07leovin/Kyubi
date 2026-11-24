//! Modbus register maps in documents: a table (CSV or tab-separated text, or the rows of a PDF
//! page) whose header names an address column and a name column. Each row becomes a `register`
//! finding with its row (or page line) as evidence: the native-modbus-read address it reads as
//! (`holding/99/float32/CDAB`), its name, unit, scale and meanings. A person confirms; the
//! confirmed findings make a device-profile pack ([`proposed_pack`]).
use crate::{Finding, Refused, Sure, refused};
use std::collections::BTreeMap;

/// Header words of each column (any case).
const ADDRESS: &[&str] = &[
    "address",
    "register",
    "reg",
    "register address",
    "modbus address",
    "addr",
    "start address",
    "offset",
];
const NAME: &[&str] = &[
    "name",
    "description",
    "parameter",
    "quantity",
    "point",
    "signal",
    "measurement",
];
const TYPE: &[&str] = &[
    "type",
    "data type",
    "datatype",
    "format",
    "data format",
    "value type",
];
const UNIT: &[&str] = &["unit", "units", "eng. unit", "engineering unit"];
const SCALE: &[&str] = &[
    "scale",
    "scaling",
    "multiplier",
    "factor",
    "resolution",
    "gain",
];
const TABLE: &[&str] = &[
    "function",
    "function code",
    "fc",
    "table",
    "register type",
    "area",
];
const ORDER: &[&str] = &["word order", "byte order", "endianness", "order"];
const MEANING: &[&str] = &[
    "values",
    "meaning",
    "states",
    "value meaning",
    "enumeration",
];

fn cells(row: &str) -> Vec<String> {
    cells_of(row, false)
}

/// A row's cells: delimited text, or (`page`) a PDF row whose cells are two or more spaces apart.
fn cells_of(row: &str, page: bool) -> Vec<String> {
    let delimiter = if page {
        ' '
    } else if row.contains('\t') {
        '\t'
    } else if row.matches(';').count() > row.matches(',').count() {
        ';'
    } else if row.contains(',') {
        ','
    } else {
        ' '
    };
    if delimiter == ' ' {
        // A PDF row: cells are runs of text two or more spaces apart.
        let mut out = Vec::new();
        for part in row.split("  ") {
            let t = part.trim();
            if !t.is_empty() {
                out.push(t.to_owned());
            }
        }
        return out;
    }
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

fn find(header: &[String], words: &[&str]) -> Option<usize> {
    header
        .iter()
        .position(|h| words.iter().any(|w| h.trim().eq_ignore_ascii_case(w)))
}

struct Columns {
    address: usize,
    name: usize,
    kind: Option<usize>,
    unit: Option<usize>,
    scale: Option<usize>,
    table: Option<usize>,
    order: Option<usize>,
    meaning: Option<usize>,
}

fn columns(header: &[String]) -> Option<Columns> {
    Some(Columns {
        address: find(header, ADDRESS)?,
        name: find(header, NAME)?,
        kind: find(header, TYPE),
        unit: find(header, UNIT),
        scale: find(header, SCALE),
        table: find(header, TABLE),
        order: find(header, ORDER),
        meaning: find(header, MEANING),
    })
}

/// Whether a text holds a register table (its header among the first lines).
pub fn is_map(text: &str) -> bool {
    text.lines().take(20).any(|l| columns(&cells(l)).is_some())
}

/// `40101` -> holding 100; `30001` -> input 0; `0x0010` -> 16 in the table the row names.
fn address(text: &str, table: Option<&str>) -> Option<(&'static str, u32)> {
    let t = text.trim();
    let named = table.map(str::to_ascii_lowercase);
    let table_of = |name: &Option<String>| -> Option<&'static str> {
        let n = name.as_deref()?;
        Some(
            if n.contains("coil") || n == "1" || n == "01" || n.contains("fc1") {
                "coil"
            } else if n.contains("discrete") || n == "2" || n == "02" {
                "discrete"
            } else if n.contains("input") || n == "4" || n == "04" || n.contains("fc4") {
                "input"
            } else if n.contains("holding")
                || n == "3"
                || n == "03"
                || n.contains("fc3")
                || n.contains("output")
            {
                "holding"
            } else {
                return None;
            },
        )
    };
    if let Some(hex) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        let n = u32::from_str_radix(hex, 16).ok()?;
        return Some((table_of(&named).unwrap_or("holding"), n));
    }
    let n: u32 = t.parse().ok()?;
    // Five- or six-digit Modbus reference numbers (1-based within their table).
    let reference = |base: u32| n.checked_sub(base + 1);
    if table_of(&named).is_none() {
        if (400_001..=465_536).contains(&n) {
            return Some(("holding", reference(400_000)?));
        }
        if (300_001..=365_536).contains(&n) {
            return Some(("input", reference(300_000)?));
        }
        if (40_001..=49_999).contains(&n) {
            return Some(("holding", reference(40_000)?));
        }
        if (30_001..=39_999).contains(&n) {
            return Some(("input", reference(30_000)?));
        }
        if (10_001..=19_999).contains(&n) {
            return Some(("discrete", reference(10_000)?));
        }
    }
    (n <= 65_535).then(|| (table_of(&named).unwrap_or("holding"), n))
}

fn kind(text: &str, table: &str) -> Option<&'static str> {
    if matches!(table, "coil" | "discrete") {
        return Some("bool");
    }
    let t = text.to_ascii_lowercase().replace([' ', '-', '_'], "");
    Some(match t.as_str() {
        "" | "uint16" | "u16" | "word" | "unsigned" | "unsigned16" | "uint" => "uint16",
        "int16" | "s16" | "i16" | "signed" | "signed16" | "int" | "short" => "int16",
        "uint32" | "u32" | "dword" | "unsigned32" | "udint" => "uint32",
        "int32" | "s32" | "i32" | "signed32" | "long" | "dint" => "int32",
        "float" | "float32" | "real" | "ieee754" | "f32" | "single" | "float32bit" => "float32",
        "float64" | "double" | "lreal" | "f64" => "float64",
        "uint64" | "u64" => "uint64",
        "int64" | "s64" => "int64",
        "bool" | "bit" | "boolean" => "bit0",
        _ => return None,
    })
}

fn order(text: &str) -> Option<&'static str> {
    let t = text.to_ascii_lowercase();
    Some(
        if t.contains("cdab")
            || t.contains("low word first")
            || t.contains("word swap")
            || t.contains("little endian word")
        {
            "CDAB"
        } else if t.contains("badc") || t.contains("byte swap") {
            "BADC"
        } else if t.contains("dcba") || t == "little endian" || t == "little" {
            "DCBA"
        } else if t.contains("abcd") || t.contains("high word first") || t.contains("big") {
            "ABCD"
        } else {
            return None;
        },
    )
}

/// The scale a cell gives: `0.1`, `x0.1`, `/10`, `1/100`.
fn scale(text: &str) -> Option<f64> {
    let t = text.trim().trim_start_matches(['x', 'X', '*', '×']);
    if t.is_empty() {
        return None;
    }
    if let Some(div) = t.strip_prefix('/') {
        return div
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|d| *d != 0.0)
            .map(|d| 1.0 / d);
    }
    if let Some((a, b)) = t.split_once('/') {
        let (a, b) = (a.trim().parse::<f64>().ok()?, b.trim().parse::<f64>().ok()?);
        return (b != 0.0).then(|| a / b);
    }
    t.parse::<f64>().ok().filter(|s| s.is_finite() && *s != 0.0)
}

/// `0=stopped, 1=running` or `0: stopped; 1: running`.
fn meanings(text: &str) -> Vec<(String, String)> {
    text.split([',', ';', '|'])
        .filter_map(|part| {
            let (k, v) = part.split_once('=').or_else(|| part.split_once(':'))?;
            let k = k.trim();
            (k.parse::<i64>().is_ok() && !v.trim().is_empty())
                .then(|| (k.to_owned(), v.trim().to_owned()))
        })
        .collect()
}

/// The register findings of a table's text. `page` is the page (0 for a file), lines count
/// from 1.
///
/// # Errors
/// More rows than `limit` findings.
pub fn read(text: &str, page: u32, how: &str, limit: usize) -> Result<Vec<Finding>, Refused> {
    let mut out = Vec::new();
    let mut columns_now: Option<Columns> = None;
    for (i, line) in text.lines().enumerate() {
        let row = cells_of(line, page != 0);
        if let Some(c) = columns(&row) {
            columns_now = Some(c);
            continue;
        }
        let Some(c) = &columns_now else { continue };
        let get = |i: Option<usize>| i.and_then(|i| row.get(i)).map_or("", String::as_str);
        let name = get(Some(c.name));
        let Some((table, register)) = address(get(Some(c.address)), c.table.map(|t| get(Some(t))))
        else {
            continue;
        };
        if name.is_empty() {
            continue;
        }
        let Some(k) = kind(get(c.kind), table) else {
            continue;
        };
        let mut addr = format!("{table}/{register}/{k}");
        if let Some(o) = order(get(c.order))
            && !matches!(k, "uint16" | "int16" | "bool" | "bit0")
        {
            addr.push('/');
            addr.push_str(o);
        }
        if !kyubi_register_map::valid_address(&addr) {
            continue;
        }
        let mut value = addr;
        if let Some(s) = scale(get(c.scale)).filter(|s| *s != 1.0) {
            value.push_str(&format!(" scale {s}"));
        }
        let unit = get(c.unit);
        if !unit.is_empty() {
            value.push_str(&format!(" unit {unit}"));
        }
        for (k, v) in meanings(get(c.meaning)) {
            value.push_str(&format!(" {k}={v}"));
        }
        if out.len() >= limit {
            return Err(refused(
                "the register table holds more rows than findings allows",
            ));
        }
        let line_no = u32::try_from(i + 1).unwrap_or(u32::MAX);
        out.push(Finding {
            kind: "register".into(),
            subject: name.to_owned(),
            value,
            page: if page == 0 { line_no } else { page },
            place: if page == 0 {
                format!("row {line_no}")
            } else {
                format!("page {page}, line {line_no}")
            },
            sure: Sure::Medium,
            how: how.into(),
        });
    }
    Ok(out)
}

/// A device-profile pack from confirmed register findings.
///
/// # Errors
/// A finding is not a register finding this module wrote, or the pack does not check.
pub fn proposed_pack(
    about: kyubi_register_map::About,
    confirmed: &[Finding],
) -> Result<kyubi_register_map::Pack, Refused> {
    let mut points = Vec::new();
    for f in confirmed.iter().filter(|f| f.kind == "register") {
        let mut words = f.value.split(' ');
        let address = words.next().unwrap_or("").to_owned();
        let mut point = kyubi_register_map::MapPoint {
            name: f.subject.clone(),
            address,
            unit: None,
            scale: 1.0,
            offset: 0.0,
            meanings: BTreeMap::new(),
            quantity: None,
            phase: None,
        };
        let rest: Vec<&str> = words.collect();
        let mut i = 0;
        while i < rest.len() {
            match rest[i] {
                "scale" => {
                    point.scale = rest.get(i + 1).and_then(|s| s.parse().ok()).unwrap_or(1.0);
                    i += 2;
                }
                "unit" => {
                    point.unit = rest.get(i + 1).map(|s| (*s).to_owned());
                    i += 2;
                }
                other => {
                    if let Some((k, v)) = other.split_once('=') {
                        point.meanings.insert(k.to_owned(), v.to_owned());
                    }
                    i += 1;
                }
            }
        }
        points.push(point);
    }
    let pack = kyubi_register_map::Pack {
        pack: about,
        point: points,
    };
    pack.check().map_err(|e| refused(e.0))?;
    Ok(pack)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    const CSV: &str = "EXAMPLE-EM3 register list
Register,Description,Data type,Unit,Scale,Word order
30001,Voltage L1-N,FLOAT32,V,,low word first
30007,Current L1,FLOAT32,A,,CDAB
40001,Drive state,UINT16,,,
40003,Motor current,UINT16,A,0.1,
0x0010,Power factor,INT16,,1/1000,
not a number,Ignored,UINT16,,,
40099,Bad type,COMPLEX,,,
";

    fn read_csv() -> Vec<Finding> {
        read(CSV, 0, "registers", 100).unwrap()
    }

    #[test]
    fn a_register_table_becomes_register_findings_with_their_rows() {
        let f = read_csv();
        let shown: Vec<(&str, &str, u32)> = f
            .iter()
            .map(|f| (f.subject.as_str(), f.value.as_str(), f.page))
            .collect();
        assert_eq!(
            shown,
            [
                ("Voltage L1-N", "input/0/float32/CDAB unit V", 3),
                ("Current L1", "input/6/float32/CDAB unit A", 4),
                ("Drive state", "holding/0/uint16", 5),
                ("Motor current", "holding/2/uint16 scale 0.1 unit A", 6),
                ("Power factor", "holding/16/int16 scale 0.001", 7),
            ]
        );
        assert!(
            f.iter()
                .all(|f| f.place.starts_with("row ") && f.sure == Sure::Medium)
        );
        assert!(is_map(CSV));
        assert!(!is_map("time,event\n2026-11-24,EXAMPLE tripped"));
    }

    #[test]
    fn a_manual_page_table_and_meanings_read_the_same() {
        let page = "Table 4  Status registers\nAddress   Name   Type   Values\n40001   Drive state   UINT16   0=stopped; 1=running; 2=fault\n";
        let f = read(page, 12, "registers", 100).unwrap();
        assert_eq!(f[0].value, "holding/0/uint16 0=stopped 1=running 2=fault");
        assert_eq!((f[0].page, f[0].place.as_str()), (12, "page 12, line 3"));
    }

    #[test]
    fn confirmed_rows_make_a_pack_and_hostile_tables_are_bounded() {
        let about = kyubi_register_map::About {
            name: "EXAMPLE-EM3 from its list".into(),
            maker: "EXAMPLE".into(),
            model: "EXAMPLE-EM3".into(),
            source: "EXAMPLE register list, rows 3-7".into(),
            licence: "Apache-2.0 OR MIT".into(),
            identity: None,
        };
        let pack = proposed_pack(about, &read_csv()).unwrap();
        assert_eq!(pack.point.len(), 5);
        let current = pack.point_at("1/holding/2/uint16").unwrap();
        assert_eq!((current.scale, current.unit.as_deref()), (0.1, Some("A")));
        assert_eq!(pack.points(4)[0], "4/input/0/float32/CDAB");
        // More rows than findings allows: refused, not cut.
        assert!(
            read(CSV, 0, "registers", 2)
                .unwrap_err()
                .0
                .contains("findings")
        );
        // A huge address, a quoted delimiter, an empty name: skipped or read whole, never a crash.
        let odd =
            "Address,Name,Type\n99999999,X,UINT16\n40001,\"A, quoted\",UINT16\n40002,,UINT16\n";
        let f = read(odd, 0, "registers", 10).unwrap();
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].subject, "A, quoted");
    }
}
