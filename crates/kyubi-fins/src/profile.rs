//! Reviewed memory areas (`memory.toml`) and point types (`layouts.toml`, the shared layout
//! language), loaded once per process from the package data or their compiled defaults.
use crate::codec;
use kyubi_clr::layout::{FieldLanguage, Layouts};
use serde::Deserialize;
use std::{collections::BTreeSet, sync::OnceLock};

/// One memory area designation.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct AreaRow {
    pub name: String,
    pub word: u8,
    pub bit: u8,
    /// Spelling shared by the banks of a banked area; a banked address uses a colon.
    #[serde(default)]
    pub family: Option<String>,
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct PointTypes {
    bit: String,
    word: String,
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Memory {
    area: Vec<AreaRow>,
    point: PointTypes,
}
/// One point type: its layout and read extent.
#[derive(Debug)]
pub(crate) struct TypeRow {
    pub name: String,
    pub bit: bool,
    pub units: u32,
    pub layout: FieldLanguage,
}
#[derive(Debug)]
pub(crate) struct Profile {
    pub areas: Vec<AreaRow>,
    pub types: Vec<TypeRow>,
    pub bit: usize,
    pub word: usize,
    families: Vec<String>,
}
/// Bytes one read unit occupies on the wire.
pub(crate) fn unit_bytes(bit: bool) -> usize {
    if bit { 1 } else { codec::WORD_BYTES }
}
fn limits() -> kyubi_clr::Limits {
    // A memory area code is one byte, so no table has more rows than codes; every document
    // and value fits one FINS frame.
    let rows = usize::from(u8::MAX) + 1;
    kyubi_clr::Limits {
        document_bytes: codec::MAX_FRAME,
        message_bytes: codec::MAX_FRAME,
        depth: 1,
        fields: rows,
        channels: rows,
        text_bytes: codec::MAX_FRAME,
    }
}
impl Profile {
    /// Validate reviewed area and type tables before any point is admitted.
    pub fn new(memory: &str, layouts: &str) -> Result<Self, String> {
        let memory: Memory = toml::from_str(memory).map_err(|_| "Invalid memory area table")?;
        let layouts = Layouts::new(
            toml::from_str(layouts).map_err(|_| "Invalid point type table")?,
            &limits(),
        )
        .map_err(|e| e.to_string())?;
        let mut names = BTreeSet::new();
        let mut codes = BTreeSet::new();
        let mut families = Vec::new();
        if memory.area.is_empty() || memory.area.len() > limits().fields {
            return Err("Invalid memory area count".into());
        }
        for row in &memory.area {
            let valid = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_uppercase());
            let banked = row
                .family
                .as_deref()
                .map(|f| valid(f) && row.name.strip_prefix(f).and_then(bank).is_some());
            if !row.name.bytes().all(|b| b.is_ascii_alphanumeric())
                || !row.name.starts_with(|c: char| c.is_ascii_uppercase())
                || banked == Some(false)
                || banked.is_none() && !valid(&row.name)
                || !names.insert(row.name.as_str())
                || !codes.insert(row.word)
                || !codes.insert(row.bit)
            {
                return Err(format!("Invalid memory area {:?}", row.name));
            }
            if let Some(f) = &row.family
                && !families.contains(f)
            {
                families.push(f.clone());
            }
        }
        let mut types = Vec::new();
        for name in layouts.names() {
            let layout = layouts.get(name).ok_or("Missing point type")?.clone();
            let bit = name == memory.point.bit;
            let unit = unit_bytes(bit);
            let units = u32::try_from(layout.bytes() / unit).map_err(|_| "Invalid point type")?;
            if layout.bytes() % unit != 0 || units == 0 || bit && units != 1 {
                return Err(format!("Point type {name:?} does not fit its read unit"));
            }
            types.push(TypeRow {
                name: name.to_owned(),
                bit,
                units,
                layout,
            });
        }
        let index = |name: &str| types.iter().position(|t| t.name == name);
        let (Some(bit), Some(word)) = (index(&memory.point.bit), index(&memory.point.word)) else {
            return Err("Point defaults must name point types".into());
        };
        if types[word].bit {
            return Err("The word default must read in word units".into());
        }
        Ok(Self {
            areas: memory.area,
            types,
            bit,
            word,
            families,
        })
    }
    /// The area of this spelling, with the same refusals for every banked family.
    pub fn area(&self, s: &str) -> Result<usize, String> {
        if let Some(index) = self.areas.iter().position(|a| a.name == s) {
            return Ok(index);
        }
        for family in &self.families {
            if let Some(rest) = s.strip_prefix(family.as_str()) {
                return Err(if bank(rest).is_some() {
                    format!("Unsupported {family} bank")
                } else {
                    format!("Invalid {family} bank")
                });
            }
        }
        Err("Invalid memory area".into())
    }
    pub fn kind(&self, s: &str) -> Result<usize, String> {
        self.types
            .iter()
            .position(|t| t.name == s)
            .ok_or_else(|| "Invalid point type".into())
    }
    /// Refusal for a colon after an area that is not banked.
    pub fn colon(&self) -> String {
        format!(
            "Only a banked {} address uses a colon",
            self.families.join("/")
        )
    }
}
fn bank(s: &str) -> Option<u8> {
    (!s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
        .then(|| s.parse().ok())
        .flatten()
}
/// The process's reviewed tables; package data is fixed for the life of the process.
pub(crate) fn profile() -> Result<&'static Profile, String> {
    static PROFILE: OnceLock<Result<Profile, String>> = OnceLock::new();
    PROFILE
        .get_or_init(|| {
            Profile::new(
                &kyubi_source_process::data::text(
                    "memory.toml",
                    include_str!("../../../connectors/native-fins/memory.toml"),
                )?,
                &kyubi_source_process::data::text(
                    "layouts.toml",
                    include_str!("../../../connectors/native-fins/layouts.toml"),
                )?,
            )
        })
        .as_ref()
        .map_err(Clone::clone)
}
