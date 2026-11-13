//! The import rules for a mapping file (ADR 0009): one pure function checks every row against the
//! configured channels and returns every problem, each with its row and tag, in plain English.
//! The export, the import and the later endpoint all apply these same rules.

use std::fmt;

use crate::mapping::UnitOfMeasure;
use crate::mapping_schema::col;

/// One row of a mapping file as read, before any checking: every cell is text, empty if missing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RawMappingRow {
    /// Captured schema aliases for typed columns; not a stored file column.
    pub slot_aliases: std::collections::BTreeMap<String, String>,
    /// The row's number as the engineer sees it in the spreadsheet; used in every message.
    pub row: usize,
    /// `device` column.
    pub device: String,
    /// `address` column.
    pub address: String,
    /// `equipment` column.
    pub equipment: String,
    /// `signal` column.
    pub signal: String,
    /// `uom` column.
    pub uom: String,
    /// `uom_ucum` column.
    pub uom_ucum: String,
    /// `min` column.
    pub min: String,
    /// `max` column.
    pub max: String,
    /// `status` column: `suggested`, `confirmed` or `ignore`; see [`MappingStatus`].
    pub status: String,
    /// `display_name` column: the original browse name.
    pub display_name: String,
    /// Adapter-supplied source tag name, independent of its human browse label.
    pub tag_name: String,
    /// `equipment_class` column: an ontology class (ONT-001).
    pub equipment_class: String,
    /// `signal_property` column: an ontology property (ONT-001).
    pub signal_property: String,
    /// `reason` column: why a row is `ignore`d, when the export wrote it that way.
    pub reason: String,
    /// `guessed` column: the cells the export pre-filled, as `column=value` pairs separated by
    /// `;`. A cell that still holds its recorded value is shown as a guess; see
    /// [`RawMappingRow::is_guess`].
    pub guessed: String,
    /// `not_found` column: `yes` when the PLC no longer has the tag (kept, and marked).
    pub not_found: String,
    /// `confidence` column: `High`, `Medium` or `Low`; see [`crate::mapping_confidence`].
    pub confidence: String,
    /// `confidence_reason` column: why, in plain words.
    pub confidence_reason: String,
    /// Pack-named context cells; absent and empty declared cells have the same meaning.
    pub cells: std::collections::BTreeMap<String, String>,
    /// Cells of columns this struct has no field for, as `(header, text)` in the file's order: a
    /// column the engineers added, or one the schema lists that is newer than this struct. Checks
    /// ignore them; writing puts them back (ADR 0009, "One schema").
    pub extra: Vec<(String, String)>,
}

impl RawMappingRow {
    /// Set arbitrary pack-declared cells without adding fields to this record type.
    #[must_use]
    pub fn with_cells<const N: usize>(mut self, cells: [(&str, String); N]) -> Self {
        for (name, value) in cells {
            self.set_cell(name, value);
        }
        self
    }

    /// Every retained value for neutral text search, including unknown file columns.
    pub fn values(&self) -> impl Iterator<Item = &str> {
        [
            &self.device,
            &self.address,
            &self.equipment,
            &self.signal,
            &self.uom,
            &self.uom_ucum,
            &self.min,
            &self.max,
            &self.status,
            &self.equipment_class,
            &self.signal_property,
            &self.display_name,
            &self.tag_name,
            &self.reason,
            &self.guessed,
            &self.not_found,
            &self.confidence,
            &self.confidence_reason,
        ]
        .into_iter()
        .map(String::as_str)
        .chain(self.cells.values().map(String::as_str))
        .chain(self.extra.iter().map(|(_, value)| value.as_str()))
    }
    /// Adapter-supplied name, with exact raw address as the neutral fallback.
    pub fn source_name(&self) -> &str {
        if self.tag_name.is_empty() {
            &self.address
        } else {
            &self.tag_name
        }
    }

    /// Read a named cell, case-insensitively, without imposing any hierarchy vocabulary.
    pub fn cell(&self, name: &str) -> &str {
        if let Some(value) = self.field(name) {
            return value;
        }
        let key = if name.bytes().any(|byte| byte.is_ascii_uppercase()) {
            std::borrow::Cow::Owned(name.to_ascii_lowercase())
        } else {
            std::borrow::Cow::Borrowed(name)
        };
        self.cells
            .get(key.as_ref())
            .map(String::as_str)
            .unwrap_or_else(|| {
                self.extra
                    .iter()
                    .find(|(header, _)| header.eq_ignore_ascii_case(name))
                    .map_or("", |(_, value)| value.as_str())
            })
    }

    /// Set a declared context cell. Clearing it removes its canonical empty entry;
    /// retained unknown file columns keep their header and original order.
    pub fn set_cell(&mut self, name: &str, value: String) {
        if let Some(field) = self.field_mut(name) {
            *field = value.clone();
            if let Some((_, existing)) = self
                .extra
                .iter_mut()
                .find(|(header, _)| header.eq_ignore_ascii_case(name))
            {
                *existing = value;
            }
            return;
        }
        if let Some((_, existing)) = self
            .extra
            .iter_mut()
            .find(|(header, _)| header.eq_ignore_ascii_case(name))
        {
            *existing = value;
            return;
        }
        let key = name.to_ascii_lowercase();
        if value.is_empty() {
            self.cells.remove(&key);
        } else {
            self.cells.insert(key, value);
        }
    }

    /// Retain an unknown file column, including a blank value and its header's position.
    /// A recognized technical field is populated too, so an inactive column never shadows data.
    pub fn set_extra(&mut self, name: &str, value: String) {
        if let Some(field) = self.field_mut(name) {
            *field = value.clone();
        }
        self.cells.remove(&name.to_ascii_lowercase());
        if let Some((_, existing)) = self
            .extra
            .iter_mut()
            .find(|(header, _)| header.eq_ignore_ascii_case(name))
        {
            *existing = value;
        } else {
            self.extra.push((name.to_owned(), value));
        }
    }

    fn field(&self, name: &str) -> Option<&str> {
        let key = if name.bytes().any(|byte| byte.is_ascii_uppercase()) {
            std::borrow::Cow::Owned(name.to_ascii_lowercase())
        } else {
            std::borrow::Cow::Borrowed(name)
        };
        let key = self
            .slot_aliases
            .get(key.as_ref())
            .map(String::as_str)
            .unwrap_or(key.as_ref());
        Some(match key {
            col::DEVICE => &self.device,
            col::ADDRESS => &self.address,
            col::EQUIPMENT => &self.equipment,
            col::SIGNAL => &self.signal,
            col::UOM => &self.uom,
            col::UOM_UCUM => &self.uom_ucum,
            col::MIN => &self.min,
            col::MAX => &self.max,
            col::STATUS => &self.status,
            col::DISPLAY_NAME => &self.display_name,
            col::TAG_NAME => &self.tag_name,
            col::EQUIPMENT_CLASS => &self.equipment_class,
            col::SIGNAL_PROPERTY => &self.signal_property,
            col::REASON => &self.reason,
            col::GUESSED => &self.guessed,
            col::NOT_FOUND => &self.not_found,
            col::CONFIDENCE => &self.confidence,
            col::CONFIDENCE_REASON => &self.confidence_reason,
            _ => return None,
        })
    }

    fn field_mut(&mut self, name: &str) -> Option<&mut String> {
        let key = if name.bytes().any(|byte| byte.is_ascii_uppercase()) {
            std::borrow::Cow::Owned(name.to_ascii_lowercase())
        } else {
            std::borrow::Cow::Borrowed(name)
        };
        let key = self
            .slot_aliases
            .get(key.as_ref())
            .map(String::as_str)
            .unwrap_or(key.as_ref());
        Some(match key {
            col::DEVICE => &mut self.device,
            col::ADDRESS => &mut self.address,
            col::EQUIPMENT => &mut self.equipment,
            col::SIGNAL => &mut self.signal,
            col::UOM => &mut self.uom,
            col::UOM_UCUM => &mut self.uom_ucum,
            col::MIN => &mut self.min,
            col::MAX => &mut self.max,
            col::STATUS => &mut self.status,
            col::DISPLAY_NAME => &mut self.display_name,
            col::TAG_NAME => &mut self.tag_name,
            col::EQUIPMENT_CLASS => &mut self.equipment_class,
            col::SIGNAL_PROPERTY => &mut self.signal_property,
            col::REASON => &mut self.reason,
            col::GUESSED => &mut self.guessed,
            col::NOT_FOUND => &mut self.not_found,
            col::CONFIDENCE => &mut self.confidence,
            col::CONFIDENCE_REASON => &mut self.confidence_reason,
            _ => return None,
        })
    }
}

/// Where a row stands in the engineers' review (ADR 0009, "Status"). Import maps only
/// `Confirmed` rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MappingStatus {
    /// Written by the export; nobody has looked at it yet.
    Suggested,
    /// An engineer has checked the row; import maps it.
    Confirmed,
    /// The tag is deliberately not mapped.
    Ignore,
}

impl MappingStatus {
    /// The cell's text.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Suggested => "suggested",
            Self::Confirmed => "confirmed",
            Self::Ignore => "ignore",
        }
    }

    /// Reads a cell, ignoring case and spaces; `None` for anything else, including empty.
    pub fn parse(cell: &str) -> Option<Self> {
        match cell.trim().to_ascii_lowercase().as_str() {
            "suggested" => Some(Self::Suggested),
            "confirmed" => Some(Self::Confirmed),
            "ignore" => Some(Self::Ignore),
            _ => None,
        }
    }
}

/// What is wrong with a row.
#[derive(Debug, Clone, PartialEq)]
pub enum MappingProblemKind {
    /// A violation of the operator-selected data pack.
    Context {
        /// Declared field needing attention.
        field: String,
        /// Pack validation rule that failed.
        reason: String,
    },
    /// A required column is empty.
    Empty {
        /// The column's name.
        field: &'static str,
    },
    /// The device is not in `channels.toml`.
    DeviceNotConfigured {
        /// The device as written.
        device: String,
    },
    /// The device is configured but has no such channel.
    ChannelNotConfigured,
    /// The channel is already mapped by an earlier row.
    ChannelReused {
        /// The earlier row.
        first_row: usize,
    },
    /// A path part is not a valid name.
    InvalidName {
        /// The text as written.
        value: String,
        /// A valid name made from it, when one can be made.
        suggestion: Option<String>,
    },
    /// Two rows give the same path.
    PathReused {
        /// The full path.
        path: String,
        /// The earlier row.
        first_row: usize,
    },
    /// Two rows give the same asset different machine types.
    MachineTypeConflict {
        /// The resolved owning entity, normalised.
        asset: String,
        /// This row's machine type.
        machine_type: String,
        /// The machine type the earlier row gave.
        first_type: String,
        /// The earlier row.
        first_row: usize,
    },
    /// `uom` is longer than allowed.
    UomTooLong,
    /// `uom_ucum` is not a well-formed UCUM code.
    UcumMalformed {
        /// The text as written.
        value: String,
    },
    /// `min` or `max` is not a finite number.
    NotANumber {
        /// The column's name.
        field: &'static str,
        /// The text as written.
        value: String,
    },
    /// Only one of `min` and `max` is given.
    RangeIncomplete,
    /// `min` is above `max`.
    RangeInverted {
        /// The lower end.
        min: f64,
        /// The upper end.
        max: f64,
    },
}

/// A problem in one row, naming the row and the tag.
#[derive(Debug, Clone, PartialEq)]
pub struct MappingProblem {
    /// The row's number.
    pub row: usize,
    /// The `device` cell as written.
    pub device: String,
    /// The `address` cell as written.
    pub address: String,
    /// What is wrong.
    pub kind: MappingProblemKind,
}

impl fmt::Display for MappingProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "row {} ({}, {}): {}",
            self.row, self.device, self.address, self.kind
        )
    }
}

impl fmt::Display for MappingProblemKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Context { field, reason } => write!(f, "`{field}`: {reason}"),
            Self::Empty { field } => write!(f, "`{field}` is empty."),
            Self::DeviceNotConfigured { device } => {
                write!(f, "device {device:?} is not in channels.toml.")
            }
            Self::ChannelNotConfigured => f.write_str("this channel is not in channels.toml."),
            Self::ChannelReused { first_row } => write!(
                f,
                "this channel is also mapped by row {first_row}; a channel is mapped at most once."
            ),
            Self::InvalidName { value, suggestion } => {
                write!(
                    f,
                    "{value:?} cannot be used as a name; use letters, digits and dashes"
                )?;
                match suggestion {
                    Some(s) => write!(f, ", e.g. {s:?}."),
                    None => f.write_str("."),
                }
            }
            Self::PathReused { path, first_row } => write!(
                f,
                "the path {path} is also used by row {first_row}; each path must be unique."
            ),
            Self::MachineTypeConflict {
                asset,
                machine_type,
                first_type,
                first_row,
            } => write!(
                f,
                "machine type {machine_type:?} conflicts with {first_type:?} on row {first_row} for the same asset {asset}."
            ),
            Self::UomTooLong => write!(
                f,
                "`uom` is longer than {} characters.",
                UnitOfMeasure::MAX_CHARS
            ),
            Self::UcumMalformed { value } => write!(
                f,
                "`uom_ucum` {value:?} is not a well-formed UCUM code (no spaces, balanced brackets)."
            ),
            Self::NotANumber { field, value } => {
                write!(f, "`{field}` {value:?} is not a number.")
            }
            Self::RangeIncomplete => f.write_str("give both `min` and `max`, or neither."),
            Self::RangeInverted { min, max } => write!(f, "min {min} is above max {max}."),
        }
    }
}

/// A UCUM code is printable ASCII without spaces, with balanced `()`, `[]` and `{}`.
pub(crate) fn ucum_well_formed(code: &str) -> bool {
    let mut stack = Vec::new();
    for c in code.chars() {
        if !c.is_ascii_graphic() {
            return false;
        }
        match c {
            '(' | '[' | '{' => stack.push(c),
            ')' | ']' | '}' => {
                let open = match c {
                    ')' => '(',
                    ']' => '[',
                    _ => '{',
                };
                if stack.pop() != Some(open) {
                    return false;
                }
            }
            _ => {}
        }
    }
    stack.is_empty()
}
