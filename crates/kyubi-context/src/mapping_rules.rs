//! The import rules for a mapping file (ADR 0009): one pure function checks every row against the
//! configured channels and returns every problem, each with its row and tag, in plain English.
//! The export, the import and the later endpoint all apply these same rules.

use std::collections::HashMap;
use std::fmt;

use crate::channel::{ChannelAddress, DeviceId, SourceChannel};
use crate::mapping::{
    BatchRole, ChannelMapping, EngineeringRange, Isa95Path, Isa95Segment, UnitOfMeasure,
};
use crate::mapping_asset::{AssetKey, normalise_machine_type, path_segment};
use crate::mapping_schema::{MappingSchema, Standard, Standards, col};
use crate::mapping_suggest::suggest_segment;

/// One row of a mapping file as read, before any checking: every cell is text, empty if missing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RawMappingRow {
    /// The row's number as the engineer sees it in the spreadsheet; used in every message.
    pub row: usize,
    /// `device` column.
    pub device: String,
    /// `address` column.
    pub address: String,
    /// `site` column.
    pub site: String,
    /// `area` column.
    pub area: String,
    /// `unit` column.
    pub unit: String,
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
    /// `batch_role` column.
    pub batch_role: String,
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
    /// `instrument_tag` column: the ISA-5.1 tag, when the PLC tag contains one.
    pub instrument_tag: String,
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
    /// Cells of columns this struct has no field for, as `(header, text)` in the file's order: a
    /// column the engineers added, or one the schema lists that is newer than this struct. Checks
    /// ignore them; writing puts them back (ADR 0009, "One schema").
    pub extra: Vec<(String, String)>,
}

impl RawMappingRow {
    /// Adapter-supplied name, with exact raw address as the neutral fallback.
    pub fn source_name(&self) -> &str {
        if self.tag_name.is_empty() {
            &self.address
        } else {
            &self.tag_name
        }
    }

    /// The cell of column `name` (any case): a field of this struct, else an extra cell; empty if
    /// the row has neither.
    pub fn cell(&self, name: &str) -> &str {
        match self.field(name) {
            Some(value) => value,
            None => self
                .extra
                .iter()
                .find(|(header, _)| header.eq_ignore_ascii_case(name))
                .map_or("", |(_, value)| value.as_str()),
        }
    }

    /// Sets the cell of column `name`: the struct's field if it has one, else an extra cell,
    /// added after the others or replacing the one of that header.
    pub fn set_cell(&mut self, name: &str, value: String) {
        match self.field_mut(name) {
            Some(field) => *field = value,
            None => match self
                .extra
                .iter_mut()
                .find(|(header, _)| header.eq_ignore_ascii_case(name))
            {
                Some((_, existing)) => *existing = value,
                None => self.extra.push((name.to_owned(), value)),
            },
        }
    }

    fn field(&self, name: &str) -> Option<&str> {
        Some(match name.to_ascii_lowercase().as_str() {
            col::DEVICE => &self.device,
            col::ADDRESS => &self.address,
            col::SITE => &self.site,
            col::AREA => &self.area,
            col::UNIT => &self.unit,
            col::EQUIPMENT => &self.equipment,
            col::SIGNAL => &self.signal,
            col::UOM => &self.uom,
            col::UOM_UCUM => &self.uom_ucum,
            col::MIN => &self.min,
            col::MAX => &self.max,
            col::BATCH_ROLE => &self.batch_role,
            col::STATUS => &self.status,
            col::DISPLAY_NAME => &self.display_name,
            col::TAG_NAME => &self.tag_name,
            col::EQUIPMENT_CLASS => &self.equipment_class,
            col::SIGNAL_PROPERTY => &self.signal_property,
            col::INSTRUMENT_TAG => &self.instrument_tag,
            col::REASON => &self.reason,
            col::GUESSED => &self.guessed,
            col::NOT_FOUND => &self.not_found,
            col::CONFIDENCE => &self.confidence,
            col::CONFIDENCE_REASON => &self.confidence_reason,
            _ => return None,
        })
    }

    fn field_mut(&mut self, name: &str) -> Option<&mut String> {
        Some(match name.to_ascii_lowercase().as_str() {
            col::DEVICE => &mut self.device,
            col::ADDRESS => &mut self.address,
            col::SITE => &mut self.site,
            col::AREA => &mut self.area,
            col::UNIT => &mut self.unit,
            col::EQUIPMENT => &mut self.equipment,
            col::SIGNAL => &mut self.signal,
            col::UOM => &mut self.uom,
            col::UOM_UCUM => &mut self.uom_ucum,
            col::MIN => &mut self.min,
            col::MAX => &mut self.max,
            col::BATCH_ROLE => &mut self.batch_role,
            col::STATUS => &mut self.status,
            col::DISPLAY_NAME => &mut self.display_name,
            col::TAG_NAME => &mut self.tag_name,
            col::EQUIPMENT_CLASS => &mut self.equipment_class,
            col::SIGNAL_PROPERTY => &mut self.signal_property,
            col::INSTRUMENT_TAG => &mut self.instrument_tag,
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
        /// The asset, `site/area/unit/equipment`, normalised.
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
    /// The batch role is not one of the known roles.
    UnknownBatchRole {
        /// The text as written.
        value: String,
    },
    /// A batch role is given but `unit` is empty.
    BatchRoleNeedsUnit {
        /// The role.
        role: BatchRole,
    },
    /// The unit already has a tag with this role.
    UnitRoleReused {
        /// The unit's name.
        unit: String,
        /// The role.
        role: BatchRole,
        /// The earlier row.
        first_row: usize,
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
            Self::UnknownBatchRole { value } => write!(
                f,
                "batch role {value:?} is not known; use none, batch_id, recipe, procedure, \
                 unit_procedure, operation or phase."
            ),
            Self::BatchRoleNeedsUnit { role } => {
                write!(f, "batch role {role} needs a unit, and `unit` is empty.")
            }
            Self::UnitRoleReused {
                unit,
                role,
                first_row,
            } => write!(
                f,
                "unit {unit} already has a {role} tag (row {first_row}); \
                 a unit has at most one tag per batch role."
            ),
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

/// Checks every row of a mapping file against the configured channels.
///
/// Returns the mappings if every row is valid, otherwise **every** problem, in row order, each
/// naming its row and tag. Nothing is partly accepted. `enterprise` is the edge's enterprise
/// (set once in `channels.toml`); `configured` are the channels of `channels.toml`.
pub fn check_mapping(
    standards: &Standards,
    enterprise: &Isa95Segment,
    configured: &[SourceChannel],
    rows: &[RawMappingRow],
) -> Result<Vec<ChannelMapping>, Vec<MappingProblem>> {
    let mut problems = Vec::new();
    let mut mappings = Vec::new();
    let mut channels_seen: HashMap<(&str, &str), usize> = HashMap::new();
    let mut paths_seen: HashMap<String, usize> = HashMap::new();
    let mut roles_seen: HashMap<(String, String, String, BatchRole), usize> = HashMap::new();
    // The first machine type each asset was given: (row, as written).
    let mut types_seen: HashMap<AssetKey, (usize, &str)> = HashMap::new();
    let schema = MappingSchema::current();
    let required = |field: &str| {
        schema
            .column(field, None)
            .is_some_and(|c| c.required.applies(standards))
    };
    let batch_on = standards.has(Standard::Isa88);

    for raw in rows {
        let before = problems.len();
        let mut add = |kind| {
            problems.push(MappingProblem {
                row: raw.row,
                device: raw.device.clone(),
                address: raw.address.clone(),
                kind,
            });
        };

        // The channel: configured, and mapped at most once.
        let mut channel_ok = true;
        for (field, value) in [(col::DEVICE, &raw.device), (col::ADDRESS, &raw.address)] {
            if value.is_empty() {
                add(MappingProblemKind::Empty { field });
                channel_ok = false;
            }
        }
        if channel_ok {
            let device_known = configured.iter().any(|c| c.device.as_str() == raw.device);
            let channel_known = configured
                .iter()
                .any(|c| c.device.as_str() == raw.device && c.address.as_str() == raw.address);
            if !device_known {
                add(MappingProblemKind::DeviceNotConfigured {
                    device: raw.device.clone(),
                });
            } else if !channel_known {
                add(MappingProblemKind::ChannelNotConfigured);
            } else if let Some(&first_row) =
                channels_seen.get(&(raw.device.as_str(), raw.address.as_str()))
            {
                add(MappingProblemKind::ChannelReused { first_row });
            } else {
                channels_seen.insert((raw.device.as_str(), raw.address.as_str()), raw.row);
            }
        }

        // The path parts. With a batch role, an empty unit is reported by the role instead.
        // With ISA-88 off the batch column is not part of the file's meaning and is not read.
        let role = if batch_on {
            BatchRole::parse(raw.batch_role.trim())
        } else {
            Some(BatchRole::None)
        };
        let unit_empty_by_role = raw.unit.is_empty() && role.is_some_and(|r| r != BatchRole::None);
        let mut parts: Vec<Option<Isa95Segment>> = Vec::new();
        for (field, value) in [
            (col::SITE, &raw.site),
            (col::AREA, &raw.area),
            (col::UNIT, &raw.unit),
            (col::EQUIPMENT, &raw.equipment),
            (col::SIGNAL, &raw.signal),
        ] {
            if value.is_empty() {
                if required(field) && !(field == col::UNIT && unit_empty_by_role) {
                    add(MappingProblemKind::Empty { field });
                }
                parts.push(None);
                continue;
            }
            // Engineers type normal names (TK-201, Salts Area); the path form is made here.
            match path_segment(value) {
                Ok(seg) => parts.push(Some(seg)),
                Err(_) => {
                    add(MappingProblemKind::InvalidName {
                        value: value.clone(),
                        suggestion: suggest_segment(value),
                    });
                    parts.push(None);
                }
            }
        }
        // The ISA-95 path exists only with ISA-95 on; without it Kokonoe falls back to
        // `edge/device/tag` (`ChannelMapping::topic`).
        let path = match parts.as_slice() {
            [
                Some(site),
                Some(area),
                Some(unit),
                Some(equipment),
                Some(signal),
            ] if standards.has(Standard::Isa95) => Some(Isa95Path::new(
                enterprise.clone(),
                site.clone(),
                area.clone(),
                unit.clone(),
                equipment.clone(),
                signal.clone(),
            )),
            _ => None,
        };
        if let Some(path) = &path {
            match paths_seen.get(&path.to_string()) {
                Some(&first_row) => add(MappingProblemKind::PathReused {
                    path: path.to_string(),
                    first_row,
                }),
                None => {
                    paths_seen.insert(path.to_string(), raw.row);
                }
            }
        }

        // One asset, one machine type.
        if let (Some(asset), false) = (AssetKey::of(raw), raw.equipment_class.trim().is_empty()) {
            match types_seen.get(&asset) {
                Some(&(first_row, first_type))
                    if normalise_machine_type(first_type)
                        != normalise_machine_type(&raw.equipment_class) =>
                {
                    add(MappingProblemKind::MachineTypeConflict {
                        asset: asset.to_string(),
                        machine_type: raw.equipment_class.trim().to_owned(),
                        first_type: first_type.trim().to_owned(),
                        first_row,
                    });
                }
                Some(_) => {}
                None => {
                    types_seen.insert(asset, (raw.row, raw.equipment_class.as_str()));
                }
            }
        }

        // Unit of measure.
        let uom = if raw.uom.is_empty() {
            None
        } else {
            match UnitOfMeasure::new(raw.uom.as_str()) {
                Ok(u) => Some(u),
                Err(_) => {
                    add(MappingProblemKind::UomTooLong);
                    None
                }
            }
        };
        if !raw.uom_ucum.is_empty() && !ucum_well_formed(&raw.uom_ucum) {
            add(MappingProblemKind::UcumMalformed {
                value: raw.uom_ucum.clone(),
            });
        }

        // Range.
        let mut ends = [None, None];
        let mut unparsable = false;
        for (i, (field, value)) in [(col::MIN, &raw.min), (col::MAX, &raw.max)]
            .into_iter()
            .enumerate()
        {
            if value.is_empty() {
                continue;
            }
            match value.trim().parse::<f64>() {
                Ok(n) if n.is_finite() => ends[i] = Some(n),
                _ => {
                    unparsable = true;
                    add(MappingProblemKind::NotANumber {
                        field,
                        value: value.clone(),
                    });
                }
            }
        }
        let range = match ends {
            [Some(min), Some(max)] => match EngineeringRange::new(min, max) {
                Ok(r) => Some(r),
                Err(_) => {
                    add(MappingProblemKind::RangeInverted { min, max });
                    None
                }
            },
            _ => {
                if !unparsable && raw.min.is_empty() != raw.max.is_empty() {
                    add(MappingProblemKind::RangeIncomplete);
                }
                None
            }
        };

        // Batch role: known, needs a unit, one tag per role and unit.
        let batch_role = match role {
            Some(r) => r,
            None => {
                add(MappingProblemKind::UnknownBatchRole {
                    value: raw.batch_role.clone(),
                });
                BatchRole::None
            }
        };
        if batch_role != BatchRole::None {
            if unit_empty_by_role {
                add(MappingProblemKind::BatchRoleNeedsUnit { role: batch_role });
            } else if let [site, area, Some(unit), ..] = parts.as_slice() {
                let text = |p: &Option<Isa95Segment>| {
                    p.as_ref().map_or_else(String::new, ToString::to_string)
                };
                let key = (text(site), text(area), unit.to_string(), batch_role);
                match roles_seen.get(&key) {
                    Some(&first_row) => add(MappingProblemKind::UnitRoleReused {
                        unit: unit.to_string(),
                        role: batch_role,
                        first_row,
                    }),
                    None => {
                        roles_seen.insert(key, raw.row);
                    }
                }
            }
        }

        if problems.len() == before
            && let (Ok(device), Ok(address)) = (
                DeviceId::new(raw.device.as_str()),
                ChannelAddress::new(raw.address.as_str()),
            )
        {
            mappings.push(ChannelMapping {
                device,
                address,
                path: path.map(Into::into),
                display_name: None,
                uom,
                uom_ucum: (!raw.uom_ucum.is_empty()).then(|| raw.uom_ucum.clone()),
                range,
                batch_role: batch_role.to_string(),
            });
        }
    }

    if problems.is_empty() {
        Ok(mappings)
    } else {
        Err(problems)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::channel::PayloadEncoding;

    fn channel(device: &str, address: &str) -> SourceChannel {
        SourceChannel {
            device: DeviceId::new(device).unwrap(),
            adapter: "fixture-a".into(),
            address: ChannelAddress::new(address).unwrap(),
            encoding: PayloadEncoding::Bytes,
        }
    }

    fn configured() -> Vec<SourceChannel> {
        [
            "ns=3;s=TK201.Level",
            "ns=3;s=TK201.Temp",
            "ns=3;s=TK202.Level",
            "ns=3;s=FT301.Flow",
            "ns=3;s=U200.BatchId",
            "ns=3;s=U200.Phase",
            "ns=3;s=U200.Phase2",
        ]
        .into_iter()
        .map(|a| channel("plc-salts-01", a))
        .collect()
    }

    fn row(n: usize, address: &str, unit: &str, equipment: &str, signal: &str) -> RawMappingRow {
        RawMappingRow {
            row: n,
            device: "plc-salts-01".into(),
            address: address.into(),
            site: "pbg".into(),
            area: "salts".into(),
            unit: unit.into(),
            equipment: equipment.into(),
            signal: signal.into(),
            ..RawMappingRow::default()
        }
    }

    fn messages(rows: &[RawMappingRow]) -> Vec<String> {
        let enterprise = Isa95Segment::new("gis").unwrap();
        match check_mapping(&Standards::all(), &enterprise, &configured(), rows) {
            Ok(_) => Vec::new(),
            Err(p) => p.iter().map(ToString::to_string).collect(),
        }
    }

    #[test]
    fn a_valid_file_has_no_problems_and_yields_mappings() {
        let enterprise = Isa95Segment::new("gis").unwrap();
        let rows = [
            row(2, "ns=3;s=TK201.Level", "u200", "tk-201", "level"),
            row(3, "ns=3;s=TK201.Temp", "u200", "tk-201", "temp"),
        ];
        let got = check_mapping(&Standards::all(), &enterprise, &configured(), &rows).unwrap();
        assert_eq!(got.len(), 2);
        assert_eq!(
            got[0].path.as_ref().unwrap().to_string(),
            "gis/pbg/salts/u200/tk-201/level"
        );
    }

    fn typed(n: usize, address: &str, equipment: &str, class: &str) -> RawMappingRow {
        RawMappingRow {
            equipment_class: class.into(),
            ..row(n, address, "u200", equipment, &format!("signal-{n}"))
        }
    }

    #[test]
    fn one_asset_with_two_machine_types_is_an_error_naming_both_rows() {
        let rows = [
            typed(2, "ns=3;s=TK201.Level", "tk-201", "tank"),
            typed(3, "ns=3;s=TK201.Temp", "TK 201", "pump"),
        ];
        assert_eq!(
            messages(&rows),
            [
                "row 3 (plc-salts-01, ns=3;s=TK201.Temp): machine type \"pump\" conflicts with \"tank\" on row 2 for the same asset pbg/salts/u200/tk-201."
            ]
        );
    }

    #[test]
    fn the_same_machine_type_in_other_spelling_or_blank_is_no_conflict() {
        let rows = [
            typed(2, "ns=3;s=TK201.Level", "tk-201", "tank"),
            typed(3, "ns=3;s=TK201.Temp", "TK 201", " Tank "),
            typed(4, "ns=3;s=U200.Phase", "tk-201", ""),
        ];
        assert!(messages(&rows).is_empty());
    }

    #[test]
    fn the_same_equipment_name_in_another_unit_is_another_asset() {
        let mut other = typed(3, "ns=3;s=TK201.Temp", "tk-201", "pump");
        other.unit = "u300".into();
        let rows = [typed(2, "ns=3;s=TK201.Level", "tk-201", "tank"), other];
        assert!(messages(&rows).is_empty());
    }

    #[test]
    fn empty_unit() {
        let r = row(14, "ns=3;s=TK201.Level", "", "tk-201", "level");
        assert_eq!(
            messages(&[r]),
            ["row 14 (plc-salts-01, ns=3;s=TK201.Level): `unit` is empty."]
        );
    }

    #[test]
    fn names_are_normalised_so_engineers_type_them_as_they_write_them() {
        let r = row(15, "ns=3;s=TK201.Temp", "U200", "TK 201", "temp");
        assert_eq!(messages(&[r]), Vec::<String>::new());
    }

    #[test]
    fn a_name_with_nothing_to_suggest_has_no_example() {
        let r = row(2, "ns=3;s=TK201.Temp", "u200", "!!", "temp");
        assert_eq!(
            messages(&[r]),
            [
                "row 2 (plc-salts-01, ns=3;s=TK201.Temp): \"!!\" cannot be used as a name; \
              use letters, digits and dashes."
            ]
        );
    }

    #[test]
    fn reused_path() {
        let rows = [
            row(14, "ns=3;s=TK201.Level", "u200", "tk-201", "level"),
            row(22, "ns=3;s=TK202.Level", "u200", "tk-201", "level"),
        ];
        assert_eq!(
            messages(&rows),
            ["row 22 (plc-salts-01, ns=3;s=TK202.Level): the path \
                 gis/pbg/salts/u200/tk-201/level is also used by row 14; each path must be unique."]
        );
    }

    #[test]
    fn inverted_range() {
        let mut r = row(30, "ns=3;s=FT301.Flow", "u300", "ft-301", "flow");
        r.min = "50".into();
        r.max = "10".into();
        assert_eq!(
            messages(&[r]),
            ["row 30 (plc-salts-01, ns=3;s=FT301.Flow): min 50 is above max 10."]
        );
    }

    #[test]
    fn batch_role_without_unit() {
        let mut r = row(41, "ns=3;s=U200.BatchId", "", "u200", "batch-id");
        r.batch_role = "batch_id".into();
        assert_eq!(
            messages(&[r]),
            [
                "row 41 (plc-salts-01, ns=3;s=U200.BatchId): batch role batch_id needs a unit, \
              and `unit` is empty."
            ]
        );
    }

    #[test]
    fn one_tag_per_role_and_unit() {
        let mut a = row(38, "ns=3;s=U200.Phase", "u200", "u200", "phase");
        a.batch_role = "phase".into();
        let mut b = row(42, "ns=3;s=U200.Phase2", "u200", "u200", "phase-2");
        b.batch_role = "phase".into();
        assert_eq!(
            messages(&[a, b]),
            [
                "row 42 (plc-salts-01, ns=3;s=U200.Phase2): unit u200 already has a phase tag \
              (row 38); a unit has at most one tag per batch role."
            ]
        );
    }

    #[test]
    fn channel_not_configured() {
        let r = row(57, "ns=3;s=Old.Tag", "u200", "old", "tag");
        assert_eq!(
            messages(&[r]),
            ["row 57 (plc-salts-01, ns=3;s=Old.Tag): this channel is not in channels.toml."]
        );
    }

    #[test]
    fn device_not_configured_and_channel_mapped_twice() {
        let mut a = row(2, "ns=3;s=TK201.Level", "u200", "tk-201", "level");
        a.device = "plc-x".into();
        let b = row(3, "ns=3;s=TK201.Level", "u200", "tk-201", "level3");
        let c = row(4, "ns=3;s=TK201.Level", "u200", "tk-201", "level2");
        assert_eq!(
            messages(&[a, b, c]),
            [
                "row 2 (plc-x, ns=3;s=TK201.Level): device \"plc-x\" is not in channels.toml.",
                "row 4 (plc-salts-01, ns=3;s=TK201.Level): this channel is also mapped by row 3; \
                 a channel is mapped at most once."
            ]
        );
    }

    #[test]
    fn every_problem_in_a_row_is_reported() {
        let mut r = row(9, "ns=3;s=TK201.Level", "", "", "level");
        r.min = "abc".into();
        r.batch_role = "step".into();
        assert_eq!(messages(&[r]).len(), 4);
    }

    #[test]
    fn uom_ucum_and_incomplete_range() {
        let mut r = row(2, "ns=3;s=TK201.Level", "u200", "tk-201", "level");
        r.uom = "x".repeat(33);
        r.uom_ucum = "m 3/h".into();
        r.min = "1".into();
        assert_eq!(
            messages(&[r]),
            [
                "row 2 (plc-salts-01, ns=3;s=TK201.Level): `uom` is longer than 32 characters.",
                "row 2 (plc-salts-01, ns=3;s=TK201.Level): `uom_ucum` \"m 3/h\" is not a \
                 well-formed UCUM code (no spaces, balanced brackets).",
                "row 2 (plc-salts-01, ns=3;s=TK201.Level): give both `min` and `max`, or neither."
            ]
        );
    }

    #[test]
    fn ucum_codes() {
        for ok in ["m3/h", "Cel", "[psi]", "{count}/s", "10*3/L"] {
            assert!(ucum_well_formed(ok), "{ok}");
        }
        for bad in ["m 3", "[psi", "a)", "°C"] {
            assert!(!ucum_well_formed(bad), "{bad}");
        }
    }

    fn with(standards: &[crate::Standard], rows: &[RawMappingRow]) -> Vec<String> {
        let enterprise = Isa95Segment::new("gis").unwrap();
        match check_mapping(
            &Standards::new(standards.iter().copied()),
            &enterprise,
            &configured(),
            rows,
        ) {
            Ok(_) => Vec::new(),
            Err(p) => p.iter().map(ToString::to_string).collect(),
        }
    }

    fn bare(n: usize, address: &str) -> RawMappingRow {
        RawMappingRow {
            row: n,
            device: "plc-salts-01".into(),
            address: address.into(),
            ..RawMappingRow::default()
        }
    }

    #[test]
    fn only_the_plc_tag_is_always_required() {
        use crate::Standard::Isa51;
        let r = bare(2, "ns=3;s=TK201.Level");
        assert!(with(&[Isa51], std::slice::from_ref(&r)).is_empty());
        let mut no_tag = bare(3, "");
        no_tag.device.clear();
        assert_eq!(with(&[Isa51], &[no_tag]).len(), 2);
    }

    #[test]
    fn equipment_is_required_with_isa95_or_isa88_but_area_only_with_isa95() {
        use crate::Standard::{Isa88, Isa95};
        let r = bare(2, "ns=3;s=TK201.Level");
        let isa88 = with(&[Isa88], std::slice::from_ref(&r));
        assert_eq!(isa88.len(), 2, "{isa88:?}"); // unit and equipment
        assert!(isa88.iter().all(|m| !m.contains("`area`")));
        let isa95 = with(&[Isa95], &[r]);
        assert_eq!(isa95.len(), 5, "{isa95:?}"); // site, area, unit, equipment, signal
    }

    #[test]
    fn batch_roles_are_read_only_with_isa88() {
        use crate::Standard::{Isa51, Isa88};
        let mut r = row(2, "ns=3;s=U200.Phase", "", "u200", "phase");
        r.batch_role = "phase".into();
        assert_eq!(with(&[Isa88], std::slice::from_ref(&r)).len(), 1); // needs a unit
        r.batch_role = "nonsense".into();
        assert!(with(&[Isa51], std::slice::from_ref(&r)).is_empty());
    }

    #[test]
    fn without_isa95_there_is_no_path_and_the_topic_falls_back_to_edge_device_tag() {
        use crate::Standard::Isa51;
        let enterprise = Isa95Segment::new("gis").unwrap();
        let rows = [bare(2, "ns=3;s=TK201.Level")];
        let got =
            check_mapping(&Standards::new([Isa51]), &enterprise, &configured(), &rows).unwrap();
        assert_eq!(got[0].path, None);
        let edge = crate::EdgeId::new("edge-7").unwrap();
        assert_eq!(
            got[0].topic(&edge, Some("TK201.Level")),
            "edge-7/plc-salts-01/tk201-level"
        );
        let full = check_mapping(
            &Standards::all(),
            &enterprise,
            &configured(),
            &[row(2, "ns=3;s=TK201.Level", "u200", "tk-201", "level")],
        )
        .unwrap();
        assert_eq!(
            full[0].topic(&edge, Some("TK201.Level")),
            "gis/pbg/salts/u200/tk-201/level"
        );
    }
}

#[cfg(test)]
mod source_name_tests {
    use super::*;
    #[test]
    fn name_is_adapter_supplied_or_the_exact_address() {
        let mut row = RawMappingRow {
            address: "nsu=plant;s=Pump.Speed".into(),
            ..Default::default()
        };
        assert_eq!(row.source_name(), row.address);
        row.display_name = "A human label".into();
        assert_eq!(row.source_name(), row.address);
        row.tag_name = "Pump speed".into();
        assert_eq!(row.source_name(), "Pump speed");
    }
}
