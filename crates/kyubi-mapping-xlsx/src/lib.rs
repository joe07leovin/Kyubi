//! Excel workbook adapter for the mapping file (ADR 0009, "Workbook for OT engineers"): the same
//! rows as the CSV, as a workbook an OT engineer fills in with drop-downs and colours. Checking the
//! rows is core's job (`check_mapping`); this crate only turns rows into cells and back.
//!
//! The workbook has these sheets, laid out from the [`MappingSchema`]:
//!
//! * **How to**: the schema version, then how to fill it in, generated from the columns' help text
//!   and the enums' value descriptions.
//! * **Tags**: one row per PLC tag. The PLC tag column is written by the export from the browse
//!   path and is read-only (grey, locked); engineers never type it, and a tag the export did not
//!   write is refused on import. Then "Use it?" (the decision, frozen with the PLC tag), then the
//!   cells to check: the active schema's semantic fields,
//!   Eng. units, Range low, Range high, Batch tag?, and Note. On top: a progress line (reviewed,
//!   Yes, No, and in red what needs fixing) and a line with the origin, device, export time and
//!   schema version. Each header has hover help with an example, and a grey example row sits under
//!   it. The only strong colours are on "Use it?" (green Yes, grey No, yellow Not sure) and red
//!   for a cell that is empty although "Use it?" is Yes. Cells the export only guessed are in one
//!   subtle lighter style that goes away as soon as the cell differs from the suggestion. A tag the
//!   PLC no longer has is kept and marked in the Note column. What the engineer sees in a cell is
//!   what is imported: a cleared cell is read as cleared.
//! * **Equipment summary**: one row per machine, with its signal count and confidence. A Yes or No in
//!   its "Use it?" applies to every signal of the machine that is still Not sure, recorded as
//!   "approved via equipment summary" (a signal suggested as No stays Not sure).
//! * **Naming rules (advanced)**: "a tag that contains ... means ...", applied on the next export,
//!   with one worked example line. Every rule needs an explicit answer; only Yes applies.
//! * **Allowed words**: each value a drop-down offers, with a one-line meaning, and the equipment
//!   class guessed for each piece of equipment. It is the last sheet a person sees.
//! * **Technical** (hidden): one row per PLC tag with technical identifiers the Tags sheet does not
//!   show (device, address, UCUM code, display name, reason, guesses). It never holds a value that
//!   a visible cell shows, so it cannot override what the engineer sees.
//!
//! Columns the schema does not list are kept: after the Note column on the Tags sheet, in a row's
//! `extra` cells.

use std::collections::HashSet;
use std::fmt;
use std::io::Cursor;

use calamine::{Data, Range, Reader as _, Xlsx, open_workbook_from_rs};
use kyubi_context::mapping_asset::normalise_part;
use kyubi_context::mapping_equipment::disagreeing_columns;
use kyubi_context::mapping_ontology::{Unit, unit_code, unit_display};
use kyubi_context::mapping_prefill::{RuleMeans, RuleProposal, SiteRule};
use kyubi_context::mapping_revision::{ExportMetadata, MetadataError};
use kyubi_context::mapping_rules::{MappingStatus, RawMappingRow};
use kyubi_context::mapping_schema::{
    AllowedSource, Column, ColumnType, Group, MappingSchema, SchemaVersion, SchemaVersionError,
    Sheet, col,
};
use kyubi_context::mapping_suggest::readable_name;
use kyubi_context::schema_pack::Role;
use rust_xlsxwriter::{
    Color, ConditionalFormatFormula, DataValidation, DataValidationErrorStyle, Format, Formula,
    Note, ProtectionOptions, Workbook, Worksheet,
};

const HOW_TO: &str = "How to";
/// The first sheet of workbooks an earlier development version wrote; such workbooks are refused.
const OBSOLETE_HOW_TO: &str = "Instructions";
const TAGS: &str = "Tags";
const EQUIPMENT_SUMMARY: &str = "Equipment summary";
/// The Equipment summary's answer column, headed as on the Tags sheet.
const SUMMARY_ANSWER: &str = "Use it?";
/// The header row of the Equipment summary; a line on how it works sits above it.
const SUMMARY_HEADER_ROW: u32 = 1;
/// The confidence words, best first.
const CONFIDENCE_WORDS: [&str; 3] = ["High", "Medium", "Low"];
/// How the export starts the Note of a spare or diagnostic tag it suggests saying No to.
const SUGGEST_NO: &str = "Suggest No:";
/// What a signal's reason says when a Yes on its machine approved it.
pub const APPROVED_VIA: &str = kyubi_context::mapping_review::EQUIPMENT_SUMMARY_APPROVAL;
/// What a signal's reason says when a No on its machine declined it.
pub const DECLINED_VIA: &str = "declined via equipment summary";
const ALLOWED: &str = "Allowed words";
const TECHNICAL: &str = "Technical";

/// The header of the column the export fills with the PLC tag.
/// Headers of the units table on the Allowed-words sheet; the reader finds the table by them.
const UNITS_WRITTEN_AS: &str = "Eng. unit written as";
const UNITS_STORED_AS: &str = "Kept in the file as";

const PLC_TAG: &str = "PLC tag";
/// What the PLC tag column's header says on hover, and the How-to sheet.
const PLC_TAG_HELP: &str = "The tag as the PLC names it. The export fills this in; you cannot change it. Tags cannot be added by hand.";
/// The header of the column that says why a row needs a look.
const NOTE: &str = "Note";

/// What a line of the How-to sheet starts with where it names the schema version.
const VERSION_LABEL: &str = "Schema version ";

/// The rows above the first tag: progress line, top line, headers, example.
const PROGRESS_ROW: u32 = 0;
const TOP_ROW: u32 = 1;
/// The column of the Tags sheet's progress line that says what needs fixing.
const NEEDS_FIXING_COL: u16 = 2;
const HEADER_ROW: u32 = 2;
const EXAMPLE_ROW: u32 = 3;
const FIRST_TAG_ROW: u32 = 4;

/// How the Technical sheet is named in a formula.
const TECHNICAL_REF: &str = "Technical";
/// The header of the Technical column that holds the export's suggestions as the Tags sheet shows
/// them, `name=value;name=value`. It only drives the guess style; the reader never uses it.
const GUESSES_SHOWN: &str = "suggested as shown";

/// One ontology term, for the Allowed-words sheet.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AllowedTerm {
    /// The value written in the cell.
    pub name: String,
    /// One line on what it means.
    pub description: String,
    /// A broader term of the same list; empty if none.
    pub parent: String,
}

/// The lists behind the drop-downs.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AllowedValues {
    /// ONT-001 equipment classes.
    pub equipment_classes: Vec<AllowedTerm>,
    /// ONT-001 signal properties.
    pub signal_properties: Vec<AllowedTerm>,
    /// The units table: shown as people write a unit, stored as its code. It is written to the
    /// Allowed-words sheet, and a workbook is read back with the table it carries.
    pub units: Vec<Unit>,
}

/// One line of the Naming rules sheet: a rule and whether the engineer said to use it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleLine {
    /// The rule.
    pub rule: SiteRule,
    /// `Confirmed` (Yes) rules are applied by the next export; `Suggested` (Not sure) ones, such as
    /// a proposal, are kept but not applied; `Ignore` (No) ones are kept for the record.
    pub status: MappingStatus,
    /// Why the line is there, for people (a proposal says how many corrections follow it). Not read
    /// back.
    pub note: String,
}

impl RuleLine {
    /// A proposal made from the engineers' corrections, waiting for a Yes.
    pub fn proposed(proposal: &RuleProposal) -> Self {
        Self {
            rule: proposal.rule.clone(),
            status: MappingStatus::Suggested,
            note: format!(
                "Proposed: {} corrected rows follow this pattern. Say Yes to use it.",
                proposal.rows
            ),
        }
    }
}

/// What a workbook holds: the tag rows and the naming rules.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WorkbookData {
    /// Versioned collection intent/context; absent in legacy files.
    pub workspace: Option<workspace::WorkspaceBook>,
    /// Export base and capture time; absent in older workbooks.
    pub export: Option<ExportMetadata>,
    /// One row per PLC tag.
    pub rows: Vec<RawMappingRow>,
    /// The Naming rules sheet.
    pub rules: Vec<RuleLine>,
    /// What the Tags sheet's top line says about where the workbook is from.
    pub info: SheetInfo,
    /// What the Equipment summary's answers did to the rows; filled in by reading only.
    pub bulk: EquipmentAnswers,
}

/// Where a workbook is from, for the top line of the Tags sheet.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SheetInfo {
    /// Explicit values keyed by declared field name; absent values come from the rows.
    pub cells: std::collections::BTreeMap<String, String>,
    /// The device; empty takes it from the rows.
    pub device: String,
    /// When the workbook was exported, as the text to show; empty leaves it out.
    pub exported_at: String,
}

/// A row of the Tags sheet whose PLC tag the export did not write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownTag {
    /// The sheet's row number.
    pub row: usize,
    /// The PLC tag as typed; empty if the cell is empty.
    pub tag: String,
}

/// Every unknown tag found in a workbook.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownTags(pub Vec<UnknownTag>);

impl fmt::Display for UnknownTags {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, t) in self.0.iter().enumerate() {
            if i > 0 {
                writeln!(f)?;
            }
            if t.tag.is_empty() {
                write!(
                    f,
                    "row {}: the PLC tag is empty; tags come from the export and cannot be added by hand.",
                    t.row
                )?;
            } else {
                write!(
                    f,
                    "row {}: the PLC tag {:?} is not one the export wrote; tags cannot be added or renamed in the workbook.",
                    t.row, t.tag
                )?;
            }
        }
        Ok(())
    }
}

/// Every problem found on the Naming rules sheet, in plain words, one per line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SiteRuleProblems(pub Vec<String>);

impl fmt::Display for SiteRuleProblems {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0.join("\n"))
    }
}

/// Why a workbook could not be read or written.
#[derive(Debug, thiserror::Error)]
pub enum MappingXlsxError {
    /// Invalid workspace collection/context.
    #[error("workspace workbook: {0}")]
    Workspace(String),
    /// Present export provenance is malformed.
    #[error(transparent)]
    Metadata(#[from] MetadataError),
    /// The bytes are not an `.xlsx` workbook.
    #[error("the file is not an .xlsx workbook ({0}); save it as \"Excel Workbook (.xlsx)\"")]
    NotWorkbook(String),
    /// A sheet is missing.
    #[error("the workbook has no `{0}` sheet")]
    MissingSheet(&'static str),
    /// The workbook was written by an earlier development version.
    #[error(
        "the workbook has an `Instructions` sheet instead of `How to`: it was written by an earlier development version; export the mapping again with this version"
    )]
    Obsolete,
    /// A sheet has no cells at all.
    #[error("the `{0}` sheet is empty; its header row must name the columns")]
    EmptySheet(&'static str),
    /// A column the sheet cannot do without is not in its header.
    #[error("the `{sheet}` sheet has no `{column}` column")]
    MissingColumn {
        /// The sheet.
        sheet: &'static str,
        /// The column.
        column: &'static str,
    },
    /// A column name appears twice in a header.
    #[error("the `{sheet}` sheet names column `{column}` twice")]
    DuplicateColumn {
        /// The sheet.
        sheet: &'static str,
        /// The column.
        column: String,
    },
    /// Rows of the Tags sheet name a PLC tag the export did not write.
    #[error("{0}")]
    UnknownTags(UnknownTags),
    /// Lines of the Naming rules sheet that do not say what a tag means, or have no clear answer.
    #[error("{0}")]
    SiteRules(SiteRuleProblems),
    /// Rows of the Equipment summary whose answer is not Yes, No or Not sure.
    #[error("{0}")]
    EquipmentSummary(SiteRuleProblems),
    /// The workbook is from a schema version this build does not read.
    #[error(transparent)]
    Schema(#[from] SchemaVersionError),
    /// The workbook could not be built.
    #[error("cannot write the workbook: {0}")]
    Write(#[from] rust_xlsxwriter::XlsxError),
    /// A sheet could not be read.
    #[error("cannot read the workbook: {0}")]
    Read(#[from] calamine::XlsxError),
}

/// The answers in the order the lists show them.
const ANSWERS: [MappingStatus; 3] = [
    MappingStatus::Confirmed,
    MappingStatus::Ignore,
    MappingStatus::Suggested,
];

/// Visible columns, ordered by the active pack and de-duplicated by field identity.
fn tag_columns(schema: &MappingSchema) -> Vec<&Column> {
    let mut columns: Vec<&Column> = schema
        .columns()
        .iter()
        .filter(|c| c.group != Group::Technical)
        .collect();
    columns.sort_by_key(|c| {
        (
            c.view_order,
            u8::from(c.sheet == Sheet::Signals),
            c.position,
        )
    });
    let mut seen: HashSet<&str> = HashSet::new();
    columns.retain(|c| seen.insert(c.name.as_str()));
    columns
}

/// The columns the Technical sheet keeps beside the PLC tag: the plumbing group, each name once.
fn technical_columns(schema: &MappingSchema) -> Vec<&Column> {
    let mut seen: HashSet<&str> = HashSet::new();
    schema
        .flat_columns()
        .into_iter()
        .filter(|c| c.group == Group::Technical && seen.insert(c.name.as_str()))
        .collect()
}

/// The cell that names each row on the Tags sheet: the tag's own name, or its whole address if
/// two rows would share a name.
fn plc_tags(rows: &[RawMappingRow]) -> Vec<String> {
    let mut used: HashSet<String> = HashSet::new();
    rows.iter()
        .map(|row| {
            let mut tag = row.source_name().to_owned();
            if tag.is_empty() || used.contains(&tag) {
                tag.clone_from(&row.address);
            }
            let base = tag.clone();
            let mut n = 2;
            while !used.insert(tag.clone()) {
                tag = format!("{base} ({n})");
                n += 1;
            }
            tag
        })
        .collect()
}

struct Styles {
    policy: kyubi_core::configuration::PresentationPolicy,
    title: Format,
    wrap: Format,
    red_text: Format,
    tag: Format,
    locked: Format,
    example: Format,
    editable: Format,
    guess: Format,
    yes: Format,
    no: Format,
    not_sure: Format,
    missing: Format,
}

impl Styles {
    fn new(policy: kyubi_core::configuration::PresentationPolicy) -> Self {
        Self {
            policy,
            title: Format::new().set_bold().set_font_size(14),
            wrap: Format::new().set_text_wrap(),
            red_text: Format::new()
                .set_bold()
                .set_font_color(Color::RGB(policy.workbook_red_text)),
            tag: Format::new().set_background_color(Color::RGB(policy.workbook_grey_light)),
            locked: Format::new(),
            example: Format::new()
                .set_italic()
                .set_font_color(Color::RGB(policy.workbook_guess_text))
                .set_background_color(Color::RGB(policy.workbook_grey_light)),
            editable: Format::new().set_unlocked(),
            guess: Format::new().set_font_color(Color::RGB(policy.workbook_guess_text)),
            yes: Format::new().set_background_color(Color::RGB(0xC6_EFCE)),
            no: Format::new()
                .set_background_color(Color::RGB(policy.workbook_grey))
                .set_font_color(Color::RGB(0x7F_7F7F)),
            not_sure: Format::new().set_background_color(Color::RGB(0xFF_F2CC)),
            missing: Format::new().set_background_color(Color::RGB(0xFF_9C9C)),
        }
    }

    /// A header: bold on light grey, the same on every column.
    fn header(&self) -> Format {
        Format::new()
            .set_bold()
            .set_text_wrap()
            .set_background_color(Color::RGB(self.policy.workbook_grey_light))
    }

    fn for_status(&self, status: MappingStatus) -> &Format {
        match status {
            MappingStatus::Confirmed => &self.yes,
            MappingStatus::Ignore => &self.no,
            MappingStatus::Suggested => &self.not_sure,
        }
    }
}

/// The colour a status's rows get, as the instructions name it.
fn status_colour_name(status: MappingStatus) -> &'static str {
    match status {
        MappingStatus::Confirmed => "green",
        MappingStatus::Ignore => "grey",
        MappingStatus::Suggested => "yellow",
    }
}

/// A list on the Allowed-words sheet that a drop-down or a person reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ListKind {
    Classes,
    Properties,
    Roles,
    UseIt,
    Equipment,
    Units,
}

/// Where each list sits on the Allowed-words sheet: one block of columns per list, side by side
/// with one empty column between. The drop-down ranges and the sheet itself both come from this,
/// so they cannot disagree.
struct AllowedLayout {
    blocks: Vec<Block>,
}

struct Block {
    kind: ListKind,
    /// The block's first column, from 0.
    first: u16,
    /// How many values it lists.
    values: usize,
}

impl AllowedLayout {
    fn new(allowed: &AllowedValues, equipment: usize, roles: &[Role]) -> Self {
        let sources = [
            (ListKind::Properties, 3, allowed.signal_properties.len()),
            (ListKind::Roles, 2, roles.len()),
            (ListKind::UseIt, 2, ANSWERS.len()),
            (ListKind::Classes, 3, allowed.equipment_classes.len()),
            (ListKind::Equipment, 2, equipment),
            (ListKind::Units, 3, allowed.units.len()),
        ];
        let mut first = 0;
        let mut blocks = Vec::new();
        for (kind, columns, values) in sources {
            blocks.push(Block {
                kind,
                first,
                values,
            });
            first += columns + 1;
        }
        Self { blocks }
    }

    /// The cells of the list a column draws from, as a range of the sheet, for a drop-down; its
    /// header row is not in it. A list with no values still has one cell.
    fn range(&self, source: AllowedSource) -> Option<String> {
        let kind = match source {
            AllowedSource::OntologyClasses => ListKind::Classes,
            AllowedSource::OntologyProperties => ListKind::Properties,
            AllowedSource::MappingStatus => ListKind::UseIt,
            AllowedSource::Roles => ListKind::Roles,
            AllowedSource::None => return None,
        };
        let block = self.blocks.iter().find(|b| b.kind == kind)?;
        let letter = column_letter(block.first);
        Some(format!("${letter}$2:${letter}${}", block.values.max(1) + 1))
    }
}

impl Block {
    /// The header of each column of the block, and its width.
    fn heads(&self) -> Vec<(String, f64)> {
        match self.kind {
            ListKind::Classes => vec![
                ("Equipment class".to_owned(), 18.0),
                ("Meaning".to_owned(), 70.0),
                ("Part of".to_owned(), 14.0),
            ],
            ListKind::Properties => vec![
                ("Measures".to_owned(), 18.0),
                ("Meaning".to_owned(), 70.0),
                ("Part of".to_owned(), 14.0),
            ],
            ListKind::Roles => {
                vec![("Batch tag".to_owned(), 16.0), ("Meaning".to_owned(), 30.0)]
            }
            ListKind::UseIt => vec![("Use it?".to_owned(), 12.0), ("Meaning".to_owned(), 56.0)],
            ListKind::Equipment => vec![
                ("Your equipment".to_owned(), 18.0),
                ("Guessed class".to_owned(), 18.0),
            ],
            ListKind::Units => vec![
                (UNITS_WRITTEN_AS.to_owned(), 16.0),
                (UNITS_STORED_AS.to_owned(), 16.0),
                ("Measures".to_owned(), 16.0),
            ],
        }
    }
}

/// Writes the workbook for the current schema, with no naming rules: see [`write_workbook`].
pub fn write_xlsx(
    schema: &MappingSchema,
    rows: &[RawMappingRow],
    allowed: &AllowedValues,
) -> Result<Vec<u8>, MappingXlsxError> {
    write_xlsx_with(schema, rows, allowed)
}

/// Writes the workbook with no naming rules: see [`write_workbook`].
pub fn write_xlsx_with(
    schema: &MappingSchema,
    rows: &[RawMappingRow],
    allowed: &AllowedValues,
) -> Result<Vec<u8>, MappingXlsxError> {
    let data = WorkbookData {
        rows: rows.to_vec(),
        ..WorkbookData::default()
    };
    write_workbook(schema, &data, allowed)
}

/// Writes the workbook.
///
/// `RawMappingRow::row` is ignored. The sheets are, in order: How to, Tags, Naming rules, Allowed
/// words and the hidden Technical sheet.
pub fn write_workbook(
    schema: &MappingSchema,
    data: &WorkbookData,
    allowed: &AllowedValues,
) -> Result<Vec<u8>, MappingXlsxError> {
    write_workbook_with_policy(schema, data, allowed, Default::default())
}
/// Write with captured presentation settings; readers retain the existing workbook format.
pub fn write_workbook_with_policy(
    schema: &MappingSchema,
    data: &WorkbookData,
    allowed: &AllowedValues,
    policy: kyubi_core::configuration::PresentationPolicy,
) -> Result<Vec<u8>, MappingXlsxError> {
    write_workbook_with_properties(schema, data, allowed, policy, None)
}
/// Write with explicit document properties; absent properties retain the system creation clock.
/// This does not alter any sheet or mapping representation.
pub fn write_workbook_with_properties(
    schema: &MappingSchema,
    data: &WorkbookData,
    allowed: &AllowedValues,
    policy: kyubi_core::configuration::PresentationPolicy,
    properties: Option<&rust_xlsxwriter::DocProperties>,
) -> Result<Vec<u8>, MappingXlsxError> {
    let equipment = equipment_classes(&data.rows, schema);
    let layout = AllowedLayout::new(allowed, equipment.len(), schema.roles());
    let mut workbook = Workbook::new();
    if let Some(properties) = properties {
        workbook.set_properties(properties);
    }
    let styles = Styles::new(policy);
    write_how_to(workbook.add_worksheet(), schema, &styles)?;
    write_tags(
        workbook.add_worksheet(),
        schema,
        &data.rows,
        &layout,
        &allowed.units,
        &top_line(schema, data),
        &styles,
    )?;
    if !schema.summary().is_empty() {
        write_equipment_summary(
            workbook.add_worksheet(),
            &data.rows,
            schema,
            &layout,
            &styles,
        )?;
    }
    if !schema.text("rules_sheet").is_empty() {
        write_site_rules(workbook.add_worksheet(), schema, &data.rules, &styles)?;
    }
    write_allowed(
        workbook.add_worksheet(),
        &layout,
        allowed,
        &equipment,
        schema.roles(),
        &styles,
    )?;
    write_technical(workbook.add_worksheet(), schema, &data.rows, &allowed.units)?;
    if let Some(metadata) = &data.export {
        metadata.validate()?;
        let sheet = workbook.add_worksheet();
        sheet.set_name("Export context")?;
        sheet.write_string(0, 0, "base_digest")?;
        sheet.write_string(0, 1, &metadata.base_digest)?;
        sheet.write_string(1, 0, "captured_at")?;
        sheet.write_string(1, 1, &metadata.captured_at)?;
        sheet.set_hidden(true);
    }
    if let Some(context) = &data.workspace {
        workspace::write(&mut workbook, context, &data.rows)?;
    }
    pin_zip_platform(workbook.save_to_buffer()?)
        .map_err(|error| MappingXlsxError::Write(rust_xlsxwriter::XlsxError::ZipError(error)))
}

// ZIP APPNOTE: the upper byte of "version made by" is the originating OS.
// Pin DOS (the existing Windows output) without rewriting or recompressing any
// entry. The ZIP reader supplies the central-directory offsets.
const ZIP_MADE_BY_SYSTEM_OFFSET: usize = 5;
const ZIP_SYSTEM_DOS: u8 = 0;
fn pin_zip_platform(mut bytes: Vec<u8>) -> Result<Vec<u8>, zip::result::ZipError> {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(&bytes))?;
    let offsets = (0..archive.len())
        .map(|index| {
            archive
                .by_index_raw(index)
                .map(|entry| entry.central_header_start())
        })
        .collect::<Result<Vec<_>, _>>()?;
    drop(archive);
    for offset in offsets {
        let offset = usize::try_from(offset)
            .ok()
            .and_then(|value| value.checked_add(ZIP_MADE_BY_SYSTEM_OFFSET))
            .ok_or(zip::result::ZipError::InvalidArchive(
                "Invalid central directory offset".into(),
            ))?;
        *bytes
            .get_mut(offset)
            .ok_or(zip::result::ZipError::InvalidArchive(
                "Missing ZIP platform byte".into(),
            ))? = ZIP_SYSTEM_DOS;
    }
    Ok(bytes)
}

/// The top line of the Tags sheet: origin, device, when exported, schema version.
fn top_line(schema: &MappingSchema, data: &WorkbookData) -> String {
    let first_of = |pick: &dyn Fn(&RawMappingRow) -> String| {
        let mut seen = Vec::new();
        for value in data.rows.iter().map(pick).filter(|value| !value.is_empty()) {
            if !seen.contains(&value) {
                seen.push(value);
            }
        }
        seen.join(", ")
    };
    let device = if data.info.device.is_empty() {
        first_of(&|r| r.device.clone())
    } else {
        data.info.device.clone()
    };
    let mut parts = Vec::new();
    if let Some(field) = schema.entity_fields().first() {
        let value = data
            .info
            .cells
            .get(field)
            .filter(|value| !value.is_empty())
            .cloned()
            .unwrap_or_else(|| first_of(&|r| schema.cell(r, field).to_owned()));
        parts.push(format!(
            "{}: {}",
            schema.label(field),
            if value.is_empty() { "not set" } else { &value }
        ));
    }
    parts.push(format!(
        "Device: {}",
        if device.is_empty() {
            "not set"
        } else {
            &device
        }
    ));
    if !data.info.exported_at.is_empty() {
        parts.push(format!("Exported: {}", data.info.exported_at));
    }
    parts.push(format!("{VERSION_LABEL}{}", schema.version));
    parts.join(" \u{b7} ")
}

/// What a person is told about the values a column takes, from the list behind it.
fn list_note(source: AllowedSource) -> String {
    match source {
        AllowedSource::None => String::new(),
        AllowedSource::OntologyClasses | AllowedSource::OntologyProperties => {
            " Pick from the list (see the Allowed words sheet).".to_owned()
        }
        AllowedSource::MappingStatus => String::new(),
        AllowedSource::Roles => " Pick from the list (see the Allowed words sheet).".to_owned(),
    }
}

/// The help a person sees on hovering a header.
fn help_of(column: &Column) -> String {
    if column.allowed == AllowedSource::MappingStatus {
        return format!(
            "Your decision for this tag: Yes, No or Not sure. Only Yes rows are used.{}",
            list_note(column.allowed)
        );
    }
    let mut help = column.description.clone();
    if let Some(first) = help.get(..1) {
        help = format!("{}{}", first.to_uppercase(), &help[1..]);
    }
    format!("{help}{} {}", list_note(column.allowed), example_of(column))
        .trim_end()
        .to_owned()
}

/// An example for a column's help. Signal and Measures are shown together, because they are the
/// pair people mix up: the signal is the tag's name on the machine, the measure is the quantity.
fn example_of(column: &Column) -> String {
    match column.name.as_str() {
        col::SIGNAL | col::SIGNAL_PROPERTY => {
            "Example: Signal: Discharge pressure (this machine's own name for it) \u{b7} Measures: pressure (a word from the shared list, the same for every machine).".to_owned()
        }
        _ if column.example.is_empty() => String::new(),
        _ => format!("Example: {}.", column.example),
    }
}

/// The How-to sheet, from the schema's column help and the enums' value descriptions.
fn write_how_to(
    sheet: &mut Worksheet,
    schema: &MappingSchema,
    styles: &Styles,
) -> Result<(), MappingXlsxError> {
    sheet.set_name(HOW_TO)?;
    sheet.set_column_width(0, 110)?;
    let mut lines: Vec<(String, bool)> = vec![
        ("Kyubi tag mapping".to_owned(), true),
        (format!("{VERSION_LABEL}{}", schema.version), false),
        (String::new(), false),
        ("What to do".to_owned(), true),
        (
            "1. Open the Tags sheet. Each row is one tag from the PLC. The first column was filled in by the export; do not change it.".to_owned(),
            false,
        ),
        (
            "2. In the second column, Use it?, say Yes, No or Not sure. A tag is only used when you say Yes. What you see in a cell is what is imported: clear a cell and it is imported empty.".to_owned(),
            false,
        ),
        (
            "3. Check the other cells. Cells in lighter text were only guessed from the tag's name; type over them or leave them if they are right. A cell you change turns back to normal text. Empty cells are ones the export could not guess.".to_owned(),
            false,
        ),
        (
            "4. A red cell means you said Yes but that cell is still empty. Red and the \"First check\" count at the top are preliminary only: no red does not mean the file will import. The full checks (duplicate paths, contradictory machines, inverted ranges, invalid combinations) run when you import and report each problem with its sheet, row, PLC tag and column.".to_owned(),
            false,
        ),
        (
            "5. Save as .xlsx and import the file. Nothing is changed until every Yes row passes the checks; the import prints a full validation report, every problem with its row and PLC tag.".to_owned(),
            false,
        ),
        (String::new(), false),
    ];
    lines.push(("The columns of the Tags sheet".to_owned(), true));
    lines.push((format!("{PLC_TAG}: {PLC_TAG_HELP}"), false));
    for column in tag_columns(schema) {
        lines.push((format!("{}: {}", column.header, help_of(column)), false));
    }
    lines.push((String::new(), false));
    lines.push(("Use it? and its colours".to_owned(), true));
    for status in ANSWERS {
        lines.push((
            format!(
                "{} ({}): {}.",
                status.plain(),
                status_colour_name(status),
                status.plain_description()
            ),
            false,
        ));
    }
    lines.push((String::new(), false));
    lines.push(("Approving many tags at once".to_owned(), true));
    lines.push((schema.text("confidence_help").to_owned(), false));
    lines.push((
        "Tip, filter and fill down: click the arrow in the Confidence header and keep only High. Type Yes in the first visible Use it? cell, select that cell and the visible cells below it, and press Ctrl+D (Cmd+D on a Mac) to fill down. With the filter on, only the rows you can see are filled. Clear the filter when you are done.".to_owned(),
        false,
    ));
    lines.push((
        "Or answer for a whole machine on the Equipment summary sheet: Yes or No there applies to every signal of that machine that is still Not sure, and the signals are recorded as \"approved via equipment summary\". A signal you answered on the Tags sheet keeps its own answer, and a signal suggested as No stays Not sure.".to_owned(),
        false,
    ));
    lines.push((String::new(), false));
    lines.push((schema.text("rules_sheet").to_owned(), true));
    lines.push((schema.text("rules_help").to_owned(), false));
    lines.push((String::new(), false));
    lines.push((
        "The Allowed words sheet lists every word the drop-downs offer, with its meaning, and the equipment class guessed for each piece of equipment. Columns you add after Note are kept. Exporting again keeps your answers; only tags not yet in the file are added, and a tag the PLC no longer has stays and is marked in Note.".to_owned(),
        false,
    ));
    for (row, (text, heading)) in (0u32..).zip(lines) {
        let format = if heading { &styles.title } else { &styles.wrap };
        sheet.write_string_with_format(row, 0, text, format)?;
    }
    Ok(())
}

fn column_letter(col: u16) -> String {
    let mut n = u32::from(col) + 1;
    let mut letters = Vec::new();
    while n > 0 {
        let rest = u8::try_from((n - 1) % 26).unwrap_or(0);
        letters.push(char::from(b'A' + rest));
        n = (n - 1) / 26;
    }
    letters.iter().rev().collect()
}

/// A drop-down on one column from a range of the Allowed-words sheet, over `first_row..=last_row`.
/// A closed list stops a value that is not in it; an open one only warns.
fn dropdown(
    sheet: &mut Worksheet,
    col: u16,
    rows: (u32, u32),
    range: &str,
    closed: bool,
    what: &str,
) -> Result<(), MappingXlsxError> {
    let style = if closed {
        DataValidationErrorStyle::Stop
    } else {
        DataValidationErrorStyle::Warning
    };
    let validation = DataValidation::new()
        .allow_list_formula(Formula::new(format!("='{ALLOWED}'!{range}")))
        .ignore_blank(true)
        .set_error_style(style)
        .set_error_title("Not in the list")?
        .set_error_message(format!(
            "Pick a word for {what} from the list (see the Allowed words sheet)."
        ))?;
    sheet.add_data_validation(rows.0, col, rows.1, col, &validation)?;
    Ok(())
}

/// The headers of the cells of `rows` that no column of the schema holds, each once, in the order
/// they first appear. A header is as the row has it.
fn extra_headers<'a>(rows: &'a [RawMappingRow], schema: &MappingSchema) -> Vec<&'a str> {
    let mut headers: Vec<&str> = Vec::new();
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
                headers.push(header);
            }
        }
    }
    headers
}

/// Writes a cell as a number if it is one, as text otherwise, and nothing if it is empty.
fn write_number_or_text(
    sheet: &mut Worksheet,
    row: u32,
    col: u16,
    value: &str,
    format: &Format,
) -> Result<(), MappingXlsxError> {
    if value.is_empty() {
        return Ok(());
    }
    match value.parse::<f64>() {
        Ok(number) if number.is_finite() => {
            sheet.write_number_with_format(row, col, number, format)?
        }
        _ => sheet.write_string_with_format(row, col, value, format)?,
    };
    Ok(())
}

/// What a Tags cell shows for `column` of `row`, in the words a person uses: the status as its plain
/// word, the signal as readable words, the engineering unit as people write it, a batch role by its
/// display name (`none` as nothing). A value that is not one of these forms is shown as it is.
fn shown(
    schema: &MappingSchema,
    column: &Column,
    row: &RawMappingRow,
    units: &[Unit],
    roles: &[Role],
    naming: &kyubi_context::naming_pack::Naming,
) -> String {
    let value = schema.cell(row, &column.name);
    match column.allowed {
        AllowedSource::MappingStatus => MappingStatus::parse(value)
            .unwrap_or(MappingStatus::Suggested)
            .plain()
            .to_owned(),
        AllowedSource::Roles => roles.iter().find(|r| r.id == value).map_or_else(
            || value.to_owned(),
            |r| {
                if r.empty {
                    String::new()
                } else {
                    r.label.clone()
                }
            },
        ),
        _ if column.name == naming.data().targets.member
            && naming
                .normalize_field(&column.name, value, usize::MAX)
                .as_deref()
                == Some(value) =>
        {
            readable_name(value)
        }
        _ if column.name == col::UOM => unit_display(units, value).to_owned(),
        _ => value.to_owned(),
    }
}

/// What a Tags cell holds for the stored row: the reverse of [`shown`]. A signal typed as words
/// becomes its segment, a unit written as people write it becomes its code, a batch role's display
/// name becomes its code. Text that is none of these is kept as typed, so the import can report it.
fn stored(
    column: &Column,
    value: String,
    units: &[Unit],
    roles: &[Role],
    naming: &kyubi_context::naming_pack::Naming,
) -> String {
    match column.allowed {
        AllowedSource::Roles if !value.is_empty() => roles
            .iter()
            .find(|r| r.label.eq_ignore_ascii_case(&value) || r.id == value)
            .map_or(value, |r| r.id.clone()),
        _ if column.name == naming.data().targets.member => naming
            .normalize_field(&column.name, &value, usize::MAX)
            .unwrap_or(value),
        _ if column.name == col::UOM => unit_code(units, &value).to_owned(),
        _ => value,
    }
}

/// The "Use it?" counts for the progress line: `(yes, no, not sure)`.
fn status_counts(rows: &[RawMappingRow]) -> (usize, usize, usize) {
    let count = |wanted| {
        rows.iter()
            .filter(|r| {
                MappingStatus::parse(&r.status).unwrap_or(MappingStatus::Suggested) == wanted
            })
            .count()
    };
    (
        count(MappingStatus::Confirmed),
        count(MappingStatus::Ignore),
        count(MappingStatus::Suggested),
    )
}

fn write_tags(
    sheet: &mut Worksheet,
    schema: &MappingSchema,
    rows: &[RawMappingRow],
    layout: &AllowedLayout,
    units: &[Unit],
    top: &str,
    styles: &Styles,
) -> Result<(), MappingXlsxError> {
    sheet.set_name(TAGS)?;
    let columns = tag_columns(schema);
    let extras = extra_headers(rows, schema);
    let tags = plc_tags(rows);
    let count = u32::try_from(rows.len()).unwrap_or(u32::MAX);
    let last_row = FIRST_TAG_ROW + count.saturating_sub(1);
    let note_col = u16::try_from(columns.len() + 1).unwrap_or(u16::MAX);
    let last_col = note_col + u16::try_from(extras.len()).unwrap_or(0);

    // Widths.
    sheet.set_column_width(0, 36)?;
    for (at, column) in (1u16..).zip(&columns) {
        sheet.set_column_width(at, f64::from(column.width).max(14.0))?;
    }
    sheet.set_column_width(note_col, 38)?;
    for at in 1..=extras.len() {
        sheet.set_column_width(
            note_col + u16::try_from(at).unwrap_or(0),
            styles.policy.workbook_extra_width.get() as f64,
        )?;
    }

    // The status column, if the schema has one on this sheet.
    let status_at = columns
        .iter()
        .position(|c| c.allowed == AllowedSource::MappingStatus)
        .map(|i| u16::try_from(i + 1).unwrap_or(u16::MAX));

    // The columns a Yes row must fill in: an empty one is a red cell.
    let needed: Vec<(u16, &Column)> = (1u16..)
        .zip(&columns)
        .filter(|(_, c)| c.group != Group::Decide && c.required.applies(schema.active()))
        .map(|(at, c)| (at, *c))
        .collect();

    // Progress line: reviewed, Yes, No in the first cell; what needs fixing, in red, beside it.
    let progress_format = Format::new().set_bold();
    let (yes, no, _) = status_counts(rows);
    let needs_fixing = rows
        .iter()
        .filter(|r| {
            MappingStatus::parse(&r.status) == Some(MappingStatus::Confirmed)
                && needed
                    .iter()
                    .any(|(_, c)| schema.cell(r, &c.name).is_empty())
        })
        .count();
    match (status_at, rows.is_empty()) {
        (Some(at), false) => {
            let letter = column_letter(at);
            let first = FIRST_TAG_ROW + 1;
            let last = last_row + 1;
            let range = format!("${letter}${first}:${letter}${last}");
            let formula = format!(
                "=\"Reviewed \"&(COUNTIF({range},\"Yes\")+COUNTIF({range},\"No\"))&\" of \"&COUNTA($A${first}:$A${last})&\" \u{b7} Yes \"&COUNTIF({range},\"Yes\")&\" \u{b7} No \"&COUNTIF({range},\"No\")"
            );
            let result = format!(
                "Reviewed {} of {} \u{b7} Yes {yes} \u{b7} No {no}",
                yes + no,
                rows.len()
            );
            sheet.write_formula_with_format(
                PROGRESS_ROW,
                0,
                Formula::new(formula).set_result(result),
                &progress_format,
            )?;
            let broken = needed
                .iter()
                .map(|(at, _)| {
                    let l = column_letter(*at);
                    format!("(LEN(TRIM(${l}${first}:${l}${last}))=0)")
                })
                .collect::<Vec<_>>()
                .join("+");
            let count = if broken.is_empty() {
                "0".to_owned()
            } else {
                format!("SUMPRODUCT((${letter}${first}:${letter}${last}=\"Yes\")*(({broken})>0))")
            };
            sheet.write_formula_with_format(
                PROGRESS_ROW,
                NEEDS_FIXING_COL,
                Formula::new(format!("=\"First check, needs fixing: \"&{count}"))
                    .set_result(format!("First check, needs fixing: {needs_fixing}")),
                &progress_format,
            )?;
            let red = ConditionalFormatFormula::new()
                .set_rule(Formula::new(format!("={count}>0")))
                .set_format(styles.red_text.clone());
            sheet.add_conditional_format(
                PROGRESS_ROW,
                NEEDS_FIXING_COL,
                PROGRESS_ROW,
                NEEDS_FIXING_COL,
                &red,
            )?;
        }
        _ => {
            sheet.write_string_with_format(
                PROGRESS_ROW,
                0,
                format!("Reviewed 0 of {} \u{b7} Yes 0 \u{b7} No 0", rows.len()),
                &progress_format,
            )?;
            sheet.write_string_with_format(
                PROGRESS_ROW,
                NEEDS_FIXING_COL,
                "First check, needs fixing: 0",
                &progress_format,
            )?;
        }
    }

    // The top line: where the workbook is from and when.
    sheet.write_string_with_format(TOP_ROW, 0, top, &styles.locked)?;

    // Headers, with hover help, and the grey example row.
    sheet.write_string_with_format(HEADER_ROW, 0, PLC_TAG, &styles.header())?;
    sheet.insert_note(HEADER_ROW, 0, &Note::new(PLC_TAG_HELP))?;
    let schema_example = schema
        .column(col::ADDRESS, None)
        .map_or("TK201.Level", |c| c.example.as_str());
    sheet.write_string_with_format(
        EXAMPLE_ROW,
        0,
        format!("Example: {schema_example}"),
        &styles.example,
    )?;
    for (at, column) in (1u16..).zip(&columns) {
        sheet.write_string_with_format(HEADER_ROW, at, &column.header, &styles.header())?;
        sheet.insert_note(HEADER_ROW, at, &Note::new(help_of(column)))?;
        let example = if column.allowed == AllowedSource::MappingStatus {
            MappingStatus::parse(&column.example)
                .map_or(column.example.as_str(), |status| status.plain())
        } else {
            column.example.as_str()
        };
        sheet.write_string_with_format(EXAMPLE_ROW, at, example, &styles.example)?;
    }
    sheet.write_string_with_format(HEADER_ROW, note_col, NOTE, &styles.header())?;
    sheet.insert_note(
        HEADER_ROW,
        note_col,
        &Note::new(
            "Why a row needs a look: the PLC no longer has the tag, or why it was left out.",
        ),
    )?;
    for (n, name) in (1u16..).zip(&extras) {
        sheet.write_string_with_format(HEADER_ROW, note_col + n, *name, &styles.header())?;
    }

    // The tags.
    for (at, (row, tag)) in (FIRST_TAG_ROW..).zip(rows.iter().zip(&tags)) {
        sheet.write_string_with_format(at, 0, tag, &styles.tag)?;
        for (col_at, column) in (1u16..).zip(&columns) {
            let value = shown(schema, column, row, units, schema.roles(), schema.namer());
            if column.name == col::CONFIDENCE {
                // For filtering only: locked, with the reason as hover text.
                if !value.is_empty() {
                    sheet.write_string_with_format(at, col_at, &value, &styles.locked)?;
                    if !row.confidence_reason.is_empty() {
                        sheet.insert_note(at, col_at, &Note::new(&row.confidence_reason))?;
                    }
                }
                continue;
            }
            // A guess is shown lighter by a rule on the sheet, so it stops when the cell changes.
            let format = &styles.editable;
            match column.kind {
                ColumnType::Number => write_number_or_text(sheet, at, col_at, &value, format)?,
                ColumnType::Text | ColumnType::Enum => {
                    if value.is_empty() {
                        sheet.write_blank(at, col_at, format)?;
                    } else {
                        sheet.write_string_with_format(at, col_at, &value, format)?;
                    }
                }
            }
        }
        let note = if row.not_found == "yes" {
            "No longer found in the PLC. Kept so your answers are not lost."
        } else {
            row.reason.as_str()
        };
        if !note.is_empty() {
            sheet.write_string_with_format(at, note_col, note, &styles.locked)?;
        }
        for (n, header) in (1u16..).zip(&extras) {
            let value = schema.cell(row, header);
            if value.is_empty() {
                sheet.write_blank(at, note_col + n, &styles.editable)?;
            } else {
                sheet.write_string_with_format(at, note_col + n, value, &styles.editable)?;
            }
        }
    }

    sheet.set_freeze_panes(FIRST_TAG_ROW, 2)?;
    sheet.autofilter(HEADER_ROW, 0, last_row.max(HEADER_ROW), last_col)?;
    if rows.is_empty() {
        sheet.protect_with_options(&tags_protection());
        return Ok(());
    }
    let span = (FIRST_TAG_ROW, last_row);

    // Drop-downs from the Allowed-words sheet.
    for (at, column) in (1u16..).zip(&columns) {
        if let Some(range) = layout.range(column.allowed) {
            dropdown(
                sheet,
                at,
                span,
                &range,
                column.allowed.is_closed(),
                &column.header,
            )?;
        }
    }

    // A red cell where "Use it?" is Yes and a required cell is empty, then the row colours.
    if let Some(status_at) = status_at {
        let status_letter = column_letter(status_at);
        let first = FIRST_TAG_ROW + 1;
        for (at, column) in &needed {
            let at = *at;
            let _ = column;
            let letter = column_letter(at);
            let rule = ConditionalFormatFormula::new()
                .set_rule(Formula::new(format!(
                    "=AND(${status_letter}{first}=\"Yes\",LEN(TRIM({letter}{first}))=0)"
                )))
                .set_format(styles.missing.clone())
                .set_stop_if_true(true);
            sheet.add_conditional_format(FIRST_TAG_ROW, at, last_row, at, &rule)?;
        }
        // The strong colours belong to the answer alone.
        for status in ANSWERS {
            let rule = ConditionalFormatFormula::new()
                .set_rule(Formula::new(format!(
                    "=${status_letter}{first}=\"{}\"",
                    status.plain()
                )))
                .set_format(styles.for_status(status).clone());
            sheet.add_conditional_format(FIRST_TAG_ROW, status_at, last_row, status_at, &rule)?;
        }
    }

    // A guess is lighter while the cell still holds what the export suggested; typing anything
    // else, even a different guess, takes the style away. The suggestions, as shown, are on the
    // Technical sheet, found by PLC tag so that filtering the rows cannot misalign them.
    let guesses = column_letter(guesses_shown_col(schema));
    let last_tech = rows.len() + 1;
    let first = FIRST_TAG_ROW + 1;
    for (at, column) in (1u16..).zip(&columns) {
        if column.allowed == AllowedSource::MappingStatus || column.name == col::CONFIDENCE {
            continue;
        }
        let letter = column_letter(at);
        let rule = ConditionalFormatFormula::new()
            .set_rule(Formula::new(format!(
                "=ISNUMBER(FIND(\";{name}=\"&{letter}{first}&\";\",\";\"&INDEX({TECHNICAL_REF}!${guesses}$2:${guesses}${last_tech},MATCH($A{first},{TECHNICAL_REF}!$A$2:$A${last_tech},0))&\";\"))",
                name = column.name
            )))
            .set_format(styles.guess.clone());
        sheet.add_conditional_format(FIRST_TAG_ROW, at, last_row, at, &rule)?;
    }

    sheet.protect_with_options(&tags_protection());
    Ok(())
}

/// The Tags sheet is protected without a password: the PLC tag column and the headers are locked,
/// the cells to fill in are not. Filtering and column widths stay open.
fn tags_protection() -> ProtectionOptions {
    ProtectionOptions {
        format_columns: true,
        format_rows: true,
        use_autofilter: true,
        ..ProtectionOptions::default()
    }
}

/// One machine of the Equipment summary: the signals the Tags sheet lists for it.
struct Machine {
    device: String,
    cells: std::collections::BTreeMap<String, String>,
    signals: usize,
    /// How many signals are High, Medium and Low.
    confidence: [usize; 3],
    /// The columns its rows disagree on, by the words of the sheet; empty when consistent.
    conflicts: Vec<String>,
}

/// The distinct non-empty values of one column over a machine's rows, in order, joined: `Salts / Mixing`
/// when the rows disagree, so the machine is not split in two.
fn joined(
    rows: &[&RawMappingRow],
    cell: impl Fn(&RawMappingRow) -> &str,
    schema: &MappingSchema,
) -> String {
    let mut seen: Vec<&str> = Vec::new();
    for value in rows.iter().map(|r| cell(r)).filter(|v| !v.is_empty()) {
        if !seen
            .iter()
            .any(|s| normalise_part(s, schema.namer()) == normalise_part(value, schema.namer()))
        {
            seen.push(value);
        }
    }
    seen.join(" / ")
}

/// One machine per device and declared grouping fields (normalised) of the rows, in the order they first
/// appear. A row with no equipment is on no machine. Rows that disagree on ancestor fields or
/// machine type stay one machine, marked.
fn machines(rows: &[RawMappingRow], schema: &MappingSchema) -> Vec<Machine> {
    type Group<'a> = ((String, Vec<String>), Vec<&'a RawMappingRow>);
    let mut groups: Vec<Group<'_>> = Vec::new();
    for row in rows {
        let equipment = schema.owner_field().map_or(String::new(), |field| {
            schema.normalized(field, schema.cell(row, field))
        });
        if equipment.is_empty() {
            continue;
        }
        let key = (
            row.device.clone(),
            schema
                .summary_keys()
                .iter()
                .map(|name| schema.normalized(name, schema.cell(row, name)))
                .collect(),
        );
        match groups.iter_mut().find(|(k, _)| *k == key) {
            Some((_, members)) => members.push(row),
            None => groups.push((key, vec![row])),
        }
    }
    groups
        .into_iter()
        .map(|((device, _), members)| {
            let mut confidence = [0; 3];
            for row in &members {
                if let Some(level) = CONFIDENCE_WORDS
                    .iter()
                    .position(|w| w.eq_ignore_ascii_case(&row.confidence))
                {
                    confidence[level] += 1;
                }
            }
            let counted: Vec<&RawMappingRow> = members
                .iter()
                .copied()
                .filter(|r| MappingStatus::parse(&r.status) != Some(MappingStatus::Ignore))
                .collect();
            // The rows still in play give the values; a machine of only No rows shows theirs.
            let shown = if counted.is_empty() {
                &members
            } else {
                &counted
            };
            Machine {
                device,
                cells: schema
                    .summary()
                    .iter()
                    .filter_map(|column| column.field.as_ref())
                    .map(|name| {
                        (
                            name.clone(),
                            joined(shown, |r| schema.cell(r, name), schema),
                        )
                    })
                    .collect(),
                signals: members.len(),
                confidence,
                conflicts: disagreeing_columns(&counted, schema),
            }
        })
        .collect()
}

fn summary_label<'a>(schema: &'a MappingSchema, kind: &str) -> &'a str {
    schema
        .summary()
        .iter()
        .find(|column| column.kind == kind)
        .map_or("", |column| column.header.as_str())
}
fn summary_cell_label<'a>(schema: &'a MappingSchema, field: &'a str) -> &'a str {
    schema
        .summary()
        .iter()
        .find(|column| column.field.as_deref() == Some(field))
        .map_or_else(|| schema.label(field), |column| column.header.as_str())
}

fn summary_at(schema: &MappingSchema, kind: &str) -> u16 {
    schema
        .summary()
        .iter()
        .position(|column| column.kind == kind)
        .and_then(|at| u16::try_from(at).ok())
        .unwrap_or_default()
}

/// The Equipment summary sheet: one row per machine. A Yes or No in its "Use it?" answers for every
/// signal of the machine that is still Not sure; a signal answered on the Tags sheet keeps its
/// own answer.
fn write_equipment_summary(
    sheet: &mut Worksheet,
    rows: &[RawMappingRow],
    schema: &MappingSchema,
    layout: &AllowedLayout,
    styles: &Styles,
) -> Result<(), MappingXlsxError> {
    sheet.set_name(EQUIPMENT_SUMMARY)?;
    sheet.write_string_with_format(
        0,
        0,
        "Answer for a whole machine at once: Yes or No here applies to every signal of the machine that is still Not sure. A signal you answered on the Tags sheet keeps its own answer. Signals suggested as No stay Not sure.",
        &Format::new().set_bold(),
    )?;
    for (at, column) in (0u16..).zip(schema.summary()) {
        sheet.set_column_width(at, column.width)?;
        sheet.write_string_with_format(SUMMARY_HEADER_ROW, at, &column.header, &styles.header())?;
    }
    let answer_col = summary_at(schema, "answer");
    let last_col = u16::try_from(schema.summary().len().saturating_sub(1)).unwrap_or(u16::MAX);
    sheet.insert_note(
        SUMMARY_HEADER_ROW,
        answer_col,
        &Note::new(
            "Yes or No for every signal of this machine that is still Not sure, recorded as \"approved via equipment summary\".",
        ),
    )?;
    let machines = machines(rows, schema);
    for (at, machine) in (SUMMARY_HEADER_ROW + 1..).zip(&machines) {
        let [high, medium, low] = machine.confidence;
        let confidence = [("High", high), ("Medium", medium), ("Low", low)]
            .iter()
            .filter(|(_, n)| *n > 0)
            .map(|(word, n)| format!("{word} {n}"))
            .collect::<Vec<_>>()
            .join(" \u{b7} ");
        let check = if machine.conflicts.is_empty() {
            String::new()
        } else {
            format!(
                "\u{26a0} Rows disagree on: {}",
                machine.conflicts.join(", ")
            )
        };
        for (col, descriptor) in (0u16..).zip(schema.summary()) {
            match descriptor.kind.as_str() {
                "count" => {
                    sheet.write_number_with_format(
                        at,
                        col,
                        f64::from(u32::try_from(machine.signals).unwrap_or(u32::MAX)),
                        &styles.tag,
                    )?;
                }
                "answer" => {
                    sheet.write_string_with_format(
                        at,
                        col,
                        MappingStatus::Suggested.plain(),
                        &styles.editable,
                    )?;
                }
                kind => {
                    let value = match kind {
                        "cell" => descriptor
                            .field
                            .as_ref()
                            .and_then(|name| machine.cells.get(name))
                            .map_or("", String::as_str),
                        "confidence" => &confidence,
                        "device" => &machine.device,
                        "check" => &check,
                        _ => "",
                    };
                    if !value.is_empty() {
                        sheet.write_string_with_format(at, col, value, &styles.tag)?;
                    }
                }
            }
        }
    }
    let count = u32::try_from(machines.len()).unwrap_or(u32::MAX);
    sheet.set_freeze_panes(SUMMARY_HEADER_ROW + 1, 1)?;
    if machines.is_empty() {
        return Ok(());
    }
    let last_row = SUMMARY_HEADER_ROW + count;
    sheet.autofilter(SUMMARY_HEADER_ROW, 0, last_row, last_col)?;
    let span = (SUMMARY_HEADER_ROW + 1, last_row);
    if let Some(range) = layout.range(AllowedSource::MappingStatus) {
        dropdown(sheet, answer_col, span, &range, true, SUMMARY_ANSWER)?;
    }
    let letter = column_letter(answer_col);
    let first = SUMMARY_HEADER_ROW + 2;
    for status in ANSWERS {
        let rule = ConditionalFormatFormula::new()
            .set_rule(Formula::new(format!(
                "=${letter}{first}=\"{}\"",
                status.plain()
            )))
            .set_format(styles.for_status(status).clone());
        sheet.add_conditional_format(span.0, answer_col, span.1, answer_col, &rule)?;
    }
    sheet.protect_with_options(&tags_protection());
    Ok(())
}

/// What the Equipment summary's answers did to the rows: for the import report.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct EquipmentAnswers {
    /// Signals set to Yes by a Yes on their machine.
    pub approved: usize,
    /// Signals set to No by a No on their machine.
    pub declined: usize,
    /// Signals a Yes did not approve because the export suggested No for them.
    pub held_back: usize,
    /// Signals of an answered machine that already had their own answer, which stays.
    pub answered: usize,
    /// Machines answered Yes or No that have no signal on the Tags sheet.
    pub unmatched: Vec<String>,
}

/// One machine's answer on the Equipment summary.
struct MachineAnswer {
    device: Option<String>,
    cells: Vec<(String, String)>,
    name: String,
    answer: MappingStatus,
}

fn read_equipment_summary(
    range: &Range<Data>,
    schema: &MappingSchema,
) -> Result<Vec<MachineAnswer>, MappingXlsxError> {
    let start_row = range
        .start()
        .map_or(0, |(r, _)| usize::try_from(r).unwrap_or(0));
    let rows: Vec<Vec<String>> = range
        .rows()
        .map(|cells| cells.iter().map(cell_text).collect())
        .collect();
    let Some(header_at) = rows.iter().position(|cells| {
        cells
            .iter()
            .any(|c| c.eq_ignore_ascii_case(summary_label(schema, "answer")))
    }) else {
        return Err(MappingXlsxError::MissingColumn {
            sheet: EQUIPMENT_SUMMARY,
            column: SUMMARY_ANSWER,
        });
    };
    let head = &rows[header_at];
    let at = |name: &str| head.iter().position(|h| h.eq_ignore_ascii_case(name));
    let Some(owner) = schema.owner_field() else {
        return Ok(Vec::new());
    };
    let (Some(owner_at), Some(answer_at)) = (
        at(summary_cell_label(schema, owner)),
        at(summary_label(schema, "answer")),
    ) else {
        return Err(MappingXlsxError::MissingColumn {
            sheet: EQUIPMENT_SUMMARY,
            column: "owning entity",
        });
    };
    let device_at = at(summary_label(schema, "device"));
    let mut answers = Vec::new();
    let mut problems = Vec::new();
    for (index, cells) in rows.iter().enumerate().skip(header_at + 1) {
        let text = |at: usize| cells.get(at).cloned().unwrap_or_default();
        let equipment = text(owner_at);
        let answer = text(answer_at);
        if equipment.is_empty() || answer.is_empty() {
            continue;
        }
        match MappingStatus::parse_plain(&answer) {
            Some(MappingStatus::Suggested) => {},
            Some(status) => answers.push(MachineAnswer {
                device: device_at.map(text),
                cells: (if device_at.is_some() { schema.summary_keys() } else { schema.entity_fields() })
                    .iter().filter_map(|name| at(summary_cell_label(schema, name)).map(|index| (name.clone(), schema.normalized(name, &text(index))))).collect(),
                name: equipment, answer: status,
            }),
            None => problems.push(format!("Equipment summary, row {}: {answer:?} is not an answer for {equipment}; say Yes, No or Not sure.", start_row + index + 1)),
        }
    }
    if problems.is_empty() {
        Ok(answers)
    } else {
        Err(MappingXlsxError::EquipmentSummary(SiteRuleProblems(
            problems,
        )))
    }
}

/// Applies the machines' answers to the signals still Not sure (or blank). A Yes does not approve a
/// signal the export suggested No for; a signal with its own answer keeps it. Approved and declined
/// signals record why in `reason`.
fn apply_equipment_answers(
    rows: &mut [RawMappingRow],
    answers: &[MachineAnswer],
    schema: &MappingSchema,
) -> EquipmentAnswers {
    let mut report = EquipmentAnswers::default();
    for MachineAnswer {
        device,
        cells,
        name,
        answer,
    } in answers
    {
        let mut matched = false;
        for row in rows.iter_mut() {
            if device.as_ref().is_some_and(|id| row.device != *id)
                || cells
                    .iter()
                    .any(|(name, value)| schema.normalized(name, schema.cell(row, name)) != *value)
            {
                continue;
            }
            matched = true;
            let open = matches!(
                MappingStatus::parse(&row.status),
                None | Some(MappingStatus::Suggested)
            );
            if !open {
                report.answered += 1;
            } else if *answer == MappingStatus::Confirmed {
                if row.reason.starts_with(SUGGEST_NO) {
                    report.held_back += 1;
                } else {
                    row.status = MappingStatus::Confirmed.as_str().to_owned();
                    APPROVED_VIA.clone_into(&mut row.reason);
                    report.approved += 1;
                }
            } else {
                row.status = MappingStatus::Ignore.as_str().to_owned();
                DECLINED_VIA.clone_into(&mut row.reason);
                report.declined += 1;
            }
        }
        if !matched {
            report.unmatched.push(name.clone());
        }
    }
    report
}

fn write_site_rules(
    sheet: &mut Worksheet,
    schema: &MappingSchema,
    rules: &[RuleLine],
    styles: &Styles,
) -> Result<(), MappingXlsxError> {
    sheet.set_name(schema.text("rules_sheet"))?;
    let heads = [
        ("A tag that contains", 28.0),
        ("Means", 18.0),
        ("This value", 22.0),
        ("Use it?", 12.0),
        ("Why", 60.0),
    ];
    let help = [
        "The text to look for in a tag, any case. For example TK, or the name of a building.",
        schema.text("rule_meaning_help"),
        "The value it gives: for example tank, level, m3/h, salts or u200. Equipment classes and what is measured are on the Allowed words sheet.",
        "Yes to apply the rule on the next export. Not sure or No to keep it without applying it.",
        "Why the line is here. For people only.",
    ];
    for (at, ((name, width), text)) in (0u16..).zip(heads.iter().zip(help)) {
        sheet.write_string_with_format(0, at, *name, &styles.header())?;
        sheet.set_column_width(at, *width)?;
        sheet.insert_note(0, at, &Note::new(text))?;
    }
    // One worked example under the headers; the reader skips it.
    for (at, text) in (0u16..).zip([
        "Example: FIC",
        "eng. units",
        "m3/h",
        "No",
        "Worked example: any tag that contains FIC is a flow in m3/h. Overwrite or delete this line.",
    ]) {
        sheet.write_string_with_format(1, at, text, &styles.example)?;
    }
    for (row, line) in (2u32..).zip(rules) {
        sheet.write_string(row, 0, &line.rule.contains)?;
        sheet.write_string(row, 1, line.rule.means.kind())?;
        sheet.write_string(row, 2, line.rule.means.value())?;
        sheet.write_string(row, 3, line.status.plain())?;
        if !line.note.is_empty() {
            sheet.write_string(row, 4, &line.note)?;
        }
    }
    let last = u32::try_from(rules.len())
        .unwrap_or(u32::MAX)
        .saturating_add(styles.policy.workbook_spare_rows.get() as u32 + 1);
    let rule_kinds = kyubi_context::mapping_prefill::rule_kinds(schema);
    if !rule_kinds.is_empty() {
        let kinds = DataValidation::new()
            .allow_list_strings(&rule_kinds)?
            .ignore_blank(true)
            .set_error_title("Not something a rule can say")?
            .set_error_message(schema.text("rule_error"))?;
        sheet.add_data_validation(1, 1, last, 1, &kinds)?;
    }
    let answers = DataValidation::new()
        .allow_list_strings(&ANSWERS.map(MappingStatus::plain))?
        .ignore_blank(true)
        .set_error_title("Yes, No or Not sure")?
        .set_error_message("Say Yes, No or Not sure.")?;
    sheet.add_data_validation(1, 3, last, 3, &answers)?;
    for status in ANSWERS {
        let rule = ConditionalFormatFormula::new()
            .set_rule(Formula::new(format!("=$D2=\"{}\"", status.plain())))
            .set_format(styles.for_status(status).clone());
        sheet.add_conditional_format(1, 0, last, 4, &rule)?;
    }
    sheet.set_freeze_panes(1, 0)?;
    Ok(())
}

/// Each piece of equipment once, in order of first appearance, with the class the rows give it.
fn equipment_classes(rows: &[RawMappingRow], schema: &MappingSchema) -> Vec<(String, String)> {
    let Some(owner) = schema.owner_field() else {
        return Vec::new();
    };
    let mut out: Vec<(String, String)> = Vec::new();
    for row in rows {
        let name = schema.cell(row, owner);
        if name.is_empty() {
            continue;
        }
        let class = schema
            .class_field()
            .map_or("", |field| schema.cell(row, field));
        match out.iter_mut().find(|(existing, _)| {
            schema.normalized(owner, existing) == schema.normalized(owner, name)
        }) {
            Some((_, existing)) if existing.is_empty() => *existing = class.to_owned(),
            Some(_) => {}
            None => out.push((name.to_owned(), class.to_owned())),
        }
    }
    out
}

fn write_allowed(
    sheet: &mut Worksheet,
    layout: &AllowedLayout,
    allowed: &AllowedValues,
    equipment: &[(String, String)],
    roles: &[Role],
    styles: &Styles,
) -> Result<(), MappingXlsxError> {
    sheet.set_name(ALLOWED)?;
    sheet.set_freeze_panes(1, 0)?;
    let head = styles.header();
    for block in &layout.blocks {
        for (col, (name, width)) in (block.first..).zip(block.heads()) {
            sheet.write_string_with_format(0, col, name, &head)?;
            sheet.set_column_width(col, width)?;
        }
        let first = block.first;
        match block.kind {
            ListKind::Classes | ListKind::Properties => {
                let terms = if block.kind == ListKind::Classes {
                    &allowed.equipment_classes
                } else {
                    &allowed.signal_properties
                };
                for (row, term) in (1u32..).zip(terms) {
                    sheet.write_string(row, first, &term.name)?;
                    sheet.write_string(row, first + 1, &term.description)?;
                    sheet.write_string(row, first + 2, &term.parent)?;
                }
            }
            ListKind::UseIt => {
                for (row, status) in (1u32..).zip(ANSWERS) {
                    sheet.write_string(row, first, status.plain())?;
                    sheet.write_string(row, first + 1, status.plain_description())?;
                }
            }
            ListKind::Roles => {
                for (row, role) in (1u32..).zip(roles) {
                    sheet.write_string(row, first, &role.label)?;
                    sheet.write_string(row, first + 1, &role.description)?;
                }
            }
            ListKind::Units => {
                for (row, unit) in (1u32..).zip(&allowed.units) {
                    sheet.write_string(row, first, &unit.display)?;
                    sheet.write_string(row, first + 1, &unit.code)?;
                    if let Some(measures) = &unit.measures {
                        sheet.write_string(row, first + 2, measures)?;
                    }
                }
            }
            ListKind::Equipment => {
                for (row, (name, class)) in (1u32..).zip(equipment) {
                    sheet.write_string(row, first, name)?;
                    if !class.is_empty() {
                        sheet.write_string(row, first + 1, class)?;
                    }
                }
            }
        }
    }
    Ok(())
}

/// The hidden sheet: one row per PLC tag, keyed by the same text as the Tags sheet.
fn write_technical(
    sheet: &mut Worksheet,
    schema: &MappingSchema,
    rows: &[RawMappingRow],
    units: &[Unit],
) -> Result<(), MappingXlsxError> {
    sheet.set_name(TECHNICAL)?;
    let columns = technical_columns(schema);
    let names: Vec<&str> = columns.iter().map(|c| c.name.as_str()).collect();
    sheet.write_string(0, 0, PLC_TAG)?;
    for (at, name) in (1u16..).zip(&names) {
        sheet.write_string(0, at, *name)?;
    }
    let shown_at = guesses_shown_col(schema);
    sheet.write_string(0, shown_at, GUESSES_SHOWN)?;
    let visible = tag_columns(schema);
    for (at, (row, tag)) in (1u32..).zip(rows.iter().zip(plc_tags(rows))) {
        sheet.write_string(at, 0, &tag)?;
        for (col_at, name) in (1u16..).zip(&names) {
            let value = schema.cell(row, name);
            if !value.is_empty() {
                sheet.write_string(at, col_at, value)?;
            }
        }
        // What the export suggested, in the words the Tags sheet shows it in.
        let suggested: Vec<String> = visible
            .iter()
            .filter(|c| row.is_guess(&c.name))
            .map(|c| {
                (
                    c.name.as_str(),
                    shown(schema, c, row, units, schema.roles(), schema.namer()),
                )
            })
            .filter(|(_, value)| !value.contains([';', '=']))
            .map(|(name, value)| format!("{name}={value}"))
            .collect();
        if !suggested.is_empty() {
            sheet.write_string(at, shown_at, suggested.join(";"))?;
        }
    }
    sheet.set_hidden(true);
    Ok(())
}

/// The Technical column that holds the suggestions as shown: after the schema's own columns.
fn guesses_shown_col(schema: &MappingSchema) -> u16 {
    u16::try_from(technical_columns(schema).len() + 1).unwrap_or(u16::MAX)
}

/// Reads a workbook against the current schema: see [`read_workbook`].
pub fn read_xlsx(
    schema: &MappingSchema,
    bytes: &[u8],
) -> Result<Vec<RawMappingRow>, MappingXlsxError> {
    read_xlsx_with(schema, bytes)
}

/// Reads the tag rows of a workbook: see [`read_workbook`].
pub fn read_xlsx_with(
    schema: &MappingSchema,
    bytes: &[u8],
) -> Result<Vec<RawMappingRow>, MappingXlsxError> {
    Ok(read_workbook(schema, bytes)?.rows)
}

/// Reads a workbook.
///
/// Row numbers are the Tags sheet's own, as the engineer sees them. Cells are trimmed and numbers
/// are written back to text the way a person would type them. Rows with every cell empty are
/// skipped but still counted; the grey example row is skipped. Each row starts from its entry on the
/// Technical sheet (technical identifiers only), found by the PLC tag; a PLC tag with no entry there is refused, and every such
/// row is reported. "Use it?" Yes, No and Not sure become `confirmed`, `ignore` and `suggested`;
/// A workbook without a
/// schema version line is read as the current version; one from another major version is refused.
/// Columns the schema does not list are kept in [`RawMappingRow::extra`].
pub fn read_workbook(
    schema: &MappingSchema,
    bytes: &[u8],
) -> Result<WorkbookData, MappingXlsxError> {
    let mut book: Xlsx<_> = open_workbook_from_rs(Cursor::new(bytes))
        .map_err(|e: calamine::XlsxError| MappingXlsxError::NotWorkbook(e.to_string()))?;
    let names = book.sheet_names();
    let find = |wanted: &str| {
        names
            .iter()
            .find(|n| n.eq_ignore_ascii_case(wanted))
            .cloned()
    };
    if find(HOW_TO).is_none() && find(OBSOLETE_HOW_TO).is_some() {
        return Err(MappingXlsxError::Obsolete);
    }
    if let Some(name) = find(HOW_TO)
        && let Some(version) = schema_version_in(&book.worksheet_range(&name)?)?
    {
        version.check()?;
    }
    let tags = find(TAGS).ok_or(MappingXlsxError::MissingSheet(TAGS))?;
    let technical = find(TECHNICAL).ok_or(MappingXlsxError::MissingSheet(TECHNICAL))?;
    let technical_rows = read_technical(schema, &book.worksheet_range(&technical)?)?;
    let units = match find(ALLOWED) {
        Some(name) => read_units(&book.worksheet_range(&name)?),
        None => Vec::new(),
    };
    let mut rows = read_tags(
        schema,
        &book.worksheet_range(&tags)?,
        &technical_rows,
        &units,
    )?;
    let bulk = match find(EQUIPMENT_SUMMARY) {
        Some(name) => {
            let answers = read_equipment_summary(&book.worksheet_range(&name)?, schema)?;
            apply_equipment_answers(&mut rows, &answers, schema)
        }
        None => EquipmentAnswers::default(),
    };
    let rules = match find(schema.text("rules_sheet")) {
        Some(name) => read_site_rules(&book.worksheet_range(&name)?, schema)?,
        None => Vec::new(),
    };
    let export = match find("Export context") {
        Some(name) => {
            let range = book.worksheet_range(&name)?;
            let cells: Vec<_> = range.rows().collect();
            if cells.len() != 2
                || cells[0].first().map(cell_text).as_deref() != Some("base_digest")
                || cells[1].first().map(cell_text).as_deref() != Some("captured_at")
            {
                return Err(MetadataError.into());
            }
            let metadata = ExportMetadata {
                base_digest: cells[0].get(1).map(cell_text).unwrap_or_default(),
                captured_at: cells[1].get(1).map(cell_text).unwrap_or_default(),
            };
            metadata.validate()?;
            Some(metadata)
        }
        None => None,
    };
    let workspace = workspace::read(&mut book, &rows)?;
    Ok(WorkbookData {
        workspace,
        export,
        rows,
        rules,
        info: SheetInfo::default(),
        bulk,
    })
}

/// The schema version the How-to sheet names, if it does.
fn schema_version_in(range: &Range<Data>) -> Result<Option<SchemaVersion>, MappingXlsxError> {
    for cells in range.rows() {
        let text = cells.first().map_or_else(String::new, cell_text);
        let Some(given) = text
            .get(..VERSION_LABEL.len())
            .filter(|label| label.eq_ignore_ascii_case(VERSION_LABEL))
        else {
            continue;
        };
        let given = text[given.len()..].trim();
        return SchemaVersion::parse(given)
            .map(Some)
            .ok_or_else(|| SchemaVersionError::Unreadable(given.to_owned()).into());
    }
    Ok(None)
}

/// A row of the Technical sheet: the technical identifiers as the export kept them. It never holds
/// a value that a visible cell shows: what the engineer sees, cleared or changed, is what is read.
struct TechnicalRow {
    row: RawMappingRow,
}

/// The Technical sheet by PLC tag, in the order written.
fn read_technical(
    schema: &MappingSchema,
    range: &Range<Data>,
) -> Result<Vec<(String, TechnicalRow)>, MappingXlsxError> {
    let mut sheet_rows = range.rows();
    let head = sheet_rows
        .next()
        .ok_or(MappingXlsxError::EmptySheet(TECHNICAL))?;
    let names: Vec<String> = head.iter().map(cell_text).collect();
    let key_at = names
        .iter()
        .position(|n| n.eq_ignore_ascii_case(PLC_TAG))
        .ok_or(MappingXlsxError::MissingColumn {
            sheet: TECHNICAL,
            column: PLC_TAG,
        })?;
    let mut out = Vec::new();
    for cells in sheet_rows {
        let text = |at: usize| cells.get(at).map_or_else(String::new, cell_text);
        let key = text(key_at);
        if key.is_empty() {
            continue;
        }
        let mut entry = TechnicalRow {
            row: RawMappingRow::default(),
        };
        schema.bind_row(&mut entry.row);
        for (at, name) in names.iter().enumerate() {
            if at == key_at || name.is_empty() {
                continue;
            }
            let value = text(at);
            match name.to_ascii_lowercase().as_str() {
                // Written by older exports as a fallback for the visible cell; never used.
                col::STATUS | col::MIN | col::MAX => {}
                // Drives the guess style only.
                n if n == GUESSES_SHOWN => {}
                _ => entry.row.set_cell(name, value),
            }
        }
        out.push((key, entry));
    }
    Ok(out)
}

/// The units table on the Allowed-words sheet, found by its two headers; empty if the sheet has
/// none (a workbook from before the table). Units are read with the table the workbook carries, so
/// a cell means what it did when the engineer saw it.
fn read_units(range: &Range<Data>) -> Vec<Unit> {
    let rows: Vec<Vec<String>> = range
        .rows()
        .map(|cells| cells.iter().map(cell_text).collect())
        .collect();
    let Some((header_at, written_at)) = rows.iter().enumerate().find_map(|(r, cells)| {
        cells
            .iter()
            .position(|c| c.eq_ignore_ascii_case(UNITS_WRITTEN_AS))
            .map(|c| (r, c))
    }) else {
        return Vec::new();
    };
    rows.iter()
        .skip(header_at + 1)
        .map_while(|cells| {
            let cell = |at: usize| cells.get(at).cloned().unwrap_or_default();
            let (display, code) = (cell(written_at), cell(written_at + 1));
            (!display.is_empty() && !code.is_empty()).then(|| Unit {
                code,
                display,
                measures: Some(cell(written_at + 2)).filter(|m| !m.is_empty()),
            })
        })
        .collect()
}

/// The Tags sheet, joined to the Technical sheet.
fn read_tags(
    schema: &MappingSchema,
    range: &Range<Data>,
    technical: &[(String, TechnicalRow)],
    units: &[Unit],
) -> Result<Vec<RawMappingRow>, MappingXlsxError> {
    let columns = tag_columns(schema);
    let all: Vec<Vec<String>> = range
        .rows()
        .map(|cells| cells.iter().map(cell_text).collect())
        .collect();
    // A range starts at its first non-empty cell, so the header may not be on row 1.
    let start_row = range
        .start()
        .map_or(0, |(r, _)| usize::try_from(r).unwrap_or(0));
    let header_at = all
        .iter()
        .position(|cells| cells.iter().any(|c| c.eq_ignore_ascii_case(PLC_TAG)))
        .ok_or(if all.is_empty() {
            MappingXlsxError::EmptySheet(TAGS)
        } else {
            MappingXlsxError::MissingColumn {
                sheet: TAGS,
                column: PLC_TAG,
            }
        })?;
    let head = &all[header_at];
    let lower: Vec<String> = head.iter().map(|h| h.to_lowercase()).collect();
    for (i, name) in lower.iter().enumerate() {
        if !name.is_empty() && lower[..i].contains(name) {
            return Err(MappingXlsxError::DuplicateColumn {
                sheet: TAGS,
                column: name.clone(),
            });
        }
    }
    let position = |name: &str| lower.iter().position(|n| n == &name.to_lowercase());
    let key_at = position(PLC_TAG).unwrap_or(0);
    let known: Vec<Option<usize>> = columns.iter().map(|c| position(&c.header)).collect();
    let note_at = position(NOTE);
    let extra: Vec<(String, usize)> = head
        .iter()
        .enumerate()
        .filter(|(i, h)| {
            !h.is_empty() && *i != key_at && Some(*i) != note_at && !known.contains(&Some(*i))
        })
        .map(|(i, h)| (h.clone(), i))
        .collect();

    let mut rows = Vec::new();
    let mut unknown = Vec::new();
    for (index, cells) in all.iter().enumerate().skip(header_at + 1) {
        let text = |at: usize| cells.get(at).cloned().unwrap_or_default();
        let key = text(key_at);
        if index == header_at + 1 && key.to_lowercase().starts_with("example") {
            continue;
        }
        if cells.iter().all(String::is_empty) {
            continue;
        }
        let sheet_row = start_row + index + 1;
        let Some((_, entry)) = technical.iter().find(|(k, _)| *k == key) else {
            unknown.push(UnknownTag {
                row: sheet_row,
                tag: key,
            });
            continue;
        };
        let mut row = entry.row.clone();
        row.row = sheet_row;
        for (column, at) in columns.iter().zip(&known) {
            let Some(at) = at else { continue };
            let value = text(*at);
            let value = match column.allowed {
                AllowedSource::MappingStatus => match MappingStatus::parse_plain(&value) {
                    Some(status) => status.as_str().to_owned(),
                    None => value,
                },
                _ => stored(column, value, units, schema.roles(), schema.namer()),
            };
            row.set_cell(&column.name, value);
        }
        for (header, at) in &extra {
            row.set_extra(header, text(*at));
        }
        rows.push(row);
    }
    if unknown.is_empty() {
        Ok(rows)
    } else {
        Err(MappingXlsxError::UnknownTags(UnknownTags(unknown)))
    }
}

/// The Naming rules sheet: a line with a "tag contains" text must say what it means and give an
/// explicit answer in "Use it?"; only Yes applies. Every problem is reported, none is guessed.
fn read_site_rules(
    range: &Range<Data>,
    schema: &MappingSchema,
) -> Result<Vec<RuleLine>, MappingXlsxError> {
    let start_row = range
        .start()
        .map_or(0, |(r, _)| usize::try_from(r).unwrap_or(0));
    let mut lines = Vec::new();
    let mut problems = Vec::new();
    for (index, cells) in range.rows().enumerate().skip(1) {
        let text = |at: usize| cells.get(at).map_or_else(String::new, cell_text);
        let contains = text(0);
        // The worked example under the headers is not a rule.
        if contains.is_empty() || contains.to_lowercase().starts_with("example") {
            continue;
        }
        let row = start_row + index + 1;
        let sheet_name = schema.text("rules_diagnostic");
        let means = text(1);
        let means_value = RuleMeans::from_kind(&means, &text(2), schema).filter(|value| {
            schema.namer().data().fields.is_empty()
                || kyubi_context::mapping_prefill::rule_kinds(schema).contains(&value.kind())
        });
        if means_value.is_none() {
            problems.push(format!(
                "{sheet_name}, row {row}: {means:?} is not something a rule can say; select a meaning declared by the active schema."
            ));
        }
        let answer = text(3);
        let status = MappingStatus::parse_plain(&answer);
        if status.is_none() {
            problems.push(if answer.is_empty() {
                format!("{sheet_name}, row {row}: \"Use it?\" is empty; say Yes, No or Not sure. Only Yes applies.")
            } else {
                format!("{sheet_name}, row {row}: {answer:?} is not an answer; say Yes, No or Not sure. Only Yes applies.")
            });
        }
        let (Some(means_value), Some(status)) = (means_value, status) else {
            continue;
        };
        lines.push(RuleLine {
            rule: SiteRule {
                contains,
                means: means_value,
            },
            status,
            note: text(4),
        });
    }
    if problems.is_empty() {
        Ok(lines)
    } else {
        Err(MappingXlsxError::SiteRules(SiteRuleProblems(problems)))
    }
}

/// A cell as the text a person would see, trimmed.
fn cell_text(cell: &Data) -> String {
    match cell {
        Data::String(s) | Data::DateTimeIso(s) | Data::DurationIso(s) => s.trim().to_owned(),
        Data::Int(i) => i.to_string(),
        Data::Float(f) => f.to_string(),
        Data::Bool(b) => b.to_string(),
        Data::DateTime(d) => d.as_f64().to_string(),
        Data::Error(_) | Data::Empty => String::new(),
    }
}

/// Optional workspace collection interchange.
pub mod workspace;

#[cfg(test)]
mod portability_tests {
    #[test]
    #[allow(clippy::unwrap_used)]
    fn workbook_zip_platform_is_pinned_without_changing_windows_bytes() {
        let mut workbook = rust_xlsxwriter::Workbook::new();
        workbook
            .add_worksheet()
            .write_string(0, 0, "portable")
            .unwrap();
        let original = workbook.save_to_buffer().unwrap();
        let pinned = super::pin_zip_platform(original.clone()).unwrap();
        #[cfg(windows)]
        assert_eq!(pinned, original);
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(&pinned)).unwrap();
        let mut other_platform = pinned.clone();
        for index in 0..archive.len() {
            let entry = archive.by_index_raw(index).unwrap();
            assert_eq!(entry.system(), zip::System::Dos);
            // ZIP APPNOTE host-system identifier for Unix.
            other_platform
                [entry.central_header_start() as usize + super::ZIP_MADE_BY_SYSTEM_OFFSET] = 3;
        }
        assert_eq!(super::pin_zip_platform(other_platform).unwrap(), pinned);
    }
}
