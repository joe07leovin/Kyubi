//! The mapping schema (ADR 0009): the one description of the mapping file's columns. The CSV
//! adapter, the workbook adapter (columns, drop-downs, instructions) and the import checks all
//! take their column names, types and allowed values from here, so a column is added in one place.
//!
//! The schema is versioned. A file records the version it was written with; a reader refuses a
//! file whose major version it does not know ([`SchemaVersion::check`]).

use std::fmt;

use crate::mapping_rules::MappingStatus;

/// The names of the columns that [`RawMappingRow`](crate::mapping_rules::RawMappingRow) has a
/// field for. Anything else the schema lists, or a file carries, travels in its `extra` cells.
pub mod col {
    include!(concat!(env!("OUT_DIR"), "/mapping_slots.rs"));
}

/// Source identity and review evidence are not semantic edits, regardless of pack labels.
pub(crate) fn semantic_field(name: &str) -> bool {
    ![
        col::DEVICE,
        col::ADDRESS,
        col::STATUS,
        col::DISPLAY_NAME,
        col::TAG_NAME,
        col::REASON,
        col::GUESSED,
        col::CONFIDENCE,
        col::CONFIDENCE_REASON,
        col::NOT_FOUND,
    ]
    .iter()
    .any(|reserved| name.eq_ignore_ascii_case(reserved))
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
    /// The roles declared by the captured pack.
    Roles,
}

impl AllowedSource {
    /// Whether a value outside the list is an error. The ontology lists are open: an unknown
    /// value is only a proposal (ADR 0009, decision 7).
    pub fn is_closed(self) -> bool {
        matches!(self, Self::MappingStatus | Self::Roles)
    }
}

/// The colour group a column sits under in the workbook.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Group {
    /// Hierarchy location.
    Where,
    /// What it is: the signal, what it measures, its units and range.
    What,
    /// Declared role context.
    Batch,
    /// The engineer's decision.
    Decide,
    /// Plumbing: shown on no sheet of its own.
    Technical,
}

impl Group {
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
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Required {
    /// Never required.
    Never,
    /// Always required.
    Always,
    /// Required by one of the pack identifiers in this declaration.
    Packs(Vec<String>),
}

impl Required {
    /// Whether the cell is required with `standards` on.
    pub fn applies(&self, active: &std::collections::BTreeSet<String>) -> bool {
        match self {
            Self::Never => false,
            Self::Always => true,
            Self::Packs(list) => list.iter().any(|id| active.contains(id)),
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
    /// Position in the human review form.
    pub view_order: usize,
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
    /// Pack identifiers that enable this column.
    pub enabled_for: Vec<String>,
    /// Whether this column is independent of optional schema layers.
    pub always_visible: bool,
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
            view_order: usize::MAX,
            description: description.into(),
            kind: ColumnType::Text,
            allowed: AllowedSource::None,
            width,
            group: Group::Technical,
            header: String::new(),
            example: String::new(),
            required: Required::Never,
            enabled_for: Vec::new(),
            always_visible: true,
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
    known_fields: std::collections::BTreeSet<String>,
    active: std::collections::BTreeSet<String>,
    roles: Vec<crate::schema_pack::Role>,
    path_fields: Vec<String>,
    segment_rule: Option<crate::schema_pack::SegmentRule>,
    role_field: Option<String>,
    entity_fields: Vec<String>,
    shared_fields: Vec<String>,
    edit_fields: Vec<String>,
    naming: std::collections::BTreeMap<String, String>,
    presentation: std::collections::BTreeMap<String, String>,
    summary: Vec<crate::schema_pack::SummaryColumn>,
    summary_keys: Vec<String>,
    review_columns: Vec<crate::schema_pack::ReviewColumn>,
    defaults: std::collections::BTreeMap<String, String>,
    slots: std::collections::BTreeMap<String, String>,
    evidence: crate::mapping_evidence::EvidencePolicy,
    namer: std::sync::Arc<crate::naming_pack::Naming>,
}

impl MappingSchema {
    /// A schema of `columns`. Their order is the order of the columns of a CSV file (the first
    /// column of a name; a name may be listed once for each sheet it is on).
    pub fn new(version: SchemaVersion, columns: Vec<Column>) -> Self {
        Self {
            version,
            slots: Default::default(),
            evidence: Default::default(),
            known_fields: columns
                .iter()
                .map(|column| column.name.to_ascii_lowercase())
                .collect(),
            columns,
            active: Default::default(),
            roles: Vec::new(),
            path_fields: Vec::new(),
            segment_rule: None,
            role_field: None,
            entity_fields: Vec::new(),
            shared_fields: Vec::new(),
            edit_fields: Vec::new(),
            naming: Default::default(),
            presentation: Default::default(),
            summary: Vec::new(),
            summary_keys: Vec::new(),
            review_columns: Vec::new(),
            defaults: Default::default(),
            namer: Default::default(),
        }
    }

    /// Compile presentation data without selecting a standard by name.
    pub fn from_columns(
        columns: &[crate::schema_pack::Column],
        roles: &[crate::schema_pack::Role],
        active: Option<&std::collections::BTreeSet<String>>,
    ) -> Result<Self, kyubi_context_contract::context::ContextError> {
        let mut compiled = Vec::new();
        for column in columns {
            let c = Column::try_from(column)?;
            compiled.push(c);
        }
        let mut schema = Self::new(SchemaVersion::CURRENT, compiled);
        schema.roles = roles.to_vec();
        schema.active = active.cloned().unwrap_or_default();
        Ok(schema)
    }

    /// Attach pack-owned comparison and display semantics to every review/export consumer.
    pub fn bind(mut self, pack: &crate::schema_pack::SchemaPack) -> Self {
        self.evidence = pack.evidence.clone().unwrap_or_default();
        self.slots = pack
            .slots
            .iter()
            .map(|(role, name)| {
                (
                    name.to_lowercase(),
                    col::default_slot(role).unwrap_or(name).to_owned(),
                )
            })
            .collect();
        self.path_fields = pack.mapping_path_fields.clone().unwrap_or_else(|| {
            pack.levels
                .as_deref()
                .unwrap_or_default()
                .iter()
                .map(|l| l.field.as_ref().unwrap_or(&l.id).clone())
                .collect()
        });
        self.known_fields.extend(
            pack.columns
                .iter()
                .map(|column| column.name.to_ascii_lowercase()),
        );
        self.segment_rule = pack.segment.clone();
        self.role_field = pack.role_field.clone();
        self.entity_fields = if pack.entity_fields.is_empty() {
            pack.levels
                .as_deref()
                .unwrap_or_default()
                .iter()
                .scan(false, |done, level| {
                    if *done {
                        return None;
                    }
                    *done = pack.owner_level.as_deref() == Some(level.id.as_str());
                    Some(level.field.as_ref().unwrap_or(&level.id).clone())
                })
                .filter(|name| self.column(name, None).is_some())
                .collect()
        } else {
            pack.entity_fields.clone()
        };
        self.shared_fields = if pack.shared_fields.is_empty() {
            self.entity_fields.clone()
        } else {
            pack.shared_fields.clone()
        };
        self.edit_fields = if pack.edit_fields.is_empty() {
            self.flat_columns()
                .into_iter()
                .filter(|column| !matches!(column.group, Group::Technical | Group::Decide))
                .map(|column| column.name.clone())
                .collect()
        } else {
            pack.edit_fields.clone()
        };
        let declared: std::collections::BTreeSet<_> = self
            .columns
            .iter()
            .map(|column| column.name.clone())
            .collect();
        self.entity_fields.retain(|name| declared.contains(name));
        self.shared_fields.retain(|name| {
            declared.contains(name)
                && semantic_field(self.slots.get(&name.to_ascii_lowercase()).unwrap_or(name))
        });
        self.edit_fields.retain(|name| {
            declared.contains(name)
                && semantic_field(self.slots.get(&name.to_ascii_lowercase()).unwrap_or(name))
        });
        self.naming = pack
            .naming
            .iter()
            .filter(|(_, name)| {
                declared.contains(*name)
                    && semantic_field(self.slots.get(&name.to_ascii_lowercase()).unwrap_or(name))
            })
            .map(|(key, name)| (key.clone(), name.clone()))
            .collect();
        self.presentation = pack.presentation.clone();
        self.summary = pack.summary.clone();
        self.summary_keys = pack.summary_keys.clone();
        self.review_columns = pack.review_columns.clone();
        self.review_columns
            .retain(|column| declared.contains(&column.field));
        self
    }
    /// Inject explicitly selected naming strategies without changing the schema format.
    #[must_use]
    pub fn with_naming(mut self, naming: crate::naming_pack::Naming) -> Self {
        self.namer = std::sync::Arc::new(naming.for_schema(&self));
        self
    }
    /// Captured naming strategies; empty means no guesses.
    pub fn namer(&self) -> &crate::naming_pack::Naming {
        &self.namer
    }
    /// Captured context defaults, independent of any assumed level name.
    #[must_use]
    pub fn with_defaults(mut self, defaults: &std::collections::BTreeMap<String, String>) -> Self {
        self.defaults = defaults.clone();
        self
    }
    /// Context defaults captured by composition alongside the schema.
    pub fn defaults(&self) -> &std::collections::BTreeMap<String, String> {
        &self.defaults
    }
    /// Ordered summary column descriptors.
    pub fn summary(&self) -> &[crate::schema_pack::SummaryColumn] {
        &self.summary
    }
    /// Device-qualified summary grouping fields.
    pub fn summary_keys(&self) -> &[String] {
        &self.summary_keys
    }
    /// Captured responsive review columns; empty permits a generic field-list fallback.
    pub fn review_columns(&self) -> &[crate::schema_pack::ReviewColumn] {
        &self.review_columns
    }
    /// Segment budget captured with this schema.
    pub fn segment_limit(&self) -> Option<usize> {
        self.segment_rule.as_ref().map(|rule| rule.max_bytes.get())
    }
    /// The schema's place levels, top first (its levels' fields).
    pub fn path_fields(&self) -> &[String] {
        &self.path_fields
    }
    /// Declared hierarchy fields used to identify one owning entity.
    pub fn entity_fields(&self) -> &[String] {
        &self.entity_fields
    }
    /// Field containing an arbitrary declared role.
    pub fn role_field(&self) -> Option<&str> {
        self.role_field.as_deref()
    }
    /// Owning entity's display field, if declared.
    pub fn owner_field(&self) -> Option<&str> {
        self.entity_fields.last().map(String::as_str)
    }
    /// Innermost declared row component, for a labelled member column in read-only views.
    pub fn member_field(&self) -> Option<&str> {
        self.path_fields
            .last()
            .filter(|name| self.column(name, None).is_some())
            .map(String::as_str)
    }
    /// Optional ontology classification field declared by the pack.
    pub fn class_field(&self) -> Option<&str> {
        self.columns
            .iter()
            .find(|column| column.allowed == AllowedSource::OntologyClasses)
            .map(|column| column.name.as_str())
    }
    /// Physical column name selected for an immutable record slot.
    pub fn column_name<'a>(&'a self, slot: &'a str) -> &'a str {
        self.slots
            .iter()
            .find(|(_, value)| value.as_str() == slot)
            .map_or(slot, |(name, _)| name)
    }
    /// Captured schema-pack evidence policy.
    pub fn evidence(&self) -> &crate::mapping_evidence::EvidencePolicy {
        &self.evidence
    }
    /// Bind typed row slots to this pack's file names; unknown columns remain generic cells.
    pub fn bind_row(&self, row: &mut crate::RawMappingRow) {
        row.slot_aliases = self
            .slots
            .iter()
            .filter(|(a, b)| a != b)
            .map(|(a, b)| (a.clone(), b.clone()))
            .collect();
    }
    /// Read an output cell through this pack's declared alias, without changing the source row.
    pub fn cell<'a>(&self, row: &'a crate::RawMappingRow, name: &str) -> &'a str {
        row.cell(
            self.slots
                .get(&name.to_lowercase())
                .map(String::as_str)
                .unwrap_or(name),
        )
    }
    /// Shared fields permitted by this pack.
    pub fn shared_fields(&self) -> &[String] {
        &self.shared_fields
    }
    /// Editable fields permitted by this pack.
    pub fn edit_fields(&self) -> &[String] {
        &self.edit_fields
    }
    /// Naming result bindings; no bindings means no suggestions.
    pub fn naming(&self) -> &std::collections::BTreeMap<String, String> {
        &self.naming
    }
    /// Pack-defined operator label.
    pub fn label<'a>(&'a self, name: &'a str) -> &'a str {
        self.column(name, None)
            .map_or(name, |column| column.header.as_str())
    }
    /// Pack-owned copy, absent in an unstructured schema.
    pub fn text(&self, key: &str) -> &str {
        self.presentation.get(key).map_or("", String::as_str)
    }
    /// Canonical comparison form, independent of any built-in level or role name.
    pub fn normalized(&self, name: &str, value: &str) -> String {
        let value = value.trim();
        if self.role_field.as_deref() == Some(name)
            && self.roles.iter().any(|role| role.empty && role.id == value)
        {
            return String::new();
        }
        if self.path_fields.iter().any(|field| field == name)
            && let Some(rule) = &self.segment_rule
            && rule.slug
        {
            return self
                .namer
                .normalize_field(name, value, rule.max_bytes.get())
                .unwrap_or_else(|| value.into());
        }
        if self
            .column(name, None)
            .is_some_and(|column| column.allowed == AllowedSource::OntologyClasses)
        {
            return value.to_lowercase();
        }
        if self
            .column(name, None)
            .is_some_and(|column| column.kind == ColumnType::Number)
        {
            return value
                .parse::<f64>()
                .map_or_else(|_| value.into(), |number| number.to_string());
        }
        value.into()
    }
    /// Pack-defined row path for previews; an unstructured schema keeps the exact address.
    pub fn place(&self, row: &crate::RawMappingRow) -> String {
        if self.path_fields.is_empty() {
            return row.address.clone();
        }
        self.path_fields
            .iter()
            .map(|field| self.normalized(field, row.cell(field)))
            .filter(|value| !value.is_empty())
            .collect::<Vec<_>>()
            .join("/")
    }

    /// Role declarations used by all export and import adapters.
    pub fn roles(&self) -> &[crate::schema_pack::Role] {
        &self.roles
    }

    /// The same schema with one more column, after the others of its sheet if `column.position`
    /// is the next free one.
    #[must_use]
    pub fn with_column(mut self, column: Column) -> Self {
        self.known_fields.insert(column.name.to_ascii_lowercase());
        self.columns.push(column);
        self
    }

    /// Whether an active pack enables or requires a column.
    pub fn is_shown(column: &Column, active: &std::collections::BTreeSet<String>) -> bool {
        column.always_visible
            || column.enabled_for.iter().any(|id| active.contains(id))
            || column.required.applies(active)
    }

    /// The same schema without the columns that inactive packs leave out ([`Self::is_shown`]);
    /// positions are closed up so the sheets have no holes.
    #[must_use]
    pub fn for_packs(&self, active: &std::collections::BTreeSet<String>) -> Self {
        let mut kept: Vec<Column> = self
            .columns
            .iter()
            .filter(|c| Self::is_shown(c, active))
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
        schema.active = active.clone();
        schema.known_fields = self.known_fields.clone();
        schema.roles = self.roles.clone();
        schema.path_fields = self.path_fields.clone();
        schema.segment_rule = self.segment_rule.clone();
        schema.role_field = self.role_field.clone();
        schema.entity_fields = self.entity_fields.clone();
        schema.shared_fields = self.shared_fields.clone();
        schema.edit_fields = self.edit_fields.clone();
        schema.naming = self.naming.clone();
        schema.presentation = self.presentation.clone();
        schema.summary = self.summary.clone();
        schema.summary_keys = self.summary_keys.clone();
        schema.review_columns = self.review_columns.clone();
        schema.defaults = self.defaults.clone();
        schema.namer = self.namer.clone();
        schema
    }

    /// Active pack identifiers captured with this schema.
    pub fn active(&self) -> &std::collections::BTreeSet<String> {
        &self.active
    }

    /// Whether any captured pack declares this field, including currently inactive columns.
    pub fn knows(&self, name: &str) -> bool {
        self.known_fields.contains(name)
            || (name.bytes().any(|byte| byte.is_ascii_uppercase())
                && self.known_fields.contains(&name.to_ascii_lowercase()))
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

impl TryFrom<&crate::schema_pack::Column> for Column {
    type Error = kyubi_context_contract::context::ContextError;
    fn try_from(c: &crate::schema_pack::Column) -> Result<Self, Self::Error> {
        let bad = || Self::Error {
            field: c.name.clone(),
            reason: "unknown column presentation type".into(),
        };
        Ok(Self {
            name: c.name.clone(),
            sheet: match c.sheet.as_str() {
                "Equipment" => Sheet::Equipment,
                "Signals" => Sheet::Signals,
                _ => return Err(bad()),
            },
            position: c.position,
            view_order: c.view_order,
            width: c.width,
            description: c.description.clone(),
            header: c.header.clone(),
            example: c.example.clone(),
            kind: match c.kind.as_str() {
                "Text" => ColumnType::Text,
                "Number" => ColumnType::Number,
                "Enum" => ColumnType::Enum,
                _ => return Err(bad()),
            },
            allowed: match c.allowed.as_str() {
                "None" => AllowedSource::None,
                "OntologyClasses" => AllowedSource::OntologyClasses,
                "OntologyProperties" => AllowedSource::OntologyProperties,
                "MappingStatus" => AllowedSource::MappingStatus,
                "Roles" => AllowedSource::Roles,
                _ => return Err(bad()),
            },
            group: match c.group.as_str() {
                "Where" => Group::Where,
                "What" => Group::What,
                "Batch" => Group::Batch,
                "Decide" => Group::Decide,
                "Technical" => Group::Technical,
                _ => return Err(bad()),
            },
            required: if c.required_always {
                Required::Always
            } else {
                Required::Packs(c.required_for.clone())
            },
            enabled_for: c.enabled_for.clone(),
            always_visible: c.always_visible,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_flat_columns_keep_the_order_of_the_csv_file() {
        let schema = crate::test_schema::schema();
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
                "tag_name",
                "signal_sort"
            ]
        );
    }

    #[test]
    fn each_sheet_lists_its_columns_in_order() {
        let schema = crate::test_schema::schema();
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
                "tag_name",
                "signal_sort"
            ]
        );
    }

    #[test]
    fn every_enum_value_is_listed_and_parses_back() {
        for status in MappingStatus::ALL {
            assert_eq!(MappingStatus::parse(status.as_str()), Some(status));
            assert!(!status.description().is_empty());
        }
        for role in crate::test_schema::schema().roles() {
            assert!(!role.id.is_empty());
            assert!(!role.label.is_empty());
            assert!(!role.description.is_empty());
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
        for c in crate::test_schema::schema().columns() {
            assert!(!c.header.is_empty(), "{}", c.name);
            assert_ne!(c.header, c.name.to_uppercase());
        }
        let schema = crate::test_schema::schema();
        let header = |n| schema.column(n, None).unwrap().header.clone();
        assert_eq!(header("address"), "PLC tag");
        assert_eq!(header("status"), "Use it?");
        assert_eq!(header("signal_property"), "Measures");
    }

    #[test]
    fn required_follows_the_standards_that_are_on() {
        let schema = crate::test_schema::schema();
        let isa95 = std::collections::BTreeSet::from(["isa95".to_owned()]);
        let isa51 = std::collections::BTreeSet::from(["isa51".to_owned()]);
        let isa88 = std::collections::BTreeSet::from(["isa88".to_owned()]);
        let req = |n: &str, s: &std::collections::BTreeSet<String>| {
            schema.column(n, None).unwrap().required.applies(s)
        };
        for s in [&isa95, &isa51, &isa88] {
            assert!(req("address", s) && req("status", s));
        }
        assert!(req("equipment", &isa95) && req("equipment", &isa88));
        assert!(!req("equipment", &isa51));
        assert!(!req("area", &isa88));
    }

    #[test]
    fn explicit_pack_selection_rejects_unknown_names() {
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../context/schema");
        let catalog = crate::schema_pack::Catalog::load(
            &folder,
            std::num::NonZeroUsize::new(1_048_576).unwrap(),
        )
        .unwrap();
        assert!(
            catalog
                .select(&crate::schema_pack::Selection {
                    packs: vec!["unknown".into()],
                    ..Default::default()
                })
                .is_err()
        );
    }
    #[test]
    fn only_the_groups_that_are_on_are_shown() {
        let names = |standards: &std::collections::BTreeSet<String>, sheet| -> Vec<String> {
            crate::test_schema::schema()
                .for_packs(standards)
                .sheet_columns(sheet)
                .iter()
                .map(|c| c.name.clone())
                .collect()
        };
        let isa95 = names(
            &std::collections::BTreeSet::from(["isa95".to_owned()]),
            Sheet::Signals,
        );
        assert!(isa95.contains(&"signal".to_owned()));
        assert!(!isa95.contains(&"batch_role".to_owned()), "{isa95:?}");
        let isa88 = names(
            &std::collections::BTreeSet::from(["isa88".to_owned()]),
            Sheet::Equipment,
        );
        assert_eq!(
            isa88,
            ["site", "unit", "equipment", "display_name", "status"]
        );
        let none = names(&std::collections::BTreeSet::new(), Sheet::Signals);
        assert!(none.contains(&"address".to_owned()) && none.contains(&"status".to_owned()));
        assert!(!none.contains(&"instrument_tag".to_owned()));
        assert!(
            none.contains(&"equipment_class".to_owned()),
            "Machine type is always shown"
        );
        // Positions are closed up.
        let positions: Vec<u16> = crate::test_schema::schema()
            .for_packs(&std::collections::BTreeSet::from(["isa51".to_owned()]))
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
