//! CSV adapter for the mapping file (ADR 0009, M3a step 4): reads and writes one row per channel
//! as [`RawMappingRow`]s. Reading accepts what spreadsheets save: a UTF-8 BOM, quoting, CRLF or LF,
//! `,`, `;` or tab as the separator, columns in any order, and a decimal comma in `min` and `max`
//! when the file is not comma-separated. Checking the rows is core's job (`check_mapping`); this
//! crate only turns bytes into text cells and back.

use kyubi_context::mapping_prefill::{RuleMeans, SiteRule};
use kyubi_context::mapping_revision::{ExportMetadata, MetadataError};
use kyubi_context::mapping_rules::{MappingStatus, RawMappingRow};
use kyubi_context::mapping_schema::{
    ColumnType, MappingSchema, SchemaVersion, SchemaVersionError, col,
};

/// The first cell of the first row of a file this adapter wrote: the schema version is in the
/// second cell, `kyubi_mapping_schema,1.0`. The header is the row below.
pub const VERSION_KEY: &str = "kyubi_mapping_schema";
/// Whether `value` is this format's version key. Another `…_mapping_schema` key is a file an
/// earlier development version wrote: refused, never read.
fn is_version_key(value: &str) -> Result<bool, MappingCsvError> {
    if value.eq_ignore_ascii_case(VERSION_KEY) {
        return Ok(true);
    }
    let lower = value.to_ascii_lowercase();
    if lower.ends_with("_mapping_schema") {
        return Err(MappingCsvError::Obsolete(value.to_owned()));
    }
    Ok(false)
}

/// Columns a file cannot do without: they name the tag in every problem message.
const REQUIRED: [&str; 2] = [col::DEVICE, col::ADDRESS];

const BOM: &[u8] = b"\xEF\xBB\xBF";

/// Why a mapping file could not be read or written.
#[derive(Debug, thiserror::Error)]
pub enum MappingCsvError {
    /// Present export metadata is malformed.
    #[error(transparent)]
    Metadata(#[from] MetadataError),
    /// The file is not UTF-8 text (for example Excel's "CSV" in a Windows code page).
    #[error("the file is not UTF-8 text; save it as \"CSV UTF-8\" and try again")]
    NotUtf8,
    /// There is no header row.
    #[error("the file is empty; the first row must name the columns")]
    Empty,
    /// A column the file cannot do without is not in the header.
    #[error("the header has no `{0}` column")]
    MissingColumn(&'static str),
    /// A column name appears twice in the header.
    #[error("the header names column `{0}` twice")]
    DuplicateColumn(String),
    /// A quote is opened and never closed, so the rest of the file would be read as one cell.
    #[error("a quote (\") is opened and never closed")]
    UnclosedQuote,
    /// The file is from a schema version this build does not read.
    #[error(transparent)]
    Schema(#[from] SchemaVersionError),
    /// The file was written by an earlier development version, with another version key.
    #[error(
        "the first row starts with `{0}`, written by an earlier development version; export the mapping again with this version"
    )]
    Obsolete(String),
    /// A line of a naming-rules file says something a rule cannot.
    #[error(
        "naming rule for {0:?}: select a declared meaning and a status (suggested, confirmed or ignore)"
    )]
    BadRule(String),
    /// The CSV itself is malformed.
    #[error("the file is not valid CSV: {0}")]
    Csv(#[from] csv::Error),
}

/// First characters a spreadsheet runs as a formula when it opens a CSV cell.
const FORMULA: [char; 6] = ['=', '+', '-', '@', '\t', '\r'];
/// Keep a cell text in a spreadsheet: a value a spreadsheet would run as a formula (tag names
/// come from devices and files nobody here wrote) gets a leading `'`. A plain number is never a
/// formula and stays as it is. A value that already starts with `'` gets one more, so
/// [`unguard`] gives back exactly what was written.
pub fn guard(cell: &str) -> std::borrow::Cow<'_, str> {
    let formula = cell.starts_with(FORMULA) && cell.trim().parse::<f64>().is_err();
    if formula || cell.starts_with('\'') {
        format!("'{cell}").into()
    } else {
        cell.into()
    }
}
/// The value [`guard`] was given.
pub fn unguard(cell: &str) -> &str {
    match cell.strip_prefix('\'') {
        Some(rest) if rest.starts_with(FORMULA) || rest.starts_with('\'') => rest,
        _ => cell,
    }
}

/// Reads a mapping file against the current schema: see [`read_mapping_with`].
pub fn read_mapping(
    schema: &MappingSchema,
    bytes: &[u8],
) -> Result<Vec<RawMappingRow>, MappingCsvError> {
    read_mapping_with(schema, bytes)
}

/// Reads a mapping file.
///
/// Row numbers are the spreadsheet's: the header is row 1 (row 2 under a schema version row), the
/// first data row the one below. Cells are trimmed. Rows with every cell empty (spreadsheets leave
/// them behind) are skipped but still counted, so the numbers in later messages match what the
/// engineer sees. A file without a schema version row is read as the current version. Columns the
/// schema does not list are kept in [`RawMappingRow::extra`], in the file's order.
pub fn read_mapping_with(
    schema: &MappingSchema,
    bytes: &[u8],
) -> Result<Vec<RawMappingRow>, MappingCsvError> {
    let bytes = bytes.strip_prefix(BOM).unwrap_or(bytes);
    let text = std::str::from_utf8(bytes).map_err(|_| MappingCsvError::NotUtf8)?;
    if text.trim().is_empty() {
        return Err(MappingCsvError::Empty);
    }
    if text.matches('"').count() % 2 == 1 {
        return Err(MappingCsvError::UnclosedQuote);
    }
    let (version, body) = split_version(text)?;
    if let Some(version) = version {
        version.check()?;
    }
    let first_row = if version.is_some() { 2 } else { 1 };
    if body.trim().is_empty() {
        return Err(MappingCsvError::Empty);
    }
    let delimiter = detect_delimiter(body);
    let mut reader = csv::ReaderBuilder::new()
        .delimiter(delimiter)
        .has_headers(false)
        .flexible(true)
        .from_reader(body.as_bytes());
    let mut records = reader.records();
    let header: csv::StringRecord = records
        .next()
        .ok_or(MappingCsvError::Empty)??
        .iter()
        .map(|cell| unguard(cell.trim()))
        .collect();
    let layout = Layout::of(schema, &header)?;
    let decimal_comma = delimiter != b',';
    let mut rows = Vec::new();
    for (index, record) in records.enumerate() {
        let record = record?;
        if record.iter().all(|cell| cell.trim().is_empty()) {
            continue;
        }
        let mut row = RawMappingRow {
            row: first_row + index + 1,
            ..RawMappingRow::default()
        };
        schema.bind_row(&mut row);
        for (name, kind, at) in &layout.known {
            let Some(at) = at else { continue };
            let value = record
                .get(*at)
                .map_or_else(String::new, |c| unguard(c.trim()).to_owned());
            let value = if decimal_comma && *kind == ColumnType::Number {
                with_decimal_point(value)
            } else {
                value
            };
            row.set_cell(name, value);
        }
        for (header, at) in &layout.extra {
            let value = record
                .get(*at)
                .map_or_else(String::new, |c| unguard(c.trim()).to_owned());
            row.set_extra(header, value);
        }
        rows.push(row);
    }
    Ok(rows)
}

/// Writes a mapping file against the current schema: see [`write_mapping_with`].
pub fn write_mapping(
    schema: &MappingSchema,
    rows: &[RawMappingRow],
) -> Result<Vec<u8>, MappingCsvError> {
    write_mapping_with(schema, rows)
}

/// Writes a mapping file: UTF-8 with a BOM (so Excel reads non-ASCII names right), comma-separated,
/// CRLF line ends, quoting only where needed. The first row holds the schema version, the header
/// the schema's columns and then every extra column any row has, in the order they first appear.
/// `RawMappingRow::row` is ignored.
pub fn write_mapping_with(
    schema: &MappingSchema,
    rows: &[RawMappingRow],
) -> Result<Vec<u8>, MappingCsvError> {
    write_mapping_with_metadata(schema, rows, None)
}

/// Writes export provenance in cells 3–6 of the existing schema-version
/// record: `base_digest,<digest>,captured_at,<UTC>`. Tag columns are unchanged.
pub fn write_mapping_with_metadata(
    schema: &MappingSchema,
    rows: &[RawMappingRow],
    metadata: Option<&ExportMetadata>,
) -> Result<Vec<u8>, MappingCsvError> {
    if let Some(metadata) = metadata {
        metadata.validate()?;
    }
    let mut writer = csv::WriterBuilder::new()
        .terminator(csv::Terminator::CRLF)
        .flexible(true)
        .from_writer(BOM.to_vec());
    let version = schema.version.to_string();
    let mut header = vec![VERSION_KEY, version.as_str()];
    if let Some(m) = metadata {
        header.extend(["base_digest", &m.base_digest, "captured_at", &m.captured_at]);
    }
    writer.write_record(header)?;
    let columns: Vec<&str> = schema
        .flat_columns()
        .iter()
        .map(|c| c.name.as_str())
        .collect();
    let extras = extra_headers(schema, rows);
    writer.write_record(
        columns
            .iter()
            .copied()
            .chain(extras.iter().map(String::as_str))
            .map(|cell| guard(cell).into_owned()),
    )?;
    for row in rows {
        writer.write_record(
            columns
                .iter()
                .copied()
                .chain(extras.iter().map(String::as_str))
                .map(|name| guard(schema.cell(row, name)).into_owned()),
        )?;
    }
    writer
        .into_inner()
        .map_err(|e| MappingCsvError::Csv(e.into_error().into()))
}

/// Reads optional provenance from the version record, including empty exports.
/// A partial/duplicate context is rejected, never treated as a legacy file.
pub fn read_export_metadata(bytes: &[u8]) -> Result<Option<ExportMetadata>, MappingCsvError> {
    let text = std::str::from_utf8(bytes.strip_prefix(BOM).unwrap_or(bytes))
        .map_err(|_| MappingCsvError::NotUtf8)?;
    let line = text.lines().next().unwrap_or("");
    let mut reader = csv::ReaderBuilder::new()
        .has_headers(false)
        .flexible(true)
        .delimiter(detect_delimiter(line))
        .from_reader(line.as_bytes());
    let Some(record) = reader.records().next() else {
        return Ok(None);
    };
    let record = record?;
    // Excel may pad the short version record to the width of the tag header.
    let meaningful = (0..record.len())
        .rev()
        .find(|&i| record.get(i).is_some_and(|s| !s.trim().is_empty()))
        .map_or(0, |i| i + 1);
    let versioned = match record.get(0) {
        Some(first) => is_version_key(first.trim())?,
        None => false,
    };
    if !versioned || meaningful <= 2 {
        return Ok(None);
    }
    if meaningful != 6
        || record.get(2) != Some("base_digest")
        || record.get(4) != Some("captured_at")
    {
        return Err(MetadataError.into());
    }
    let metadata = ExportMetadata {
        base_digest: record.get(3).unwrap_or_default().trim().to_owned(),
        captured_at: record.get(5).unwrap_or_default().trim().to_owned(),
    };
    metadata.validate()?;
    Ok(Some(metadata))
}

/// The extra columns of `rows`, each once, in the order they first appear; the schema's own
/// columns (`known`) are not among them.
fn extra_headers(schema: &MappingSchema, rows: &[RawMappingRow]) -> Vec<String> {
    let mut headers: Vec<String> = Vec::new();
    for row in rows {
        for (header, _) in row
            .extra
            .iter()
            .map(|(name, value)| (name, value))
            .chain(row.cells.iter().filter(|(name, _)| !schema.knows(name)))
        {
            if schema.column(header, None).is_none()
                && !headers
                    .iter()
                    .any(|known| known.eq_ignore_ascii_case(header))
            {
                headers.push(header.clone());
            }
        }
    }
    headers
}

/// A version row at the top of `text`, and the rest of the text.
fn split_version(text: &str) -> Result<(Option<SchemaVersion>, &str), MappingCsvError> {
    let (line, rest) = text.split_once('\n').unwrap_or((text, ""));
    let mut cells = line
        .trim_end_matches('\r')
        .split([',', ';', '\t'])
        .map(|c| c.trim().trim_matches('"').trim());
    let versioned = match cells.next() {
        Some(first) => is_version_key(first)?,
        None => false,
    };
    if !versioned {
        return Ok((None, text));
    }
    let given = cells.next().unwrap_or("");
    let version = SchemaVersion::parse(given)
        .ok_or_else(|| SchemaVersionError::Unreadable(given.to_owned()))?;
    Ok((Some(version), rest))
}

/// Picks the separator from the header line: whichever of `,` `;` tab is most frequent outside
/// quotes; `,` on a tie.
fn detect_delimiter(text: &str) -> u8 {
    let (mut commas, mut semicolons, mut tabs) = (0usize, 0usize, 0usize);
    let mut quoted = false;
    for c in text.chars() {
        match c {
            '"' => quoted = !quoted,
            '\n' | '\r' if !quoted => break,
            ',' if !quoted => commas += 1,
            ';' if !quoted => semicolons += 1,
            '\t' if !quoted => tabs += 1,
            _ => {}
        }
    }
    if semicolons > commas && semicolons >= tabs {
        b';'
    } else if tabs > commas {
        b'\t'
    } else {
        b','
    }
}

/// Where the schema's columns, and any others, are in a header.
struct Layout {
    /// Each column of the schema: its name, its type, and its position if the header has it.
    known: Vec<(String, ColumnType, Option<usize>)>,
    /// Columns the schema does not list: the header text and the position.
    extra: Vec<(String, usize)>,
}

impl Layout {
    fn of(schema: &MappingSchema, header: &csv::StringRecord) -> Result<Self, MappingCsvError> {
        let names: Vec<String> = header.iter().map(|h| h.trim().to_lowercase()).collect();
        for (i, name) in names.iter().enumerate() {
            if !name.is_empty() && names[..i].contains(name) {
                return Err(MappingCsvError::DuplicateColumn(name.clone()));
            }
        }
        let flat = schema.flat_columns();
        let known: Vec<(String, ColumnType, Option<usize>)> = flat
            .iter()
            .map(|c| {
                let lower = c.name.to_lowercase();
                (
                    c.name.clone(),
                    c.kind,
                    names.iter().position(|n| *n == lower),
                )
            })
            .collect();
        for required in REQUIRED {
            let found = known
                .iter()
                .find(|(name, _, _)| name.eq_ignore_ascii_case(schema.column_name(required)))
                .and_then(|(_, _, at)| *at);
            if found.is_none() {
                return Err(MappingCsvError::MissingColumn(required));
            }
        }
        let extra = header
            .iter()
            .enumerate()
            .filter(|(_, h)| !h.trim().is_empty())
            .filter(|(i, _)| !known.iter().any(|(_, _, at)| *at == Some(*i)))
            .map(|(i, h)| (h.trim().to_owned(), i))
            .collect();
        Ok(Self { known, extra })
    }
}

/// `1,5` becomes `1.5`; anything that is not a number with one decimal comma is left alone.
fn with_decimal_point(value: String) -> String {
    let swapped = value.replacen(',', ".", 1);
    if value.contains(',') && swapped.parse::<f64>().is_ok() {
        swapped
    } else {
        value
    }
}

/// The header of a naming-rules file.
const RULES_HEADER: [&str; 4] = ["tag contains", "means", "value", "status"];

/// One stored naming rule: what a tag containing a word means, and whether the engineer said to use
/// it (`Confirmed`), is not sure (`Suggested`) or said no (`Ignore`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredRule {
    /// The rule.
    pub rule: SiteRule,
    /// Only `Confirmed` rules are applied.
    pub status: MappingStatus,
}

/// Writes the naming rules as CSV: `tag contains, means, value, status`, UTF-8 with a BOM, CRLF.
pub fn write_site_rules(rules: &[StoredRule]) -> Result<Vec<u8>, MappingCsvError> {
    let mut writer = csv::WriterBuilder::new()
        .terminator(csv::Terminator::CRLF)
        .from_writer(BOM.to_vec());
    writer.write_record(RULES_HEADER)?;
    for stored in rules {
        writer.write_record(
            [
                stored.rule.contains.as_str(),
                stored.rule.means.kind(),
                stored.rule.means.value(),
                stored.status.as_str(),
            ]
            .map(|cell| guard(cell).into_owned()),
        )?;
    }
    writer
        .into_inner()
        .map_err(|e| MappingCsvError::Csv(e.into_error().into()))
}

/// Reads a naming-rules file written by [`write_site_rules`]. A line whose meaning or status is not
/// one a rule can have is an error: nothing is applied on a guess.
pub fn read_site_rules(
    schema: &MappingSchema,
    bytes: &[u8],
) -> Result<Vec<StoredRule>, MappingCsvError> {
    let bytes = bytes.strip_prefix(BOM).unwrap_or(bytes);
    let mut reader = csv::ReaderBuilder::new().from_reader(bytes);
    let header = reader.headers()?.clone();
    if header.iter().map(str::trim).ne(RULES_HEADER) {
        return Err(MappingCsvError::MissingColumn("tag contains"));
    }
    let mut rules = Vec::new();
    for record in reader.records() {
        let record = record?;
        let cell = |at: usize| unguard(record.get(at).unwrap_or_default().trim());
        let (Some(means), Some(status)) = (
            RuleMeans::from_kind(cell(1), cell(2), schema),
            MappingStatus::parse(cell(3)),
        ) else {
            return Err(MappingCsvError::BadRule(cell(0).to_owned()));
        };
        rules.push(StoredRule {
            rule: SiteRule {
                contains: cell(0).to_owned(),
                means,
            },
            status,
        });
    }
    Ok(rules)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn site_rules_round_trip_with_commas_and_quotes() {
        let rules = vec![
            StoredRule {
                rule: SiteRule {
                    contains: "TK, \"big\"".into(),
                    means: RuleMeans::new("equipment_class", "equipment class", "tank".into()),
                },
                status: MappingStatus::Confirmed,
            },
            StoredRule {
                rule: SiteRule {
                    contains: "FIC".into(),
                    means: RuleMeans::new("uom", "eng. units", "m3/h".into()),
                },
                status: MappingStatus::Suggested,
            },
        ];
        let bytes = write_site_rules(&rules).unwrap();
        assert_eq!(
            read_site_rules(&schema_fixture::schema(), &bytes).unwrap(),
            rules
        );
        assert!(matches!(
            read_site_rules(
                &schema_fixture::schema(),
                b"tag contains,means,value,status\nx,sings,y,confirmed\n"
            ),
            Err(MappingCsvError::BadRule(_))
        ));
    }

    #[test]
    fn cells_a_spreadsheet_would_run_are_kept_as_text_and_read_back_exactly() {
        let hostile = [
            "=cmd|' /C calc'!A0",
            "+SUM(A1)",
            "-2+3",
            "@SUM(1)",
            "\tx",
            "'=already",
            "'plain",
        ];
        let rows: Vec<_> = hostile.iter().map(|tag| row("plc1", tag)).collect();
        let bytes = write_mapping(&schema_fixture::schema(), &rows).unwrap();
        let text = String::from_utf8_lossy(&bytes);
        for line in text.lines().skip(2) {
            let address = line.split(',').nth(1).unwrap().trim_start_matches('"');
            assert!(address.starts_with('\''), "{line}");
        }
        let back = read_mapping(&schema_fixture::schema(), &bytes).unwrap();
        assert_eq!(
            back.iter().map(|r| r.address.as_str()).collect::<Vec<_>>(),
            hostile
        );
        // A plain number is not a formula and is written unchanged.
        assert_eq!(guard("-10.5"), "-10.5");
        assert_eq!(guard("tank"), "tank");
        let rules = vec![StoredRule {
            rule: SiteRule {
                contains: "=HYPERLINK(\"http://x\")".into(),
                means: RuleMeans::new("uom", "eng. units", "@bad".into()),
            },
            status: MappingStatus::Suggested,
        }];
        let bytes = write_site_rules(&rules).unwrap();
        assert!(String::from_utf8_lossy(&bytes).contains("'=HYPERLINK"));
        assert_eq!(
            read_site_rules(&schema_fixture::schema(), &bytes).unwrap(),
            rules
        );
    }

    fn row(device: &str, address: &str) -> RawMappingRow {
        RawMappingRow {
            device: device.into(),
            address: address.into(),
            ..RawMappingRow::default()
        }
    }

    #[test]
    fn header_in_any_order_and_case_with_unknown_columns() {
        let rows = read_mapping(
            &schema_fixture::schema(),
            b"Notes,ADDRESS, Device \nhi,ns=3;s=A,plc\n",
        )
        .unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(
            (rows[0].device.as_str(), rows[0].address.as_str()),
            ("plc", "ns=3;s=A")
        );
        assert_eq!(rows[0].row, 2);
    }

    #[test]
    fn blank_rows_are_skipped_but_counted() {
        let rows = read_mapping(
            &schema_fixture::schema(),
            b"device;address\r\n;\r\nplc;a\r\n;;\r\nplc;b\r\n",
        )
        .unwrap();
        let numbers: Vec<usize> = rows.iter().map(|r| r.row).collect();
        assert_eq!(numbers, [3, 5]);
    }

    #[test]
    fn decimal_comma_only_when_not_comma_separated() {
        let semi = read_mapping(
            &schema_fixture::schema(),
            b"device;address;min;max\nplc;a;-1,5;1e3\n",
        )
        .unwrap();
        assert_eq!(
            (semi[0].min.as_str(), semi[0].max.as_str()),
            ("-1.5", "1e3")
        );
        let comma = read_mapping(
            &schema_fixture::schema(),
            b"device,address,min,max\nplc,a,\"1,5\",abc\n",
        )
        .unwrap();
        assert_eq!(comma[0].min, "1,5");
    }

    #[test]
    fn errors_are_plain() {
        let missing = read_mapping(&schema_fixture::schema(), b"device,site\nplc,x\n").unwrap_err();
        assert_eq!(missing.to_string(), "the header has no `address` column");
        assert!(matches!(
            read_mapping(&schema_fixture::schema(), b"  \n"),
            Err(MappingCsvError::Empty)
        ));
        assert!(matches!(
            read_mapping(&schema_fixture::schema(), b"device,address\n\xE4,x\n"),
            Err(MappingCsvError::NotUtf8)
        ));
        let twice =
            read_mapping(&schema_fixture::schema(), b"device,address,device\n").unwrap_err();
        assert_eq!(twice.to_string(), "the header names column `device` twice");
        assert!(matches!(
            read_mapping(&schema_fixture::schema(), b"device,address\n\"plc,a\n"),
            Err(MappingCsvError::UnclosedQuote)
        ));
    }

    #[test]
    fn written_file_has_bom_header_and_quotes_only_where_needed() {
        let bytes = write_mapping(&schema_fixture::schema(), &[row("plc", "ns=3;s=A,B")]).unwrap();
        let text = String::from_utf8(bytes).unwrap();
        assert!(text.starts_with("\u{feff}kyubi_mapping_schema,1.1\r\ndevice,address,site,"));
        let empty_cells = ",".repeat(schema_fixture::schema().flat_columns().len() - 2);
        assert!(text.ends_with(&format!("plc,\"ns=3;s=A,B\"{empty_cells}\r\n")));
    }
    #[test]
    fn provenance_extends_only_the_version_record_and_survives_empty_exports() {
        let metadata = ExportMetadata {
            base_digest: "a".repeat(64),
            captured_at: "2026-11-02 23:00 UTC".into(),
        };
        let schema = schema_fixture::schema();
        for rows in [
            vec![],
            vec![RawMappingRow {
                device: "plc".into(),
                address: "i=85".into(),
                ..RawMappingRow::default()
            }],
        ] {
            let bytes = write_mapping_with_metadata(&schema, &rows, Some(&metadata)).unwrap();
            assert_eq!(
                read_export_metadata(&bytes).unwrap(),
                Some(metadata.clone())
            );
            assert_eq!(
                read_mapping(&schema_fixture::schema(), &bytes)
                    .unwrap()
                    .len(),
                rows.len()
            );
            // A file an earlier development version wrote is refused, never read.
            let previous = String::from_utf8(bytes.clone()).unwrap().replacen(
                VERSION_KEY,
                "old_mapping_schema",
                1,
            );
            assert!(matches!(
                read_export_metadata(previous.as_bytes()),
                Err(MappingCsvError::Obsolete(_))
            ));
            assert!(matches!(
                read_mapping(&schema_fixture::schema(), previous.as_bytes()),
                Err(MappingCsvError::Obsolete(_))
            ));
        }
        assert!(
            read_export_metadata(&write_mapping(&schema_fixture::schema(), &[]).unwrap())
                .unwrap()
                .is_none()
        );
        assert!(read_export_metadata(b"kyubi_mapping_schema,1.1,base_digest,none\r\n").is_err());
    }
}

#[cfg(test)]
#[path = "../../kyubi-context/tests/support/schema.rs"]
mod schema_fixture;

#[cfg(test)]
mod renamed_columns {
    use super::*;
    #[test]
    #[allow(clippy::unwrap_used)]
    fn schema_owns_physical_names_and_keeps_typed_identity() {
        use kyubi_context::{
            mapping_schema::{Column, SchemaVersion, Sheet},
            schema_pack::SchemaPack,
        };
        let pack = SchemaPack {
            slots: [
                ("DEVICE".into(), "source_id".into()),
                ("ADDRESS".into(), "point_id".into()),
            ]
            .into(),
            ..Default::default()
        };
        let schema = MappingSchema::new(
            SchemaVersion::CURRENT,
            vec![
                Column::text("source_id", Sheet::Signals, 0, 20, "Source"),
                Column::text("point_id", Sheet::Signals, 1, 20, "Point"),
            ],
        )
        .bind(&pack);
        let rows = read_mapping(&schema, b"source_id,point_id\r\nsource-a,point-a\r\n").unwrap();
        assert_eq!(rows[0].device, "source-a");
        assert_eq!(rows[0].address, "point-a");
        let output = write_mapping(&schema, &rows).unwrap();
        assert!(
            String::from_utf8(output.clone())
                .unwrap()
                .contains("source_id,point_id")
        );
        assert_eq!(
            read_mapping(&schema, &output).unwrap()[0].device,
            "source-a"
        );
    }
}
