//! The mapping schema (ADR 0009): the one description of the mapping file's columns. The CSV
//! adapter, the workbook adapter (columns, drop-downs, instructions) and the import checks all
//! take their column names, types and allowed values from here, so a column is added in one place.
//!
//! The schema is versioned. A file records the version it was written with; a reader refuses a
//! file whose major version it does not know ([`SchemaVersion::check`]).

use std::fmt;

use crate::mapping::BatchRole;
use crate::mapping_rules::MappingStatus;

/// The names of the columns that [`RawMappingRow`](crate::mapping_rules::RawMappingRow) has a
/// field for. Anything else the schema lists, or a file carries, travels in its `extra` cells.
pub mod col {
    /// The device's id in `channels.toml`.
    pub const DEVICE: &str = "device";
    /// The channel's address in `channels.toml`.
    pub const ADDRESS: &str = "address";
    /// ISA-95 site.
    pub const SITE: &str = "site";
    /// ISA-95 area.
    pub const AREA: &str = "area";
    /// ISA-95 unit.
    pub const UNIT: &str = "unit";
    /// The equipment's name.
    pub const EQUIPMENT: &str = "equipment";
    /// The equipment's ontology class.
    pub const EQUIPMENT_CLASS: &str = "equipment_class";
    /// The signal's name.
    pub const SIGNAL: &str = "signal";
    /// The signal's ontology property.
    pub const SIGNAL_PROPERTY: &str = "signal_property";
    /// The ISA-5.1 instrument tag, when the PLC tag contains one.
    pub const INSTRUMENT_TAG: &str = "instrument_tag";
    /// Unit of measure, free text.
    pub const UOM: &str = "uom";
    /// Unit of measure as a UCUM code.
    pub const UOM_UCUM: &str = "uom_ucum";
    /// Lower end of the engineering range.
    pub const MIN: &str = "min";
    /// Upper end of the engineering range.
    pub const MAX: &str = "max";
    /// The ISA-88 role of the tag.
    pub const BATCH_ROLE: &str = "batch_role";
    /// Where the row stands in review.
    pub const STATUS: &str = "status";
    /// The variable's original browse name.
    pub const DISPLAY_NAME: &str = "display_name";
    /// Adapter-supplied tag name; the address and human browse label remain separate.
    pub const TAG_NAME: &str = "tag_name";
    /// Why a row is ignored.
    pub const REASON: &str = "reason";
    /// The cells the export guessed, as `column=value` pairs (see `RawMappingRow::is_guess`).
    pub const GUESSED: &str = "guessed";
    /// How sure the export is about the suggested parts: High, Medium or Low.
    pub const CONFIDENCE: &str = "confidence";
    /// Why the confidence is what it is, in plain words; the workbook shows it as hover text.
    pub const CONFIDENCE_REASON: &str = "confidence_reason";
    /// `yes` when the tag was not found in the PLC the last time the mapping was exported.
    pub const NOT_FOUND: &str = "not_found";
}

/// The sheet of a workbook a column belongs to. A CSV file has one row per channel with the
/// columns of both.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Sheet {
    /// One row per piece of equipment.
    Equipment,
    /// One row per channel.
    Signals,
}

/// What a column holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColumnType {
    /// Free text.
    Text,
    /// A number (a decimal comma is accepted when a CSV file is not comma-separated).
    Number,
    /// One of a list (see [`AllowedSource`]).
    Enum,
}

/// Where the allowed values of a column come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AllowedSource {
    /// No list.
    None,
    /// The equipment classes of ONT-001.
    OntologyClasses,
    /// The signal properties of ONT-001.
    OntologyProperties,
    /// The values of [`MappingStatus`].
    MappingStatus,
    /// The values of [`BatchRole`].
    BatchRole,
}

impl AllowedSource {
    /// Whether a value outside the list is an error. The ontology lists are open: an unknown
    /// value is only a proposal (ADR 0009, decision 7).
    pub fn is_closed(self) -> bool {
        matches!(self, Self::MappingStatus | Self::BatchRole)
    }
}

/// An optional standard layer of the mapping (ADR 0009, "Standard layers"). Switched on per edge
/// with `[edge] standards`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Standard {
    /// ISA-95: the equipment hierarchy (area, process unit, equipment).
    Isa95,
    /// ISA-88: batch control (batch tags, per unit).
    Isa88,
    /// ISA-5.1: instrument tags and what they measure.
    Isa51,
}

impl Standard {
    /// Every standard, in the order the workbook groups them.
    pub const ALL: [Self; 3] = [Self::Isa95, Self::Isa51, Self::Isa88];

    /// The name used in `channels.toml`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Isa95 => "isa95",
            Self::Isa88 => "isa88",
            Self::Isa51 => "isa51",
        }
    }

    /// Reads a name from `channels.toml`, ignoring case.
    pub fn parse(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "isa95" => Some(Self::Isa95),
            "isa88" => Some(Self::Isa88),
            "isa51" => Some(Self::Isa51),
            _ => None,
        }
    }
}

/// The standards that are switched on. The default is ISA-95 only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Standards(Vec<Standard>);

impl Standards {
    /// The given standards, without repeats.
    pub fn new(standards: impl IntoIterator<Item = Standard>) -> Self {
        let mut list: Vec<Standard> = Vec::new();
        for s in standards {
            if !list.contains(&s) {
                list.push(s);
            }
        }
        list.sort();
        Self(list)
    }

    /// Every standard on.
    pub fn all() -> Self {
        Self::new(Standard::ALL)
    }

    /// Whether `standard` is on.
    pub fn has(&self, standard: Standard) -> bool {
        self.0.contains(&standard)
    }

    /// Whether any of `standards` is on.
    pub fn has_any(&self, standards: &[Standard]) -> bool {
        standards.iter().any(|s| self.has(*s))
    }
}

impl Default for Standards {
    fn default() -> Self {
        Self::new([Standard::Isa95])
    }
}

/// The colour group a column sits under in the workbook.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Group {
    /// Where the tag is: ISA-95.
    Where,
    /// What it is: the signal, what it measures, its units and range.
    What,
    /// Batch context: ISA-88.
    Batch,
    /// The engineer's decision.
    Decide,
    /// Plumbing: shown on no sheet of its own.
    Technical,
}

impl Group {
    /// The standard that switches the group on; `None` for a group that is always shown.
    pub const fn standard(self) -> Option<Standard> {
        match self {
            Self::Where => Some(Standard::Isa95),
            Self::What => None,
            Self::Batch => Some(Standard::Isa88),
            Self::Decide | Self::Technical => None,
        }
    }

    /// The bar above the headers.
    pub const fn title(self) -> &'static str {
        match self {
            Self::Where => "WHERE",
            Self::What => "WHAT",
            Self::Batch => "BATCH",
            Self::Decide => "DECIDE",
            Self::Technical => "TECHNICAL",
        }
    }
}

/// When a cell must be filled in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Required {
    /// Never required.
    Never,
    /// Always required.
    Always,
    /// Required when any of these standards is on.
    IfAny(&'static [Standard]),
}

impl Required {
    /// Whether the cell is required with `standards` on.
    pub fn applies(self, standards: &Standards) -> bool {
        match self {
            Self::Never => false,
            Self::Always => true,
            Self::IfAny(list) => standards.has_any(list),
        }
    }
}

/// One column of the mapping.
#[derive(Debug, Clone, PartialEq)]
pub struct Column {
    /// The header text; matched without regard to case when reading.
    pub name: String,
    /// The sheet it belongs to.
    pub sheet: Sheet,
    /// Its place among the columns of its sheet, from 0.
    pub position: u16,
    /// What it means, for the instructions.
    pub description: String,
    /// What it holds.
    pub kind: ColumnType,
    /// Where its allowed values come from.
    pub allowed: AllowedSource,
    /// A width for the column in a workbook, in characters.
    pub width: u16,
    /// The colour group it sits under.
    pub group: Group,
    /// The plain header an engineer sees in the workbook (the CSV keeps `name`).
    pub header: String,
    /// An example value, shown on the grey example row.
    pub example: String,
    /// When a cell must be filled in.
    pub required: Required,
}

impl Column {
    /// A free-text column with no list.
    pub fn text(
        name: impl Into<String>,
        sheet: Sheet,
        position: u16,
        width: u16,
        description: impl Into<String>,
    ) -> Self {
        Self {
            name: name.into(),
            sheet,
            position,
            description: description.into(),
            kind: ColumnType::Text,
            allowed: AllowedSource::None,
            width,
            group: Group::Technical,
            header: String::new(),
            example: String::new(),
            required: Required::Never,
        }
    }

    /// Sets the group, plain header, example and required-when rule.
    #[must_use]
    pub fn describe(
        mut self,
        group: Group,
        header: &str,
        example: &str,
        required: Required,
    ) -> Self {
        self.group = group;
        self.header = header.to_owned();
        self.example = example.to_owned();
        self.required = required;
        self
    }

    /// Makes it a number column.
    #[must_use]
    pub fn number(mut self) -> Self {
        self.kind = ColumnType::Number;
        self
    }

    /// Makes it a column of values from `allowed`.
    #[must_use]
    pub fn from_list(mut self, allowed: AllowedSource) -> Self {
        self.kind = ColumnType::Enum;
        self.allowed = allowed;
        self
    }
}

/// The version of the schema, `major.minor`. A new minor version only adds columns; a new major
/// version changes what a file means, so an older reader refuses it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SchemaVersion {
    /// Incompatible changes.
    pub major: u16,
    /// Compatible additions.
    pub minor: u16,
}

impl SchemaVersion {
    /// The version this build reads and writes.
    pub const CURRENT: Self = Self { major: 1, minor: 1 };

    /// Reads `1.0` or `1`.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let (major, minor) = text.split_once('.').unwrap_or((text, "0"));
        Some(Self {
            major: major.trim().parse().ok()?,
            minor: minor.trim().parse().ok()?,
        })
    }

    /// Refuses a version this build does not know: another major version.
    pub fn check(self) -> Result<(), SchemaVersionError> {
        if self.major == Self::CURRENT.major {
            Ok(())
        } else {
            Err(SchemaVersionError::Unsupported {
                found: self,
                supported: Self::CURRENT.major,
            })
        }
    }
}

impl fmt::Display for SchemaVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.major, self.minor)
    }
}

/// Why a file's schema version is not accepted.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SchemaVersionError {
    /// The file is from a schema this build does not know.
    #[error(
        "the file uses mapping schema version {found}, but this Kyubi reads version {supported}.x; \
         use the Kyubi release that wrote it, or export the mapping again"
    )]
    Unsupported {
        /// The version in the file.
        found: SchemaVersion,
        /// The major version this build reads.
        supported: u16,
    },
    /// The file has a schema version line that is not a version.
    #[error("the mapping schema version `{0}` in the file is not a version like 1.0")]
    Unreadable(String),
}

/// The columns of the mapping and the version they are at.
#[derive(Debug, Clone, PartialEq)]
pub struct MappingSchema {
    /// The version.
    pub version: SchemaVersion,
    columns: Vec<Column>,
    standards: Standards,
}

impl MappingSchema {
    /// A schema of `columns`. Their order is the order of the columns of a CSV file (the first
    /// column of a name; a name may be listed once for each sheet it is on).
    pub fn new(version: SchemaVersion, columns: Vec<Column>) -> Self {
        Self {
            version,
            columns,
            standards: Standards::all(),
        }
    }

    /// A schema of `columns`, each given its group, plain header, example and required-when rule.
    fn described(version: SchemaVersion, columns: Vec<Column>) -> Self {
        use Group::{Batch, Decide, Technical, What, Where};
        use Required::{Always, IfAny, Never};
        use Standard::{Isa88, Isa95};
        let columns = columns
            .into_iter()
            .map(|c| {
                let (group, header, example, required) = match c.name.as_str() {
                    col::DEVICE => (Technical, "Device", "plc-salts-01", Always),
                    col::ADDRESS => (
                        Technical,
                        "PLC tag",
                        "nsu=http://plant/;s=TK201.Level",
                        Always,
                    ),
                    col::SITE => (Technical, "Site", "pbg", IfAny(&[Isa95])),
                    col::AREA => (Where, "Area", "Salts Area", IfAny(&[Isa95])),
                    col::UNIT => (Where, "Process unit", "U200", IfAny(&[Isa95, Isa88])),
                    col::EQUIPMENT => (Where, "Equipment", "TK-201", IfAny(&[Isa95, Isa88])),
                    col::EQUIPMENT_CLASS => (Where, "Machine type", "tank", Never),
                    col::SIGNAL => (What, "Signal", "level", IfAny(&[Isa95])),
                    col::SIGNAL_PROPERTY => (What, "Measures", "level", Never),
                    col::INSTRUMENT_TAG => (What, "Instrument tag", "LT-201", Never),
                    col::UOM => (What, "Eng. units", "m", Never),
                    col::UOM_UCUM => (Technical, "UCUM code", "m", Never),
                    col::MIN => (What, "Range low", "0", Never),
                    col::MAX => (What, "Range high", "5", Never),
                    col::BATCH_ROLE => (Batch, "Batch tag?", "phase", Never),
                    col::STATUS => (Decide, "Use it?", "confirmed", Always),
                    col::DISPLAY_NAME => (Technical, "Display name", "Level", Never),
                    col::REASON => (Technical, "Reason", "", Never),
                    col::GUESSED => (Technical, "Guessed", "", Never),
                    col::NOT_FOUND => (Technical, "Not found", "", Never),
                    col::CONFIDENCE => (Decide, "Confidence", "High", Never),
                    col::CONFIDENCE_REASON => (Technical, "Confidence reason", "", Never),
                    _ => (Technical, "", "", Never),
                };
                let header = if header.is_empty() {
                    c.name.clone()
                } else {
                    header.to_owned()
                };
                c.describe(group, &header, example, required)
            })
            .collect();
        Self::new(version, columns)
    }

    /// The schema of this version: ADR 0009's columns.
    pub fn current() -> Self {
        use Sheet::{Equipment as E, Signals as S};
        let status = |sheet, position, width, description: &str| {
            Column::text(col::STATUS, sheet, position, width, description)
                .from_list(AllowedSource::MappingStatus)
        };
        let mut schema = Self::described(
            SchemaVersion::CURRENT,
            vec![
                Column::text(
                    col::DEVICE,
                    S,
                    0,
                    16,
                    "the device's id exactly as in channels.toml. Do not change it.",
                ),
                Column::text(
                    col::ADDRESS,
                    S,
                    1,
                    44,
                    "the channel's address exactly as in channels.toml. Do not change it.",
                ),
                Column::text(
                    col::SITE,
                    E,
                    0,
                    14,
                    "the site, e.g. pbg. Type it as you normally write it.",
                ),
                Column::text(
                    col::AREA,
                    E,
                    1,
                    16,
                    "the part of the plant the machine is in, e.g. Salts Area. Type it as you normally write it.",
                ),
                Column::text(
                    col::UNIT,
                    E,
                    2,
                    14,
                    "the process unit the machine belongs to, e.g. U200. Type it as you normally write it.",
                ),
                Column::text(
                    col::EQUIPMENT,
                    S,
                    2,
                    16,
                    "the machine this tag belongs to, e.g. TK-201. Type it as you normally write it.",
                ),
                Column::text(
                    col::EQUIPMENT_CLASS,
                    S,
                    3,
                    16,
                    "the kind of machine, e.g. tank or pump. A word that is not in the list is accepted with a warning and collected as a proposal.",
                )
                .from_list(AllowedSource::OntologyClasses),
                Column::text(
                    col::SIGNAL,
                    S,
                    4,
                    22,
                    "what the tag is on the machine, e.g. temperature, speed or running. Not the instrument's tag.",
                ),
                Column::text(
                    col::SIGNAL_PROPERTY,
                    S,
                    5,
                    16,
                    "what the tag measures. A word that is not in the list is accepted with a warning and collected as a proposal.",
                )
                .from_list(AllowedSource::OntologyProperties),
                Column::text(
                    col::INSTRUMENT_TAG,
                    S,
                    6,
                    16,
                    "the instrument's tag (ISA-5.1), only when the PLC tag contains one, e.g. LT-201 or FIC-210.",
                ),
                Column::text(
                    col::UOM,
                    S,
                    7,
                    10,
                    "unit of measure, free text (degC, bar, m3/h).",
                ),
                Column::text(
                    col::UOM_UCUM,
                    S,
                    8,
                    12,
                    "the unit's UCUM code; optional.",
                ),
                Column::text(
                    col::MIN,
                    S,
                    9,
                    10,
                    "the lower end of the engineering range, a number, not above the high end.",
                )
                .number(),
                Column::text(
                    col::MAX,
                    S,
                    10,
                    10,
                    "the upper end of the engineering range, a number, not below the low end.",
                )
                .number(),
                Column::text(
                    col::BATCH_ROLE,
                    S,
                    11,
                    16,
                    "the part this tag plays for its unit's batch. A unit has at most one tag per part.",
                )
                .from_list(AllowedSource::BatchRole),
                status(
                    S,
                    12,
                    12,
                    "where the row stands in review (see status below). Only confirmed rows are mapped.",
                ),
                Column::text(
                    col::DISPLAY_NAME,
                    S,
                    13,
                    28,
                    "the variable's original browse name; for people, not stored.",
                ),
                Column::text(
                    col::REASON,
                    S,
                    14,
                    40,
                    "why a row was set to ignore.",
                ),
                Column::text(
                    col::GUESSED,
                    S,
                    15,
                    30,
                    "the cells the export filled in as guesses; leave it alone.",
                ),
                Column::text(
                    col::NOT_FOUND,
                    S,
                    16,
                    10,
                    "yes when the PLC no longer has the tag; the row is kept.",
                ),
                Column::text(
                    col::CONFIDENCE,
                    S,
                    17,
                    12,
                    "how sure the export is about the suggested parts: High (every part matched a known pattern and the PLC gave the units), Medium or Low. Hover for the reason. For you to filter by; changing it does nothing.",
                ),
                Column::text(
                    col::CONFIDENCE_REASON,
                    S,
                    18,
                    40,
                    "why the confidence is what it is.",
                ),
                // The Equipment sheet's own entries of names the Signals sheet has too.
                Column::text(
                    col::EQUIPMENT,
                    E,
                    3,
                    22,
                    "the machine this tag belongs to, e.g. TK-201. Type it as you normally write it.",
                ),
                Column::text(
                    col::DISPLAY_NAME,
                    E,
                    5,
                    24,
                    "your own note; it is not stored.",
                ),
                status(
                    E,
                    6,
                    12,
                    "a summary for review. `ignore` here ignores every signal of the equipment; it does not confirm its signals.",
                ),
            ],
        );
        if let Some(mut name) = schema.column(col::DISPLAY_NAME, Some(S)).cloned() {
            name.name = col::TAG_NAME.into();
            name.header = "Source tag name".into();
            name.description =
                "Adapter-supplied source name; no address syntax is interpreted by the mapping."
                    .into();
            name.position = schema
                .columns
                .iter()
                .filter(|c| c.sheet == S)
                .map(|c| c.position)
                .max()
                .unwrap_or_default()
                .saturating_add(1);
            schema.columns.push(name);
        }
        schema
    }

    /// The same schema with one more column, after the others of its sheet if `column.position`
    /// is the next free one.
    #[must_use]
    pub fn with_column(mut self, column: Column) -> Self {
        self.columns.push(column);
        self
    }

    /// Whether `column` is shown with `standards` on: its group's standard is on, the group has
    /// none (always shown), or a standard that is on requires it (ISA-88 alone still needs the
    /// unit and the equipment).
    pub fn is_shown(column: &Column, standards: &Standards) -> bool {
        let own = match column.name.as_str() {
            col::INSTRUMENT_TAG => Some(Standard::Isa51),
            col::EQUIPMENT_CLASS => None,
            _ => column.group.standard(),
        };
        match own {
            Some(standard) => standards.has(standard) || column.required.applies(standards),
            None => true,
        }
    }

    /// The same schema without the columns that `standards` leave out ([`Self::is_shown`]);
    /// positions are closed up so the sheets have no holes.
    #[must_use]
    pub fn for_standards(&self, standards: &Standards) -> Self {
        let mut kept: Vec<Column> = self
            .columns
            .iter()
            .filter(|c| Self::is_shown(c, standards))
            .cloned()
            .collect();
        for sheet in [Sheet::Equipment, Sheet::Signals] {
            let mut order: Vec<u16> = kept
                .iter()
                .filter(|c| c.sheet == sheet)
                .map(|c| c.position)
                .collect();
            order.sort_unstable();
            for c in kept.iter_mut().filter(|c| c.sheet == sheet) {
                c.position =
                    u16::try_from(order.iter().position(|p| *p == c.position).unwrap_or(0))
                        .unwrap_or(0);
            }
        }
        let mut schema = Self::new(self.version, kept);
        schema.standards = standards.clone();
        schema
    }

    /// The standards this schema was cut to ([`Self::for_standards`]); all of them for the
    /// uncut schema, so every required-when rule applies.
    pub fn standards(&self) -> &Standards {
        &self.standards
    }

    /// Every column, as listed.
    pub fn columns(&self) -> &[Column] {
        &self.columns
    }

    /// The columns of `sheet`, in the order of the sheet.
    pub fn sheet_columns(&self, sheet: Sheet) -> Vec<&Column> {
        let mut columns: Vec<&Column> = self.columns.iter().filter(|c| c.sheet == sheet).collect();
        columns.sort_by_key(|c| c.position);
        columns
    }

    /// The columns of a CSV file: each name once, in the order listed.
    pub fn flat_columns(&self) -> Vec<&Column> {
        let mut flat: Vec<&Column> = Vec::new();
        for column in &self.columns {
            if !flat.iter().any(|c| c.name == column.name) {
                flat.push(column);
            }
        }
        flat
    }

    /// The column called `name` (any case), on `sheet` if given, else the first listed.
    pub fn column(&self, name: &str, sheet: Option<Sheet>) -> Option<&Column> {
        self.columns
            .iter()
            .find(|c| c.name.eq_ignore_ascii_case(name) && sheet.is_none_or(|s| c.sheet == s))
    }
}

impl MappingStatus {
    /// Every status, in the order they are listed.
    pub const ALL: [Self; 3] = [Self::Suggested, Self::Confirmed, Self::Ignore];

    /// What the status means, for the instructions and the list of allowed values.
    pub const fn description(self) -> &'static str {
        match self {
            Self::Suggested => {
                "written by the export, nobody has looked at it; import does not map it"
            }
            Self::Confirmed => "checked by an engineer; import maps it",
            Self::Ignore => "deliberately not mapped",
        }
    }

    /// The plain word an engineer sees in the workbook's "Use it?" column.
    pub const fn plain(self) -> &'static str {
        match self {
            Self::Suggested => "Not sure",
            Self::Confirmed => "Yes",
            Self::Ignore => "No",
        }
    }

    /// Reads the workbook's plain word (`Yes`, `No`, `Not sure`) or the file's own word, ignoring
    /// case; `None` for anything else, including empty.
    pub fn parse_plain(cell: &str) -> Option<Self> {
        match cell.trim().to_ascii_lowercase().as_str() {
            "yes" => Some(Self::Confirmed),
            "no" => Some(Self::Ignore),
            "not sure" => Some(Self::Suggested),
            _ => Self::parse(cell),
        }
    }

    /// What the plain word means, for the workbook's list of allowed words.
    pub const fn plain_description(self) -> &'static str {
        match self {
            Self::Suggested => "not decided yet; the tag is not used until you say Yes",
            Self::Confirmed => "use this tag; the row is checked and mapped",
            Self::Ignore => "leave this tag out on purpose",
        }
    }
}

impl BatchRole {
    /// Every role, in the order they are listed.
    pub const ALL: [Self; 7] = [
        Self::None,
        Self::BatchId,
        Self::Recipe,
        Self::Procedure,
        Self::UnitProcedure,
        Self::Operation,
        Self::Phase,
    ];

    /// The name an engineer sees in the workbook's "Batch tag?" column; the CSV keeps
    /// [`BatchRole::as_str`].
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::BatchId => "Batch ID",
            Self::Recipe => "Recipe",
            Self::Procedure => "Procedure",
            Self::UnitProcedure => "Unit procedure",
            Self::Operation => "Operation",
            Self::Phase => "Phase",
        }
    }

    /// Reads a display name or the file's own code, ignoring case and extra spaces; `None` for
    /// anything else. Empty is [`BatchRole::None`], as in the CSV.
    pub fn parse_display(cell: &str) -> Option<Self> {
        let words: Vec<&str> = cell.split_whitespace().collect();
        let cell = words.join(" ");
        Self::ALL
            .into_iter()
            .find(|r| r.display_name().eq_ignore_ascii_case(&cell))
            .or_else(|| Self::parse(&cell.to_ascii_lowercase()))
    }

    /// What the role means, for the instructions and the list of allowed values.
    pub const fn description(self) -> &'static str {
        match self {
            Self::None => "not a batch tag",
            Self::BatchId => "the unit's current batch id",
            Self::Recipe => "the current recipe",
            Self::Procedure => "the current procedure",
            Self::UnitProcedure => "the current unit procedure",
            Self::Operation => "the current operation",
            Self::Phase => "the current phase",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_flat_columns_keep_the_order_of_the_csv_file() {
        let schema = MappingSchema::current();
        let names: Vec<&str> = schema
            .flat_columns()
            .iter()
            .map(|c| c.name.as_str())
            .collect();
        assert_eq!(
            names,
            [
                "device",
                "address",
                "site",
                "area",
                "unit",
                "equipment",
                "equipment_class",
                "signal",
                "signal_property",
                "instrument_tag",
                "uom",
                "uom_ucum",
                "min",
                "max",
                "batch_role",
                "status",
                "display_name",
                "reason",
                "guessed",
                "not_found",
                "confidence",
                "confidence_reason",
                "tag_name"
            ]
        );
    }

    #[test]
    fn each_sheet_lists_its_columns_in_order() {
        let schema = MappingSchema::current();
        let names = |sheet| -> Vec<&str> {
            schema
                .sheet_columns(sheet)
                .iter()
                .map(|c| c.name.as_str())
                .collect()
        };
        assert_eq!(
            names(Sheet::Equipment),
            [
                "site",
                "area",
                "unit",
                "equipment",
                "display_name",
                "status"
            ]
        );
        assert_eq!(
            names(Sheet::Signals),
            [
                "device",
                "address",
                "equipment",
                "equipment_class",
                "signal",
                "signal_property",
                "instrument_tag",
                "uom",
                "uom_ucum",
                "min",
                "max",
                "batch_role",
                "status",
                "display_name",
                "reason",
                "guessed",
                "not_found",
                "confidence",
                "confidence_reason",
                "tag_name"
            ]
        );
    }

    #[test]
    fn every_enum_value_is_listed_and_parses_back() {
        for status in MappingStatus::ALL {
            assert_eq!(MappingStatus::parse(status.as_str()), Some(status));
            assert!(!status.description().is_empty());
        }
        for role in BatchRole::ALL {
            assert_eq!(BatchRole::parse_display(role.display_name()), Some(role));
            assert_eq!(BatchRole::parse_display(role.as_str()), Some(role));
            assert_eq!(BatchRole::parse(role.as_str()), Some(role));
            assert!(!role.description().is_empty());
        }
    }

    #[test]
    fn versions_parse_and_only_the_known_major_is_accepted() {
        assert_eq!(
            SchemaVersion::parse("1.0"),
            Some(SchemaVersion { major: 1, minor: 0 })
        );
        assert_eq!(
            SchemaVersion::parse(" 1 "),
            Some(SchemaVersion { major: 1, minor: 0 })
        );
        assert_eq!(SchemaVersion::parse("one"), None);
        assert!(SchemaVersion { major: 1, minor: 7 }.check().is_ok());
        let error = SchemaVersion { major: 2, minor: 0 }.check().unwrap_err();
        assert!(error.to_string().contains("version 2.0"), "{error}");
    }
}

#[cfg(test)]
mod meta_tests {
    use super::*;

    #[test]
    fn every_column_has_a_plain_header_and_a_group() {
        for c in MappingSchema::current().columns() {
            assert!(!c.header.is_empty(), "{}", c.name);
            assert_ne!(c.header, c.name.to_uppercase());
        }
        let schema = MappingSchema::current();
        let header = |n| schema.column(n, None).unwrap().header.clone();
        assert_eq!(header("address"), "PLC tag");
        assert_eq!(header("status"), "Use it?");
        assert_eq!(header("signal_property"), "Measures");
    }

    #[test]
    fn required_follows_the_standards_that_are_on() {
        let schema = MappingSchema::current();
        let isa95 = Standards::default();
        let isa51 = Standards::new([Standard::Isa51]);
        let isa88 = Standards::new([Standard::Isa88]);
        let req = |n: &str, s: &Standards| schema.column(n, None).unwrap().required.applies(s);
        for s in [&isa95, &isa51, &isa88] {
            assert!(req("address", s) && req("status", s));
        }
        assert!(req("equipment", &isa95) && req("equipment", &isa88));
        assert!(!req("equipment", &isa51));
        assert!(!req("area", &isa88));
    }

    #[test]
    fn standards_parse_and_default_to_isa95() {
        assert_eq!(Standards::default(), Standards::new([Standard::Isa95]));
        assert_eq!(Standard::parse(" ISA88 "), Some(Standard::Isa88));
        assert_eq!(Standard::parse("isa99"), None);
    }
    #[test]
    fn only_the_groups_that_are_on_are_shown() {
        let names = |standards: &Standards, sheet| -> Vec<String> {
            MappingSchema::current()
                .for_standards(standards)
                .sheet_columns(sheet)
                .iter()
                .map(|c| c.name.clone())
                .collect()
        };
        let isa95 = names(&Standards::default(), Sheet::Signals);
        assert!(isa95.contains(&"signal".to_owned()));
        assert!(!isa95.contains(&"batch_role".to_owned()), "{isa95:?}");
        let isa88 = names(&Standards::new([Standard::Isa88]), Sheet::Equipment);
        assert_eq!(
            isa88,
            ["site", "unit", "equipment", "display_name", "status"]
        );
        let none = names(&Standards::new([]), Sheet::Signals);
        assert!(none.contains(&"address".to_owned()) && none.contains(&"status".to_owned()));
        assert!(!none.contains(&"instrument_tag".to_owned()));
        assert!(
            none.contains(&"equipment_class".to_owned()),
            "Machine type is always shown"
        );
        // Positions are closed up.
        let positions: Vec<u16> = MappingSchema::current()
            .for_standards(&Standards::new([Standard::Isa51]))
            .sheet_columns(Sheet::Signals)
            .iter()
            .map(|c| c.position)
            .collect();
        assert_eq!(
            positions,
            (0..u16::try_from(positions.len()).unwrap()).collect::<Vec<_>>()
        );
    }
}
